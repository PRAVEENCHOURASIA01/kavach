//! The WebAssembly list representation. A handle identifies an immutable
//! sequence of raw Wasm values. Equal sequences have the same handle.

use crate::ast::{DataKind, Type};
use crate::interp::Value;
use num_traits::ToPrimitive;
use std::collections::HashMap;
use wasmi::{Caller, Error, Linker, Val};

pub(crate) const MODULE: &str = "kavach.values";

#[derive(Default)]
pub(crate) struct Lists {
    nodes: Vec<Node>,
    handles: HashMap<(i64, i64), i64>,
}

struct Node {
    previous: i64,
    last: i64,
    length: i64,
}

impl Lists {
    pub(crate) fn install(linker: &mut Linker<Self>) -> Result<(), Error> {
        linker.func_wrap(MODULE, "append", |mut caller: Caller<'_, Self>, list: i64, item: i64| {
            caller.data_mut().append(list, item).map_err(Error::new)
        })?;
        linker.func_wrap(MODULE, "len", |caller: Caller<'_, Self>, list: i64| {
            caller.data().len(list).map_err(Error::new)
        })?;
        linker.func_wrap(MODULE, "get", |caller: Caller<'_, Self>, list: i64, index: i64| {
            caller.data().get(list, index).map_err(Error::new)
        })?;
        Ok(())
    }

    pub(crate) fn reset(&mut self) {
        self.nodes.clear();
        self.handles.clear();
    }

    fn node(&self, handle: i64) -> Result<&Node, &'static str> {
        handle.checked_sub(1).and_then(|i| usize::try_from(i).ok()).and_then(|i| self.nodes.get(i))
            .ok_or("invalid compiled list handle")
    }

    fn len(&self, handle: i64) -> Result<i64, &'static str> {
        if handle == 0 { Ok(0) } else { Ok(self.node(handle)?.length) }
    }

    fn append(&mut self, previous: i64, last: i64) -> Result<i64, &'static str> {
        if let Some(&handle) = self.handles.get(&(previous, last)) {
            return Ok(handle);
        }
        let length = self.len(previous)? + 1;
        self.nodes.push(Node { previous, last, length });
        let handle = self.nodes.len() as i64;
        self.handles.insert((previous, last), handle);
        Ok(handle)
    }

    fn get(&self, mut handle: i64, index: i64) -> Result<i64, &'static str> {
        let len = self.len(handle)?;
        if index < 0 || index >= len {
            return Err("compiled program supplied an out-of-range index to the list runtime");
        }
        for _ in index + 1..len {
            handle = self.node(handle)?.previous;
        }
        Ok(self.node(handle)?.last)
    }

    pub(crate) fn encode(&mut self, value: &Value) -> Result<Val, &'static str> {
        match value {
            Value::Bool(b) => Ok(Val::I32(i32::from(*b))),
            value => Ok(Val::I64(self.encode_raw(value)?)),
        }
    }

    fn encode_raw(&mut self, value: &Value) -> Result<i64, &'static str> {
        match value {
            Value::Bool(b) => Ok(i64::from(*b)),
            Value::Text(text) => text.chars().try_fold(0, |handle, ch| self.append(handle, i64::from(u32::from(ch)))),
            Value::Int(n) | Value::Decimal(n, _) => n.to_i64().ok_or("an input is too big to store"),
            Value::List(items) => {
                let mut handle = 0;
                for item in items {
                    let item = self.encode_raw(item)?;
                    handle = self.append(handle, item)?;
                }
                Ok(handle)
            }
            Value::Record { fields, .. } => {
                let mut handle = 0;
                for (_, item) in fields {
                    let item = self.encode_raw(item)?;
                    handle = self.append(handle, item)?;
                }
                Ok(handle)
            }
            Value::Variant { tag, fields, .. } => {
                let mut handle = self.append(0, *tag as i64)?;
                for item in fields {
                    let item = self.encode_raw(item)?;
                    handle = self.append(handle, item)?;
                }
                Ok(handle)
            }
        }
    }

    pub(crate) fn decode(&self, value: &Val, ty: &Type) -> Result<Value, String> {
        match (value, ty) {
            (Val::I32(n), Type::Bool) => self.decode_raw((*n).into(), ty).map_err(String::from),
            (Val::I64(n), ty) if *ty != Type::Bool => self.decode_raw(*n, ty).map_err(String::from),
            _ => Err(format!("the compiled program returned {value:?}, which is not {ty}")),
        }
    }

    fn decode_raw(&self, value: i64, ty: &Type) -> Result<Value, &'static str> {
        match ty {
            Type::Bool if (0..=1).contains(&value) => Ok(Value::Bool(value == 1)),
            Type::Bool => Err("the compiled program returned a value that is not Bool"),
            Type::Int => Ok(Value::Int(value.into())),
            Type::Decimal(places) => Ok(Value::Decimal(value.into(), *places)),
            Type::Text => {
                let mut chars = Vec::new();
                let mut handle = value;
                while handle != 0 {
                    let node = self.node(handle)?;
                    let ch = u32::try_from(node.last).ok().and_then(char::from_u32).ok_or("invalid compiled text scalar")?;
                    chars.push(ch);
                    handle = node.previous;
                }
                Ok(Value::Text(chars.into_iter().rev().collect()))
            }
            Type::List(element) => {
                let mut items = Vec::new();
                let mut handle = value;
                while handle != 0 {
                    let node = self.node(handle)?;
                    items.push(self.decode_raw(node.last, element)?);
                    handle = node.previous;
                }
                items.reverse();
                Ok(Value::List(items))
            }
            Type::Data(data) => match &data.kind {
                DataKind::Struct(fields) => {
                    if self.len(value)? != fields.len() as i64 { return Err("compiled struct has the wrong field count"); }
                    let fields = fields.iter().enumerate().map(|(i, field)| {
                        Ok((field.name.clone(), self.decode_raw(self.get(value, i as i64)?, &field.ty)?))
                    }).collect::<Result<_, &str>>()?;
                    Ok(Value::Record { name: data.name.clone(), fields })
                }
                DataKind::Enum(variants) => {
                    let tag = usize::try_from(self.get(value, 0)?).map_err(|_| "compiled enum has an invalid tag")?;
                    let variant = variants.get(tag).ok_or("compiled enum has an invalid tag")?;
                    if self.len(value)? != variant.fields.len() as i64 + 1 { return Err("compiled enum has the wrong field count"); }
                    let fields = variant.fields.iter().enumerate().map(|(i, field)| {
                        self.decode_raw(self.get(value, i as i64 + 1)?, &field.ty)
                    }).collect::<Result<_, _>>()?;
                    Ok(Value::Variant { name: data.name.clone(), variant: variant.name.clone(), tag, fields })
                }
            },
            Type::Named(_) => Err("compiled type has not been resolved"),
        }
    }
}
