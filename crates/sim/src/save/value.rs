//! A JavaScript value as upstream's savegame code sees it: what
//! `@msgpack/msgpack` decodes into and what `generateDumpFromGameRoot`
//! builds.
//!
//! Numbers are `f64`, like every JS number (msgpack integers decode to
//! numbers too). Objects keep JS property order: array-index keys ("0",
//! "17") first in ascending numeric order, then every other key in insertion
//! order; setting an existing key keeps its place. That order is what the
//! encoder writes, so a dump re-encodes byte for byte.

/// A decoded or generated savegame value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// `null` (msgpack `nil`; `undefined` encodes the same).
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Value>),
    Object(Object),
}

/// An object's key: borrowed for the fixed names a dump writes (no
/// allocation per field), owned for keys read from a file or made up.
pub type Key = std::borrow::Cow<'static, str>;

/// A plain JS object (`{}`), in JS property order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Object {
    entries: Vec<(Key, Value)>,
}

/// Whether `key` is an array index (a canonical decimal integer below
/// 2^32 - 1), which JS orders before every other property.
fn array_index(key: &str) -> Option<u32> {
    if key.is_empty() || key.len() > 10 || (key.len() > 1 && key.starts_with('0')) {
        return None;
    }
    if !key.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u64 = key.parse().ok()?;
    (n < u64::from(u32::MAX)).then_some(n as u32)
}

impl Object {
    pub fn new() -> Object {
        Object::default()
    }

    /// An object with room for `n` properties.
    pub fn with_capacity(n: usize) -> Object {
        Object {
            entries: Vec::with_capacity(n),
        }
    }

    /// `obj[key] = value` for a fixed name that the object doesn't have
    /// yet and that isn't an array index (the names a dump writes): no
    /// search, the same order [`Object::insert`] gives.
    pub fn field(mut self, key: &'static str, value: Value) -> Object {
        debug_assert!(
            array_index(key).is_none() && self.get(key).is_none(),
            "{key}"
        );
        self.entries.push((Key::Borrowed(key), value));
        self
    }

    /// `obj[key] = value`.
    pub fn insert(&mut self, key: impl Into<Key>, value: Value) {
        let key = key.into();
        if let Some(entry) = self.entries.iter_mut().find(|(k, _)| *k == key) {
            entry.1 = value;
            return;
        }
        let at = match array_index(&key) {
            // Indices go after smaller indices, before larger ones and
            // before every non-index key.
            Some(index) => self
                .entries
                .iter()
                .position(|(k, _)| array_index(k).is_none_or(|other| other > index))
                .unwrap_or(self.entries.len()),
            None => self.entries.len(),
        };
        self.entries.insert(at, (key, value));
    }

    /// Builder form of [`Object::insert`].
    pub fn with(mut self, key: impl Into<Key>, value: Value) -> Object {
        self.insert(key, value);
        self
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        self.entries
            .iter_mut()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    /// `delete obj[key]`: the value it held, if any.
    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let at = self.entries.iter().position(|(k, _)| k == key)?;
        Some(self.entries.remove(at).1)
    }

    /// `Object.hasOwn(obj, key)`.
    pub fn contains_key(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Entries in JS property order (`for (const key in obj)`).
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.entries.iter().map(|(k, v)| (k.as_ref(), v))
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(k, _)| k.as_ref())
    }

    /// Like [`Object::insert`] for a key known not to be present yet and
    /// not an array index (the decoder's fast path).
    pub(crate) fn push_unchecked(&mut self, key: String, value: Value) {
        debug_assert!(array_index(&key).is_none());
        self.entries.push((Key::Owned(key), value));
    }

    pub(crate) fn is_array_index(key: &str) -> bool {
        array_index(key).is_some()
    }
}

impl FromIterator<(String, Value)> for Object {
    fn from_iter<T: IntoIterator<Item = (String, Value)>>(iter: T) -> Self {
        let mut object = Object::new();
        for (k, v) in iter {
            object.insert(k, v);
        }
        object
    }
}

impl Value {
    /// `typeof value === "object"` and not an array or null.
    pub fn as_object(&self) -> Option<&Object> {
        match self {
            Value::Object(o) => Some(o),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_object_mut(&mut self) -> Option<&mut Object> {
        match self {
            Value::Object(o) => Some(o),
            _ => None,
        }
    }

    pub fn as_array_mut(&mut self) -> Option<&mut Vec<Value>> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_number(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// A short description for error messages (`typeof`-like).
    pub fn kind(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(_) => "number",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        }
    }
}

impl From<f64> for Value {
    fn from(n: f64) -> Value {
        Value::Number(n)
    }
}

impl From<u64> for Value {
    fn from(n: u64) -> Value {
        Value::Number(n as f64)
    }
}

impl From<i64> for Value {
    fn from(n: i64) -> Value {
        Value::Number(n as f64)
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::String(s.to_owned())
    }
}

impl From<String> for Value {
    fn from(s: String) -> Value {
        Value::String(s)
    }
}

impl From<Object> for Value {
    fn from(o: Object) -> Value {
        Value::Object(o)
    }
}

impl From<Vec<Value>> for Value {
    fn from(a: Vec<Value>) -> Value {
        Value::Array(a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_property_order() {
        let mut o = Object::new();
        o.insert("b", Value::Null);
        o.insert("10", Value::Null);
        o.insert("a", Value::Null);
        o.insert("2", Value::Null);
        o.insert("02", Value::Null);
        o.insert("4294967295", Value::Null); // not an index (2^32 - 1)
        o.insert("b", Value::Bool(true)); // keeps its place
        let keys: Vec<_> = o.keys().collect();
        assert_eq!(keys, ["2", "10", "b", "a", "02", "4294967295"]);
        assert_eq!(o.get("b"), Some(&Value::Bool(true)));
    }
}
