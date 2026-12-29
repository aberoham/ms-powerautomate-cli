//! OData text in a request (`docs/SPEC.md` section 4.7).
//!
//! Adapted from `ms-spo-cli` (`src/odata.rs`).

use std::fmt;

/// A string value in an OData expression. It holds the plain value. Its
/// `Display` form adds the quotes and doubles the apostrophes, and nothing
/// else does. Percent-encoding comes later, once for the whole query value,
/// when `routes::Request` builds the address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ODataLiteral(String);

impl ODataLiteral {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
}

/// `'it''s'`.
impl fmt::Display for ODataLiteral {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "'{}'", self.0.replace('\'', "''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apostrophes_are_doubled_and_everything_else_stays() {
        assert_eq!(ODataLiteral::new("a").to_string(), "'a'");
        assert_eq!(
            ODataLiteral::new("my'flow %20&$top=1").to_string(),
            "'my''flow %20&$top=1'"
        );
    }
}
