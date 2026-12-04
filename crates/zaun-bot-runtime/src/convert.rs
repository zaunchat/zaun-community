//! Translation between the `zaun:bot` WIT types and the protocol's JSON (specification §8.5,
//! §8.13, §8.14). Outgoing values become command bodies; incoming events and interactions
//! become WIT values. Incoming JSON is read leniently: a missing field takes its default,
//! because the host already validated it.

pub(crate) mod in_event;
pub(crate) mod in_interaction;
pub(crate) mod in_message;
pub(crate) mod in_objects;
pub(crate) mod out_command;
pub(crate) mod out_component;
pub(crate) mod out_message;

use serde_json::{Map, Value};

/// A JSON object under construction that leaves absent optional fields out.
#[derive(Debug, Default)]
pub(crate) struct Obj(pub(crate) Map<String, Value>);

impl Obj {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Sets `key`.
    pub(crate) fn set(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.0.insert(key.to_owned(), value.into());
        self
    }

    /// Sets `key` when `value` is some.
    pub(crate) fn opt<T: Into<Value>>(self, key: &str, value: Option<T>) -> Self {
        match value {
            Some(v) => self.set(key, v),
            None => self,
        }
    }

    /// Sets `key` when `value` is true (absent means false).
    pub(crate) fn flag(self, key: &str, value: bool) -> Self {
        if value { self.set(key, true) } else { self }
    }

    /// Sets `key` to the array when it is not empty.
    pub(crate) fn list(self, key: &str, values: Vec<Value>) -> Self {
        if values.is_empty() {
            self
        } else {
            self.set(key, Value::Array(values))
        }
    }
}

impl From<Obj> for Value {
    fn from(o: Obj) -> Self {
        Self::Object(o.0)
    }
}

/// Reading helpers over incoming JSON.
pub(crate) trait Read {
    fn str_of(&self, key: &str) -> String;
    fn opt_str(&self, key: &str) -> Option<String>;
    fn u64_of(&self, key: &str) -> u64;
    fn opt_u64(&self, key: &str) -> Option<u64>;
    fn bool_of(&self, key: &str) -> bool;
    fn list_of(&self, key: &str) -> &[Value];
}

impl Read for Value {
    fn str_of(&self, key: &str) -> String {
        self.opt_str(key).unwrap_or_default()
    }
    fn opt_str(&self, key: &str) -> Option<String> {
        self.get(key).and_then(Value::as_str).map(str::to_owned)
    }
    fn u64_of(&self, key: &str) -> u64 {
        self.opt_u64(key).unwrap_or_default()
    }
    /// Numbers, or decimal strings (permission bits).
    fn opt_u64(&self, key: &str) -> Option<u64> {
        match self.get(key)? {
            Value::Number(n) => n.as_u64(),
            Value::String(s) => s.parse().ok(),
            _ => None,
        }
    }
    fn bool_of(&self, key: &str) -> bool {
        self.get(key).and_then(Value::as_bool).unwrap_or(false)
    }
    fn list_of(&self, key: &str) -> &[Value] {
        self.get(key)
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice)
    }
}

/// A channel kind as the protocol writes it (`{"t": "text"}`).
pub(crate) fn kind_out(kind: &str) -> Value {
    serde_json::json!({ "t": kind })
}

/// A channel kind from `{"t": "text"}` or a bare string.
pub(crate) fn kind_in(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(o) => o.str_of("t"),
        None => String::new(),
    }
}
