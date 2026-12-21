mod fs;
mod host;
mod net;

use host::Host;
use kavach_perm::abi::{self, HOST_MODULE, RT_FNS, RT_MODULE};
use kavach_perm::{Kind, Manifest};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use wasmtime::{Config, Engine, Linker, Module, Store, StoreLimitsBuilder, Trap};

pub const RT_WASM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/rt.wasm"));

const TICK: Duration = Duration::from_millis(10);

pub struct Limits {
    pub memory_bytes: usize,
    pub time: Duration,
    pub stdout_bytes: usize,
    pub http_body_bytes: usize,
    pub http_timeout: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            memory_bytes: 256 << 20,
            time: Duration::from_secs(10),
            stdout_bytes: 16 << 20,
            http_body_bytes: 16 << 20,
            http_timeout: Duration::from_secs(10),
        }
    }
}

pub struct Options {
    pub root: PathBuf,
    pub seed: Option<u64>,
    pub limits: Limits,
    pub stdout: Box<dyn Write + Send>,
    pub stdin: Box<dyn BufRead + Send>,
    pub env: Vec<(String, String)>,
    pub trace: Option<Box<dyn Write + Send>>,
    pub tls_roots: Vec<Vec<u8>>,
}

impl Options {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Options {
            root: root.into(),
            seed: None,
            limits: Limits::default(),
            stdout: Box::new(std::io::stdout()),
            stdin: Box::new(std::io::BufReader::new(std::io::stdin())),
            env: std::env::vars().collect(),
            trace: None,
            tls_roots: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Failed(String),
    Trapped(String),
    Refused(String),
}

impl Outcome {
    pub fn exit_code(&self) -> i32 {
        match self {
            Outcome::Ok => 0,
            Outcome::Failed(_) => 1,
            Outcome::Trapped(_) => 2,
            Outcome::Refused(_) => 3,
        }
    }

    pub fn message(&self) -> Option<String> {
        match self {
            Outcome::Ok => None,
            Outcome::Failed(m) => Some(format!("error: {m}")),
            Outcome::Trapped(m) => Some(format!("trap: {m}")),
            Outcome::Refused(m) => Some(format!("refused: {m}")),
        }
    }
}

fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut config = Config::new();
        config.epoch_interruption(true);
        config.max_wasm_stack(1 << 20);
        let engine = Engine::new(&config).expect("wasmtime engine");
        let ticker = engine.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(TICK);
                ticker.increment_epoch();
            }
        });
        engine
    })
}

fn rt_module() -> &'static Module {
    static RT: OnceLock<Module> = OnceLock::new();
    RT.get_or_init(|| Module::new(engine(), RT_WASM).expect("the Kavach runtime library is valid"))
}

pub fn rt_module_ready() {
    rt_module();
}

pub fn granted_kinds(manifest: &Manifest) -> Vec<Kind> {
    let mut kinds: Vec<Kind> = manifest.grants.iter().map(|g| g.kind).collect();
    kinds.sort();
    kinds.dedup();
    kinds
}

fn check_imports(module: &Module, manifest: &Manifest) -> Result<(), String> {
    let kinds = granted_kinds(manifest);
    for imp in module.imports() {
        let (m, n) = (imp.module(), imp.name());
        let ok = match m {
            RT_MODULE => n == "memory" || RT_FNS.iter().any(|(f, _)| *f == n),
            HOST_MODULE if n == abi::TRAP_FN => true,
            HOST_MODULE => match abi::host_fn_named(n) {
                Some(h) => {
                    let kind = h.kind.expect("host kind");
                    if !kinds.contains(&kind) {
                        return Err(format!(
                            "the module imports {m}.{n}, but kavach.toml grants no {}",
                            kind.name()
                        ));
                    }
                    true
                }
                None => false,
            },
            _ => false,
        };
        if !ok {
            return Err(format!(
                "the module imports {m}.{n}, which Kavach does not provide"
            ));
        }
    }
    Ok(())
}

pub fn run(module_bytes: &[u8], manifest: &Manifest, opts: Options) -> Outcome {
    let engine = engine();
    let module = match Module::new(engine, module_bytes) {
        Ok(m) => m,
        Err(e) => return Outcome::Refused(format!("invalid module: {e}")),
    };
    if let Err(e) = check_imports(&module, manifest) {
        return Outcome::Refused(e);
    }
    let time = opts.limits.time;
    let limits = StoreLimitsBuilder::new()
        .memory_size(opts.limits.memory_bytes)
        .table_elements(1 << 20)
        .instances(4)
        .tables(4)
        .memories(2)
        .build();
    let host = match Host::new(manifest, opts, limits) {
        Ok(h) => h,
        Err(e) => return Outcome::Refused(e),
    };
    let mut store = Store::new(engine, host);
    store.limiter(|h| &mut h.limits);
    store.set_epoch_deadline((time.as_millis() / TICK.as_millis()).max(1) as u64);
    store.epoch_deadline_trap();
    let mut linker: Linker<Host> = Linker::new(engine);
    if let Err(e) = host::define(&mut linker, manifest) {
        return Outcome::Refused(format!("internal error: {e}"));
    }
    let rt = match linker.instantiate(&mut store, rt_module()) {
        Ok(i) => i,
        Err(e) => return classify(&mut store, e),
    };
    let memory = rt.get_memory(&mut store, "memory").expect("rt memory");
    let alloc = rt
        .get_typed_func::<i64, i64>(&mut store, "alloc")
        .expect("rt alloc");
    store.data_mut().memory = Some(memory);
    store.data_mut().alloc = Some(alloc);
    if let Err(e) = linker.instance(&mut store, RT_MODULE, rt) {
        return Outcome::Refused(format!("internal error: {e}"));
    }
    let instance = match linker.instantiate(&mut store, &module) {
        Ok(i) => i,
        Err(e) => {
            if e.downcast_ref::<Trap>().is_some() || store.data().trap.is_some() {
                return classify(&mut store, e);
            }
            return Outcome::Refused(format!("the module cannot be linked: {e}"));
        }
    };
    let run = match instance.get_typed_func::<(), i64>(&mut store, "run") {
        Ok(f) => f,
        Err(_) => {
            return Outcome::Refused("the module has no `run` export of type () -> i64".into());
        }
    };
    let result = run.call(&mut store, ());
    let outcome = match result {
        Ok(0) => Outcome::Ok,
        Ok(err) => Outcome::Failed(host::render_error(&store, err)),
        Err(e) => classify(&mut store, e),
    };
    let _ = store.data_mut().stdout.flush();
    outcome
}

fn classify(store: &mut Store<Host>, e: wasmtime::Error) -> Outcome {
    let _ = store.data_mut().stdout.flush();
    if let Some(reason) = store.data_mut().trap.take() {
        return Outcome::Trapped(reason);
    }
    let msg = match e.downcast_ref::<Trap>() {
        Some(Trap::Interrupt) => "time limit exceeded".to_string(),
        Some(Trap::StackOverflow) => "stack overflow".to_string(),
        Some(Trap::IntegerOverflow) => "integer overflow".to_string(),
        Some(Trap::IntegerDivisionByZero) => "division by zero".to_string(),
        Some(Trap::MemoryOutOfBounds) => "invalid memory access".to_string(),
        Some(Trap::UnreachableCodeReached) => "unreachable code reached".to_string(),
        Some(t) => t.to_string(),
        None => format!("{e:#}"),
    };
    Outcome::Trapped(msg)
}
