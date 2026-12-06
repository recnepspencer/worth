//! Owned application-attempt refusals and their original causes.
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;

/// A typed refusal of an application attempt before commit, with the subject it
/// names (usually the operation, entity, field, or relation involved).
///
/// Nothing was committed. Match on [`kind`](Self::kind); the subject is for
/// diagnostics.
#[derive(Debug)]
pub struct WorthQueryApplicationAttemptDenial {
    subject: String,
    meaning: AttemptDenialMeaning,
}

/// The native storage case owns its category; authored refusals retain theirs.
/// Native execution and storage causes stay inline without duplicating their kind.
#[derive(Debug)]
enum AttemptDenialMeaning {
    Authored {
        kind: WorthQueryApplicationAttemptDenialKind,
        cause: AttemptDenialCause,
    },
    NativeStorage(worth_relational::facade::storage::RelationalStorageUnavailable),
    NativeExecution(worth_relational::facade::transactions::RelationalExecutionDenialCause),
}

/// Rich causes own their original box; native memory refusals stay inline.
/// Inspection preserves the original owner cause.
#[derive(Debug)]
enum AttemptDenialCause {
    ManagedIndex(worth_query_execution_contracts::facade::WorthQueryManagedIndexWorkDenial),
    UnobservedWrite(Box<WorthQueryApplicationUnobservedWrite>),
    SourceDisclosureParameters(Box<worth_query_admission::facade::application_query::WorthQueryApplicationQueryParameterDenial>),
    IndexedLookup(Box<worth_relational::facade::indexes::BoundedEntityFieldLookupDenial>),
    OutputObservation(Box<worth_query_execution_contracts::facade::ConsumedOutputVerificationStop>),
    RetainedInput(Box<worth_query_declaration::facade::application_operation::ApplicationRetainedInputDenial>),
    PersistentName(Box<worth_query_execution_naming::facade::WorthQueryOutputNameDenial>),
    KeyedEntity(Box<worth_query_execution_contracts::facade::WorthQueryKeyedEntityRefusal>),
    None,
    ApprovalEncoding(ApprovalEncodingDenial),
    NativeQueryRead(Box<worth_relational::facade::runtime::QueryReadExecutionStop>),
    RetainedSource(Box<crate::retained_decision_fact_denial::StoreDenial>),
    Expression(Box<worth_foundational::expression_api::ExpressionDenial>),
    Allocation(Box<worth_execution::ExecutionAllocationDenial>),
    RequestAuthority(
        Box<crate::authorization_denial::WorthQueryOperationAuthorizationDenial>,
    ),
}

struct ApprovalEncodingDenial(Box<dyn std::error::Error + Send + Sync>);

impl std::fmt::Debug for ApprovalEncodingDenial {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("ApprovalEncodingDenial")
    }
}

impl WorthQueryApplicationAttemptDenial {
    pub fn approval_encoding_rejected(
        subject: &str,
        cause: impl std::error::Error + Send + Sync + 'static,
    ) -> Self {
        Self::from_cause(
            WorthQueryApplicationAttemptDenialKind::InvalidAuthoritativeValue,
            subject.to_owned(),
            AttemptDenialCause::ApprovalEncoding(ApprovalEncodingDenial(Box::new(cause))),
        )
    }

    fn from_cause(
        kind: WorthQueryApplicationAttemptDenialKind,
        subject: String,
        cause: AttemptDenialCause,
    ) -> Self {
        Self {
            subject,
            meaning: AttemptDenialMeaning::Authored { kind, cause },
        }
    }

    const fn cause(&self) -> Option<&AttemptDenialCause> {
        match &self.meaning {
            AttemptDenialMeaning::Authored { cause, .. } => Some(cause),
            AttemptDenialMeaning::NativeStorage(_) | AttemptDenialMeaning::NativeExecution(_) => {
                None
            }
        }
    }
    pub fn relational_execution_cause(
        &self,
    ) -> Option<worth_relational::facade::transactions::RelationalExecutionDenialCause> {
        match &self.meaning {
            AttemptDenialMeaning::NativeExecution(cause) => Some(*cause),
            _ => None,
        }
    }

    pub fn new(kind: WorthQueryApplicationAttemptDenialKind, subject: impl Into<String>) -> Self {
        Self::from_cause(kind, subject.into(), AttemptDenialCause::None)
    }
}

impl From<worth_query_execution_layout::facade::schema_layout::WorthQueryUndeclaredRecordSelection>
    for WorthQueryApplicationAttemptDenial
{
    fn from(
        cause: worth_query_execution_layout::facade::schema_layout::WorthQueryUndeclaredRecordSelection,
    ) -> Self {
        Self::new(
            WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
            cause.into_subject(),
        )
    }
}

impl WorthQueryApplicationAttemptDenial {
    /// The attempt's request lost its authority: it was cancelled, passed
    /// its deadline, or its authentication expired.
    pub fn request_authority_lost(
        denial: crate::authorization_denial::WorthQueryOperationAuthorizationDenial,
    ) -> Self {
        Self::from_cause(
            WorthQueryApplicationAttemptDenialKind::CurrentAuthorityDenied,
            denial.subject().to_owned(),
            AttemptDenialCause::RequestAuthority(Box::new(denial)),
        )
    }

    pub fn authorization_denied(
        kind: WorthQueryApplicationAttemptDenialKind,
        denial: crate::authorization_denial::WorthQueryOperationAuthorizationDenial,
    ) -> Self {
        Self::from_cause(
            kind,
            denial.subject().to_owned(),
            AttemptDenialCause::RequestAuthority(Box::new(denial)),
        )
    }

    pub fn allocation_denied(
        subject: impl Into<String>,
        denial: worth_execution::ExecutionAllocationDenial,
    ) -> Self {
        Self::from_cause(
            WorthQueryApplicationAttemptDenialKind::AllocationDenied,
            subject.into(),
            AttemptDenialCause::Allocation(Box::new(denial)),
        )
    }

    /// Exact physical owner refusal behind AllocationDenied; not graph authority.
    pub fn retained_source_denied(
        kind: WorthQueryApplicationAttemptDenialKind,
        subject: &str,
        denial: crate::retained_decision_fact_denial::StoreDenial,
    ) -> Self {
        Self::from_cause(
            kind,
            subject.to_owned(),
            AttemptDenialCause::RetainedSource(Box::new(denial)),
        )
    }
    pub fn source_retention_interruption(
        &self,
    ) -> Option<worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption>
    {
        match self.cause() {
            Some(AttemptDenialCause::RetainedSource(denial)) => match denial.as_ref() {
                crate::retained_decision_fact_denial::StoreDenial::RequestInterruption(
                    interruption,
                ) => Some(*interruption),
                _ => None,
            },
            _ => None,
        }
    }
    pub fn allocation_denial(&self) -> Option<&worth_execution::ExecutionAllocationDenial> {
        match self.cause() {
            Some(AttemptDenialCause::Allocation(denial)) => Some(denial.as_ref()),
            Some(AttemptDenialCause::RetainedSource(denial)) => match denial.as_ref() {
                crate::retained_decision_fact_denial::StoreDenial::Allocation(denial) => {
                    Some(denial)
                }
                _ => None,
            },
            _ => None,
        }
    }

    pub fn kind(&self) -> WorthQueryApplicationAttemptDenialKind {
        match &self.meaning {
            AttemptDenialMeaning::Authored { kind, .. } => *kind,
            AttemptDenialMeaning::NativeExecution(cause) => {
                request_read::relational_read_kind(*cause)
            }
            AttemptDenialMeaning::NativeStorage(_) => {
                WorthQueryApplicationAttemptDenialKind::StorageUnavailable
            }
        }
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }

    /// The original Relational read refusal, including non-request causes.
    pub fn native_query_read_stop(
        &self,
    ) -> Option<&worth_relational::facade::runtime::QueryReadExecutionStop> {
        match self.cause() {
            Some(AttemptDenialCause::NativeQueryRead(stop)) => Some(stop),
            _ => None,
        }
    }

    /// The language denial behind a workflow condition or body requirement refusal.
    pub const fn expression(
        &self,
    ) -> Option<&worth_foundational::expression_api::ExpressionDenial> {
        match self.cause() {
            Some(AttemptDenialCause::Expression(denial)) => Some(denial),
            _ => None,
        }
    }

    /// The original authorization denial behind request-authority loss or
    /// approval readmission, including any retained native actor-source cause.
    pub const fn request_authority(
        &self,
    ) -> Option<&crate::authorization_denial::WorthQueryOperationAuthorizationDenial> {
        match self.cause() {
            Some(AttemptDenialCause::RequestAuthority(denial)) => Some(denial),
            _ => None,
        }
    }
}

pub mod unobserved_write;
pub use unobserved_write::WorthQueryApplicationUnobservedWrite;
pub mod keyed_entity;
pub mod output_observation;
pub mod persistent_name;
pub mod retained_input;
pub mod source_disclosure;

impl std::error::Error for WorthQueryApplicationAttemptDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.meaning {
            AttemptDenialMeaning::NativeExecution(cause) => return Some(cause),
            AttemptDenialMeaning::NativeStorage(cause) => return Some(cause),
            AttemptDenialMeaning::Authored { .. } => {}
        }
        match self.cause() {
            Some(AttemptDenialCause::ManagedIndex(cause)) => Some(cause),
            Some(AttemptDenialCause::SourceDisclosureParameters(cause)) => Some(cause.as_ref()),
            Some(AttemptDenialCause::IndexedLookup(denial)) => Some(denial.as_ref()),
            Some(AttemptDenialCause::OutputObservation(stop)) => Some(stop.as_ref()),
            Some(AttemptDenialCause::NativeQueryRead(stop)) => Some(stop.as_ref()),
            Some(AttemptDenialCause::RetainedSource(denial)) => Some(denial.as_ref()),
            Some(AttemptDenialCause::ApprovalEncoding(denial)) => Some(denial.0.as_ref()),
            Some(AttemptDenialCause::Allocation(denial)) => Some(denial.as_ref()),
            Some(AttemptDenialCause::RequestAuthority(denial)) => Some(denial.as_ref()),
            Some(AttemptDenialCause::PersistentName(denial)) => Some(denial.as_ref()),
            Some(AttemptDenialCause::KeyedEntity(keyed)) => Some(keyed.as_ref()),
            _ => None,
        }
    }
}

pub mod expression;
pub mod request_read;

pub mod capacity;
pub mod indexed_lookup;
pub mod managed_index;

pub mod decision_read_set;

mod court_doors_for_test;

worth_query_admission::query_denial_report!(WorthQueryApplicationAttemptDenial, denial => {
    use worth_query_admission::integration::denial_report::DenialDescription;
    use worth_query_admission::query_denial_description as describe;
    if let Some(cause) = denial.request_authority() {
        return DenialDescription::forward(cause);
    }
    match &denial.meaning {
        AttemptDenialMeaning::NativeExecution(cause) => return DenialDescription::forward(cause),
        AttemptDenialMeaning::NativeStorage(_) => return describe!(
            "query.attempt.storage", Unavailable, "The application attempt could not access storage."
        ).with_disposition(worth_execution::report::Disposition::Escalate),
        AttemptDenialMeaning::Authored { .. } => {}
    }
    match denial.cause() {
        Some(AttemptDenialCause::ManagedIndex(cause)) => return DenialDescription::forward(cause),
        Some(AttemptDenialCause::SourceDisclosureParameters(cause)) => return DenialDescription::forward(cause.as_ref()),
        Some(AttemptDenialCause::Allocation(cause)) => {
            if let worth_execution::ExecutionAllocationDenialClass::Request(cause) = cause.classify() {
                return DenialDescription::forward(&cause);
            }
        }
        _ => {}
    }
    let kind = denial.kind();
    if kind == WorthQueryApplicationAttemptDenialKind::ImmutableKeyColumn {
        return describe!(
            "query.attempt.immutable_key_column",
            InvalidInput,
            "A resolve-key column can only be set during entity creation."
        );
    }
    if kind == WorthQueryApplicationAttemptDenialKind::ReadOnlyColumn {
        return describe!(
            "query.attempt.read_only_column",
            InvalidInput,
            "A read-only column can only be set during entity creation."
        );
    }
    DenialDescription::forward(&kind)
});
