//! Helpers shared by the mail, calendar, notes, contacts and calls modules: JSON in/out, base64 and a registry of
//! open sessions (calendar and notes stores kept in the engine, addressed by a numeric handle like edit sessions).

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::Result;

/// Serializes a result for JavaScript.
pub(crate) fn out<T: Serialize + ?Sized>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(|e| format!("Cannot write JSON: {e}"))
}

/// Reads a JSON argument; `what` names it in the error.
pub(crate) fn arg<T: DeserializeOwned>(json: &str, what: &str) -> Result<T> {
    serde_json::from_str(json).map_err(|e| format!("Invalid {what} JSON: {e}"))
}

/// `null` for `None`.
pub(crate) fn opt<T: Serialize>(value: Option<T>) -> Result<String> {
    out(&value)
}

/// `None` for an empty string (optional string arguments from JavaScript).
pub(crate) fn non_empty(s: &str) -> Option<&str> {
    (!s.is_empty()).then_some(s)
}

pub(crate) fn b64(data: &[u8]) -> String {
    eml42_core::encoding::base64_encode(data)
}

pub(crate) fn unb64(text: &str) -> Vec<u8> {
    eml42_core::encoding::base64_decode(text.as_bytes())
}

/// Open sessions of one kind.
pub(crate) struct Registry<T> {
    next: u32,
    open: HashMap<u32, T>,
}

impl<T> Registry<T> {
    pub(crate) fn new() -> Self {
        Registry { next: 1, open: HashMap::new() }
    }
}

fn lock<T>(reg: &Mutex<Registry<T>>) -> MutexGuard<'_, Registry<T>> {
    reg.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn keep<T>(reg: &Mutex<Registry<T>>, value: T) -> Result<u32> {
    let mut all = lock(reg);
    if all.open.len() >= 64 {
        return Err("Too many open sessions: close one first".into());
    }
    let id = all.next;
    all.next = all.next.checked_add(1).ok_or("Too many sessions")?;
    all.open.insert(id, value);
    Ok(id)
}

pub(crate) fn with<T, R>(reg: &Mutex<Registry<T>>, id: u32, f: impl FnOnce(&mut T) -> Result<R>) -> Result<R> {
    let mut all = lock(reg);
    let value = all.open.get_mut(&id).ok_or("This session is no longer open in the engine; open it again.")?;
    f(value)
}

pub(crate) fn close<T>(reg: &Mutex<Registry<T>>, id: u32) -> bool {
    lock(reg).open.remove(&id).is_some()
}

/// Reads a JSON object over the type's defaults, so JavaScript may leave fields out (for core types without
/// `#[serde(default)]`).
pub(crate) fn arg_or_default<T: Serialize + DeserializeOwned + Default>(json: &str, what: &str) -> Result<T> {
    if json.trim().is_empty() {
        return Ok(T::default());
    }
    let mut base = serde_json::to_value(T::default()).map_err(|e| e.to_string())?;
    let given: serde_json::Value = arg(json, what)?;
    match (base.as_object_mut(), given) {
        (Some(b), serde_json::Value::Object(g)) => b.extend(g),
        (_, other) => base = other,
    }
    serde_json::from_value(base).map_err(|e| format!("Invalid {what} JSON: {e}"))
}
