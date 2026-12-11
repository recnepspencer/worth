//! Qualified names and versioned nominal type names.

use std::fmt;

use crate::error::{Detail, Error, SyntaxDenial};

const KEYWORDS: [&str; 4] = ["true", "false", "let", "none"];

/// Whether `segment` is an ASCII identifier that is not a keyword.
pub(crate) fn is_identifier(segment: &str) -> bool {
    let mut bytes = segment.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && !KEYWORDS.contains(&segment)
}

/// Denies text that is not `identifier {"::" identifier}`.
pub(super) fn check_qualified_name(text: &str) -> Result<(), Error> {
    if text.split("::").all(is_identifier) {
        Ok(())
    } else {
        Err(Error::new(Detail::Syntax(SyntaxDenial::InvalidIdentifier)))
    }
}

/// A versioned nominal type name, such as `structure::Beam` at version 3.
///
/// Two declarations with the same qualified name but different versions are
/// different types.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExpressionTypeName {
    name: Box<str>,
    version: u32,
}

impl ExpressionTypeName {
    pub fn new(name: &str, version: u32) -> Result<Self, Error> {
        check_qualified_name(name)?;
        Ok(Self {
            name: name.into(),
            version,
        })
    }

    /// A built-in name the crate spells itself, such as `Rounding`.
    pub(crate) fn builtin(name: &'static str, version: u32) -> Self {
        Self {
            name: name.into(),
            version,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn version(&self) -> u32 {
        self.version
    }
}

impl fmt::Display for ExpressionTypeName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.name, self.version)
    }
}
