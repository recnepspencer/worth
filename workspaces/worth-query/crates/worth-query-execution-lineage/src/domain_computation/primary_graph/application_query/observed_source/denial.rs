/// Why an observed query source could not serve as a mutation's source
/// expectation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQuerySourceExpectationDenialKind {
    /// The exact admission authority refusal before any source work.
    AdmissionAuthorization,
    /// The operation declares a source expectation and none was bound.
    MissingExpectation,
    /// The source was observed by a different application runtime.
    ForeignApplication,
    /// The source was observed under a different installation.
    ForeignInstallation,
    /// The source was observed under a different schema or package.
    ForeignSchema,
    /// The source was observed under a different model root.
    ForeignModel,
    /// The source was not observed on the admitted product branch.
    ForeignBranch,
    /// A prepared source was consumed by a different admitted operation or product selection.
    ForeignOperation,
    /// The same source was observed with conflicting revisions.
    SourceChanged,
    /// The observation did not record a complete read footprint.
    IncompleteFootprint,
    /// The source does not come from the query or contract the operation expects.
    SourceContractMismatch,
    /// The source query's parameters do not match the operation input.
    SourceParametersMismatch,
    /// Comparing the source exceeded its canonical work budget.
    WorkBudgetExceeded,
    /// Constructing the source facts exceeded this request's preparation memory.
    PreparationMemoryExceeded,
    /// Exact backing or request stop while retaining a source payload.
    RetainedSourceStorageDenied,
    /// Managed expansion requires the genuine current Execution request.
    /// Legacy conversion without that request preserves evidence and refuses.
    ManagedSourceExpansionUnsupported,
}

/// Refusal to bind an observed query source as an admitted mutation's source
/// expectation.
///
/// Nothing was bound and the mutation did not run. [`Self::kind`] says why and
/// [`Self::subject`] names what was compared.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQuerySourceExpectationDenial {
    kind: WorthQuerySourceExpectationDenialKind,
    subject: String,
    retention_denial: Option<crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StoreDenial>,
    authorization_denial: Option<Box<crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenial>>,
}

impl WorthQuerySourceExpectationDenial {
    pub const fn kind(&self) -> WorthQuerySourceExpectationDenialKind {
        self.kind
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }

    pub(crate) fn source_retention_denied(
        subject: &str,
        denial: crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StoreDenial,
    ) -> Self {
        Self {
            kind: WorthQuerySourceExpectationDenialKind::RetainedSourceStorageDenied,
            subject: subject.to_owned(),
            retention_denial: Some(denial),
            authorization_denial: None,
        }
    }
    /// The original caller interruption while retaining this source's facts.
    pub fn retention_interruption(
        &self,
    ) -> Option<worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption>
    {
        match &self.retention_denial {
            Some(crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StoreDenial::RequestInterruption(stop)) => Some(*stop),
            _ => None,
        }
    }

    /// The exact original Execution request stop during source conversion.
    pub fn execution_denial(&self) -> Option<&worth_execution::WorkCeilingDenial> {
        match &self.retention_denial {
            Some(crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StoreDenial::ExecutionRequest(cause)) => Some(cause),
            _ => None,
        }
    }
    pub(crate) fn retention_denial(&self) -> Option<&crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StoreDenial>{
        self.retention_denial.as_ref()
    }

    pub fn allocation_denial(&self) -> Option<&worth_execution::ExecutionAllocationDenial> {
        match &self.retention_denial {
            Some(crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StoreDenial::Allocation(denial)) => Some(denial), _ => None,
        }
    }

    /// The original admission refusal, including its exact authorization cause.
    pub fn authorization_denial(
        &self,
    ) -> Option<&crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenial>
    {
        self.authorization_denial.as_deref()
    }

    pub(crate) fn admission_authorization(
        subject: &str,
        denial: crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenial,
    ) -> Self {
        Self {
            kind: WorthQuerySourceExpectationDenialKind::AdmissionAuthorization,
            subject: subject.to_owned(),
            retention_denial: None,
            authorization_denial: Some(Box::new(denial)),
        }
    }
    #[doc(hidden)]
    pub fn new_missing(subject: impl Into<String>) -> Self {
        Self::new(
            WorthQuerySourceExpectationDenialKind::MissingExpectation,
            subject,
        )
    }

    pub(crate) fn new(
        kind: WorthQuerySourceExpectationDenialKind,
        subject: impl Into<String>,
    ) -> Self {
        Self::from_kind(kind, subject.into())
    }

    fn from_kind(kind: WorthQuerySourceExpectationDenialKind, subject: String) -> Self {
        if kind == WorthQuerySourceExpectationDenialKind::AdmissionAuthorization {
            return Self::admission_authorization(
                &subject,
                crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenial::inconsistent(&subject),
            );
        }
        Self {
            kind,
            subject,
            retention_denial: None,
            authorization_denial: None,
        }
    }
}

/// Crate-boundary internal port for `WorthQuerySourceExpectationDenial`
/// construction and retention evidence access. Never exported on
/// `worth-query-execution::facade` or Host.
pub trait SourceExpectationDenialInternalPort: Sized {
    fn from_kind_and_subject(
        kind: WorthQuerySourceExpectationDenialKind,
        subject: impl Into<String>,
    ) -> Self;
    fn source_retention_denied(
        subject: &str,
        denial: crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StoreDenial,
    ) -> Self;
    fn admission_authorization(
        subject: &str,
        denial: crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenial,
    ) -> Self;
    fn retention_denial(
        &self,
    ) -> Option<
        &crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StoreDenial,
    >;
}

impl SourceExpectationDenialInternalPort for WorthQuerySourceExpectationDenial {
    fn from_kind_and_subject(
        kind: WorthQuerySourceExpectationDenialKind,
        subject: impl Into<String>,
    ) -> Self {
        Self::new(kind, subject)
    }

    fn source_retention_denied(
        subject: &str,
        denial: crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StoreDenial,
    ) -> Self {
        Self::source_retention_denied(subject, denial)
    }

    fn admission_authorization(
        subject: &str,
        denial: crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenial,
    ) -> Self {
        Self::admission_authorization(subject, denial)
    }

    fn retention_denial(
        &self,
    ) -> Option<
        &crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StoreDenial,
    >{
        Self::retention_denial(self)
    }
}

impl worth_execution::ChargedBytes for WorthQuerySourceExpectationDenial {
    fn additional_charged_bytes(&self) -> u64 {
        // A native retained-source storage refusal has no resident-error quote.
        // It may be returned, but may not be retained as an underfunded computation error.
        if self.retention_denial.is_some() {
            u64::MAX
        } else {
            (self.subject.capacity() as u64).saturating_add(
                self.authorization_denial.as_ref().map_or(0, |cause| {
                    (std::mem::size_of_val(cause.as_ref()) as u64).saturating_add(
                        worth_execution::ChargedBytes::additional_charged_bytes(cause.as_ref()),
                    )
                }),
            )
        }
    }
}

mod court_doors_for_test;

worth_query_admission::query_denial_report!(WorthQuerySourceExpectationDenial, denial => {
    use worth_query_admission::query_denial_description as describe;
    use WorthQuerySourceExpectationDenialKind as Kind;
    if let Some(cause) = &denial.authorization_denial {
        return describe!("query.source_expectation", from cause.as_ref(), "Source expectation authorization was refused.");
    }
    if let Some(cause) = denial.execution_denial() {
        return describe!("query.source_expectation", from cause, "Source expectation execution was refused.");
    }
    if let Some(cause) = denial.retention_interruption() {
        return describe!("query.source_expectation", from &cause, "Source expectation retention was interrupted.");
    }
    match denial.kind {
        Kind::MissingExpectation | Kind::SourceContractMismatch | Kind::SourceParametersMismatch
        | Kind::ManagedSourceExpansionUnsupported => describe!("query.source_expectation", InvalidInput, "The requested source expectation is unsupported."),
        Kind::WorkBudgetExceeded | Kind::PreparationMemoryExceeded => describe!("query.source_expectation", Exhausted, "Source expectation exceeded its resource limit."),
        Kind::SourceChanged => describe!("query.source_expectation", Conflict, "The observed source has changed.")
            .with_disposition(worth_execution::report::Disposition::Retry(worth_execution::report::RetryHint::AfterBasisAdvance)),
        Kind::RetainedSourceStorageDenied => describe!("query.source_expectation", Unavailable, "The observed source could not be retained."),
        Kind::AdmissionAuthorization | Kind::ForeignApplication | Kind::ForeignInstallation
        | Kind::ForeignSchema | Kind::ForeignModel | Kind::ForeignBranch | Kind::ForeignOperation =>
            describe!("query.source_expectation", Authorization, "The source expectation lacks matching authority."),
        Kind::IncompleteFootprint => describe!("query.source_expectation", Defect, "The source observation is incomplete."),
    }
}; denial => {
    if let Some(cause) = &denial.authorization_denial {
        return Some(cause.as_ref());
    }
    denial.execution_denial().map(|cause| cause as &dyn std::error::Error)
});
