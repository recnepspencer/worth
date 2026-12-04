//! Native access retains its original refusal; record decoding adds its path.

use super::super::WorthQueryValueDecodeDenial;
use crate::domain_computation::primary_graph::handler::outcome::HandlerExecutionDenial;
use worth_query_declaration::facade::application_schema::fragment::RecordRefusal;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;

#[derive(Debug)]
pub enum FragmentDenial {
    NotInstalled {
        fragment: &'static str,
    },
    MemberNotInstalled {
        entity: &'static str,
        member: &'static str,
    },
    MissingAspect {
        path: String,
    },
    ReadOnly {
        path: String,
    },
    Record(RecordRefusal),
    Encode {
        path: String,
        cause: worth_query_declaration::facade::application_schema::ApplicationValueEncodeDenial,
    },
    Resolution(super::super::WorthQueryEntityResolutionDenial),
    InvalidField {
        path: String,
    },
    Read(HandlerExecutionDenial),
    InvariantAccess(super::super::application_invariant::WorthQueryInvariantAccessDenial),
    Write(WorthQueryApplicationAttemptDenial),
    DecodeControl {
        path: String,
        cause: WorthQueryValueDecodeDenial,
    },
    CorruptOneOf {
        entity: &'static str,
        group: &'static str,
        present: Vec<String>,
    },
    /// A query result row refused to project the value.
    Projection(super::super::WorthQueryApplicationProjectionDenial),
    /// The loan was opened without a handler request, so it stages no content.
    ContentScopeUnavailable,
    /// Content staging refused; its write grant refusal is `Write`.
    ContentWrite(super::super::content::ContentWriteDenial),
    ContentRead(super::super::content::ContentReadDenial),
}
impl std::fmt::Display for FragmentDenial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "fragment access refused: {self:?}")
    }
}
impl std::error::Error for FragmentDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Record(cause) => Some(cause),
            Self::Encode { cause, .. } => Some(cause),
            Self::Resolution(cause) => Some(cause),
            Self::Read(cause) => Some(cause),
            Self::Write(cause) => Some(cause),
            Self::DecodeControl { cause, .. } => Some(cause),
            Self::Projection(cause) => Some(cause),
            Self::ContentWrite(cause) => Some(cause),
            Self::ContentRead(cause) => Some(cause),
            _ => None,
        }
    }
}
impl From<RecordRefusal> for FragmentDenial {
    fn from(value: RecordRefusal) -> Self {
        Self::Record(value)
    }
}
impl From<HandlerExecutionDenial> for FragmentDenial {
    fn from(value: HandlerExecutionDenial) -> Self {
        Self::Read(value)
    }
}
impl From<super::super::content::ContentWriteDenial> for FragmentDenial {
    fn from(value: super::super::content::ContentWriteDenial) -> Self {
        match value {
            super::super::content::ContentWriteDenial::Effect(cause) => Self::Write(cause),
            cause => Self::ContentWrite(cause),
        }
    }
}
impl From<WorthQueryApplicationAttemptDenial> for FragmentDenial {
    fn from(value: WorthQueryApplicationAttemptDenial) -> Self {
        Self::Write(value)
    }
}
