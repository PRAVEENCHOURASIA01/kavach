//! A project is a folder of `.kav` files. All their functions share one space.

use crate::ast::{Function, Problem};
use crate::{parser, types};
use std::path::{Path, PathBuf};

pub enum LoadError {
    /// The folder or a file could not be read.
    Folder(String),
    /// The code has mistakes that stop it from being checked.
    Code(Vec<Problem>),
}

pub fn load(folder: &Path) -> Result<Vec<Function>, LoadError> {
    if !folder.is_dir() {
        return Err(LoadError::Folder(format!("`{}` is not a folder. Give the folder that holds your .kav files.", folder.display())));
    }
    let mut files = Vec::new();
    find(folder, &mut files).map_err(|e| LoadError::Folder(format!("Could not read `{}`: {e}", folder.display())))?;
    files.sort();
    if files.is_empty() {
        return Err(LoadError::Folder(format!("There are no .kav files in `{}`.", folder.display())));
    }
    let (mut functions, mut problems) = (Vec::new(), Vec::new());
    for path in files {
        let name = path.strip_prefix(folder).unwrap_or(&path).display().to_string();
        let source = std::fs::read_to_string(&path).map_err(|e| LoadError::Folder(format!("Could not read `{name}`: {e}")))?;
        match parser::parse(&name, &source) {
            Ok(found) => functions.extend(found),
            Err(problem) => problems.push(problem),
        }
    }
    // With a file missing, more messages would only confuse.
    if problems.is_empty() {
        problems = types::check(&functions);
    }
    if problems.is_empty() { Ok(functions) } else { Err(LoadError::Code(problems)) }
}

fn find(folder: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let (path, kind) = (entry.path(), entry.file_type()?);
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if kind.is_dir() {
            find(&path, files)?;
        } else if path.extension().is_some_and(|e| e == "kav") {
            files.push(path);
        }
    }
    Ok(())
}
