//! The small part of JSON that results need.

use std::fmt;

/// A JSON value.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    /// Nothing.
    Null,
    /// True or false.
    Bool(bool),
    /// A number. One that is not finite is written as null.
    Number(f64),
    /// A text.
    Text(String),
    /// Several values.
    List(Vec<Json>),
    /// Members in the order written.
    Object(Vec<(String, Json)>),
}

impl Json {
    /// An object with these members.
    pub fn object<const N: usize>(members: [(&str, Self); N]) -> Self {
        Self::Object(members.into_iter().map(|(name, value)| (name.to_owned(), value)).collect())
    }

    /// Text, or null when there is none.
    pub fn optional(text: Option<impl fmt::Display>) -> Self {
        text.map_or(Self::Null, |text| Self::Text(text.to_string()))
    }
}

impl From<&str> for Json {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<usize> for Json {
    fn from(count: usize) -> Self {
        Self::Number(count as f64)
    }
}

impl fmt::Display for Json {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("null"),
            Self::Bool(value) => write!(f, "{value}"),
            // JSON has no infinity or NaN.
            Self::Number(value) if !value.is_finite() => f.write_str("null"),
            // Counts read better without the fraction that the debug form adds.
            Self::Number(value) if value.fract() == 0.0 && value.abs() < 1e15 => {
                write!(f, "{value:.0}")
            }
            // The debug form reads back exactly and uses exponents where short.
            Self::Number(value) => write!(f, "{value:?}"),
            Self::Text(text) => string(f, text),
            Self::List(items) => {
                f.write_str("[")?;
                for (index, item) in items.iter().enumerate() {
                    write!(f, "{}{item}", if index > 0 { "," } else { "" })?;
                }
                f.write_str("]")
            }
            Self::Object(members) => {
                f.write_str("{")?;
                for (index, (name, value)) in members.iter().enumerate() {
                    f.write_str(if index > 0 { "," } else { "" })?;
                    string(f, name)?;
                    write!(f, ":{value}")?;
                }
                f.write_str("}")
            }
        }
    }
}

fn string(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    f.write_str("\"")?;
    for c in text.chars() {
        match c {
            '"' => f.write_str("\\\"")?,
            '\\' => f.write_str("\\\\")?,
            '\n' => f.write_str("\\n")?,
            c if c.is_control() => write!(f, "\\u{:04x}", c as u32)?,
            c => write!(f, "{c}")?,
        }
    }
    f.write_str("\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_valid_json() {
        let value = Json::object([
            ("a\"b\\", Json::List(vec![Json::Null, Json::Bool(true), 3.into()])),
            ("n", Json::List([1.5e-12, -0.1, f64::NAN, 1e300].map(Json::Number).to_vec())),
            ("t", "é\n\u{1}".into()),
            ("none", Json::optional(None::<&str>)),
        ]);
        assert_eq!(
            value.to_string(),
            "{\"a\\\"b\\\\\":[null,true,3],\"n\":[1.5e-12,-0.1,null,1e300],\
             \"t\":\"é\\n\\u0001\",\"none\":null}"
        );
    }
}
