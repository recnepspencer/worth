use super::super::WorthQueryValueDecodeDenial;
use crate::domain_computation::primary_graph::handler::outcome::HandlerExecutionDenial;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;
use worth_relational::facade::content::RelationalContentDenial;

#[derive(Debug)]
pub enum ContentReadDenial {
    InvariantAccess(Box<super::super::application_invariant::WorthQueryInvariantAccessDenial>),
    InvariantSource(Box<worth_relational::facade::runtime::ManagedIndexSourcePreparationDenial>),
    Field(HandlerExecutionDenial),
    Admission(WorthQueryValueDecodeDenial),
    Content(RelationalContentDenial),
    BindingContractMismatch,
    RequiredFieldAbsent,
    UnavailableBasis,
}
impl From<WorthQueryValueDecodeDenial> for ContentReadDenial {
    fn from(cause: WorthQueryValueDecodeDenial) -> Self {
        match cause {
            WorthQueryValueDecodeDenial::Content(cause) => Self::Content(cause),
            WorthQueryValueDecodeDenial::BindingContractMismatch => Self::BindingContractMismatch,
            WorthQueryValueDecodeDenial::RequiredContentFieldAbsent => Self::RequiredFieldAbsent,
            WorthQueryValueDecodeDenial::ContentBasisUnavailable => Self::UnavailableBasis,
            cause => Self::Admission(cause),
        }
    }
}
#[derive(Debug)]
pub enum ContentWriteDenial {
    Effect(WorthQueryApplicationAttemptDenial),
    Admission(WorthQueryValueDecodeDenial),
    Content(RelationalContentDenial),
}
impl std::fmt::Display for ContentReadDenial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "content field read refused: {self:?}")
    }
}
impl std::error::Error for ContentReadDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvariantAccess(cause) => Some(cause.as_ref()),
            Self::InvariantSource(cause) => Some(cause.as_ref()),
            Self::Field(cause) => Some(cause),
            Self::Admission(cause) => Some(cause),
            Self::Content(cause) => Some(cause),
            _ => None,
        }
    }
}
impl std::fmt::Display for ContentWriteDenial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "content field write refused: {self:?}")
    }
}
impl std::error::Error for ContentWriteDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Effect(cause) => Some(cause),
            Self::Admission(cause) => Some(cause),
            Self::Content(cause) => Some(cause),
        }
    }
}
