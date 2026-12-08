//! Refusals retain the exact flattened field path and the owner's typed cause.

use super::super::{ApplicationValueDecodeDenial, ApplicationValueEncodeDenial};

#[derive(Debug)]
pub struct RecordRefusal {
    path: String,
    kind: RecordRefusalKind,
}

#[derive(Debug)]
pub enum RecordRefusalKind {
    UnknownCase,
    Encode(ApplicationValueEncodeDenial),
    Decode(ApplicationValueDecodeDenial),
    Constructor(Box<dyn std::error::Error + Send + Sync>),
    MissingField,
    InvalidRecordPresence,
    DuplicateField,
    UnexpectedField,
    InvalidFieldName,
    UniqueNeedsScalar,
    QueryabilityNeedsScalar,
    InvalidSecretColumn,
    WrongValueType,
}

impl RecordRefusal {
    pub(crate) fn new(path: &str, kind: RecordRefusalKind) -> Self {
        Self {
            path: path.to_owned(),
            kind,
        }
    }

    /// The same refusal of a row that is stored at `prefix`.
    pub(crate) fn within(mut self, prefix: &str) -> Self {
        self.path = if self.path.is_empty() {
            prefix.to_owned()
        } else {
            format!("{prefix}.{}", self.path)
        };
        self
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn kind(&self) -> &RecordRefusalKind {
        &self.kind
    }
}

impl std::fmt::Display for RecordRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "record refused at {}: {:?}", self.path, self.kind)
    }
}

impl std::error::Error for RecordRefusal {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            RecordRefusalKind::Encode(cause) => Some(cause),
            RecordRefusalKind::Decode(cause) => Some(cause),
            RecordRefusalKind::Constructor(cause) => Some(cause.as_ref()),
            _ => None,
        }
    }
}
