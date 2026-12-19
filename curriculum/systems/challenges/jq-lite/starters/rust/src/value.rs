//! The JSON data model.

/// A JSON value. Objects keep their members in input order, which is why
/// they are a list of pairs here rather than a map; change the
/// representation if you prefer, as long as the order survives.
#[derive(Debug, Clone)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl Value {
    /// The jq type name used in error messages: "null", "boolean", "number",
    /// "string", "array" or "object".
    pub fn type_name(&self) -> &'static str {
        todo!("milestone 3")
    }

    /// Only `false` and `null` are falsy.
    pub fn is_truthy(&self) -> bool {
        todo!("milestone 4")
    }
}
