//! Application causes stay values until the installed rule applies its codec.
use super::WorthQueryInvariantAccessDenial;

#[derive(Debug)]
pub enum WorthQueryApplicationInvariantError<Cause = ()> {
    Cause(Cause),
    Access(WorthQueryInvariantAccessDenial),
    Stopped,
    Content(super::super::WorthQueryValueDecodeDenial),
    ManagedIndex(Box<super::super::application_query::WorthQueryManagedIndexInvariantDenial>),
    Interrupted(super::CustomInvariantInterruption),
    Allocation,
    MissingRequiredField { field: &'static str },
    CheckedHookRequired,
}

impl<Cause> From<WorthQueryInvariantAccessDenial> for WorthQueryApplicationInvariantError<Cause> {
    fn from(cause: WorthQueryInvariantAccessDenial) -> Self {
        Self::Access(cause)
    }
}
impl<Cause> From<std::collections::TryReserveError> for WorthQueryApplicationInvariantError<Cause> {
    fn from(_: std::collections::TryReserveError) -> Self {
        Self::Allocation
    }
}

pub use worth_relational::facade::runtime::CustomInvariantFailureCause as SystemInvariantError;
impl<Cause> WorthQueryApplicationInvariantError<Cause> {
    pub fn into_cause(self) -> Result<Cause, SystemInvariantError> {
        match self {
            Self::Access(cause) => Err(SystemInvariantError::Access(cause)),
            Self::Content(cause) => Err(match cause {
                super::super::WorthQueryValueDecodeDenial::Content(cause) => {
                    SystemInvariantError::Content(cause.into_execution_cause())
                }
                _ => SystemInvariantError::Access(WorthQueryInvariantAccessDenial::new(
                    super::WorthQueryInvariantAccessDenialKind::InvalidValue,
                    format!("{cause:?}"),
                )),
            }),
            Self::Stopped => Err(SystemInvariantError::Stopped),
            Self::Interrupted(cause) => Err(SystemInvariantError::Interrupted(cause)),
            Self::ManagedIndex(cause) => Err(managed_index_cause(*cause)),
            Self::Allocation => Err(SystemInvariantError::Allocation),
            Self::MissingRequiredField { field } => Err(required_field_cause(field)),
            Self::CheckedHookRequired => Err(SystemInvariantError::CheckedHookRequired),
            Self::Cause(cause) => Ok(cause),
        }
    }
}

impl<Cause> From<super::CustomInvariantInterruption>
    for WorthQueryApplicationInvariantError<Cause>
{
    fn from(cause: super::CustomInvariantInterruption) -> Self {
        Self::Interrupted(cause)
    }
}
impl<Cause> From<super::super::application_query::WorthQueryManagedIndexInvariantDenial>
    for WorthQueryApplicationInvariantError<Cause>
{
    fn from(cause: super::super::application_query::WorthQueryManagedIndexInvariantDenial) -> Self {
        Self::ManagedIndex(Box::new(cause))
    }
}

impl<Cause> From<worth_relational::facade::runtime::ManagedIndexSourcePreparationDenial>
    for WorthQueryApplicationInvariantError<Cause>
{
    fn from(cause: worth_relational::facade::runtime::ManagedIndexSourcePreparationDenial) -> Self {
        Self::from(
            super::super::application_query::WorthQueryManagedIndexInvariantDenial::from(cause),
        )
    }
}

fn managed_index_cause(
    cause: super::super::application_query::WorthQueryManagedIndexInvariantDenial,
) -> SystemInvariantError {
    use super::super::application_query::WorthQueryManagedIndexInvariantDenial as Denial;
    match cause {
        Denial::Access(cause) => SystemInvariantError::Access(cause),
        cause => SystemInvariantError::ManagedIndex {
            detail: cause.to_string(),
        },
    }
}
fn required_field_cause(field: &'static str) -> SystemInvariantError {
    SystemInvariantError::MissingRequiredField {
        field: field.to_owned(),
    }
}

impl<Cause> From<super::super::ContentReadDenial> for WorthQueryApplicationInvariantError<Cause> {
    fn from(cause: super::super::ContentReadDenial) -> Self {
        use super::super::{ContentReadDenial as Denial, WorthQueryValueDecodeDenial as Stop};
        match cause {
            Denial::InvariantAccess(cause) => Self::Access(*cause),
            Denial::InvariantSource(cause) => Self::from(*cause),
            Denial::Content(cause) => Self::Content(Stop::Content(cause)),
            Denial::Admission(cause) => Self::Content(cause),
            Denial::RequiredFieldAbsent => Self::Content(Stop::RequiredContentFieldAbsent),
            Denial::UnavailableBasis => Self::Content(Stop::ContentBasisUnavailable),
            _ => Self::Content(Stop::BindingContractMismatch),
        }
    }
}
