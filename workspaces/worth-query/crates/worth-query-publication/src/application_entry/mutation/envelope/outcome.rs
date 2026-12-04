//! Results are exposed only through a token issued by the committed request.
use super::*;
pub struct WorthQueryEditStageToken<Result, Denial = ()> {
    pub(super) brand: Arc<()>,
    pub(super) ordinal: usize,
    pub(super) values: Arc<super::stage_values::SettledStage<Result, Denial>>,
}
impl<R, D> WorthQueryEditStageToken<R, D> {
    pub const fn ordinal(&self) -> usize {
        self.ordinal
    }
}
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum WorthQueryEditStageResultDenial {
    ForeignEnvelope,
    StageValueUnavailable,
}
pub struct WorthQueryEditEnvelopeReceipt {
    pub(super) receipt: WorthQueryApplicationCommitReceipt,
    pub(super) stage_count: usize,
    pub(super) brand: Arc<()>,
}
impl WorthQueryEditEnvelopeReceipt {
    pub fn receipt(&self) -> &WorthQueryApplicationCommitReceipt {
        &self.receipt
    }
    fn stage<'stage, R, D>(
        &'stage self,
        token: &'stage WorthQueryEditStageToken<R, D>,
    ) -> Result<&'stage RetainedAuthoredStageResult<R>, WorthQueryEditStageResultDenial> {
        if !Arc::ptr_eq(&self.brand, &token.brand) {
            return Err(WorthQueryEditStageResultDenial::ForeignEnvelope);
        }
        token
            .values
            .result
            .get()
            .ok_or(WorthQueryEditStageResultDenial::StageValueUnavailable)
    }
    pub fn result<'stage, R, D>(
        &'stage self,
        token: &'stage WorthQueryEditStageToken<R, D>,
    ) -> Result<&'stage R, WorthQueryEditStageResultDenial> {
        self.stage(token).map(|stage| &stage.result)
    }
    pub fn stage_identity<'stage, R, D>(
        &'stage self,
        token: &'stage WorthQueryEditStageToken<R, D>,
    ) -> Result<&'stage ApplicationEditStageIdentity, WorthQueryEditStageResultDenial> {
        self.stage(token).map(|stage| &stage.identity)
    }
    pub fn stage_receipt<'stage, R, D>(
        &'stage self,
        token: &'stage WorthQueryEditStageToken<R, D>,
    ) -> Result<&'stage WorthQueryApplicationCommitReceipt, WorthQueryEditStageResultDenial> {
        self.stage(token)?
            .receipt
            .as_ref()
            .ok_or(WorthQueryEditStageResultDenial::StageValueUnavailable)
    }
    pub fn into_stage_result<R, D>(
        self,
        token: WorthQueryEditStageToken<R, D>,
    ) -> Result<(WorthQueryApplicationCommitReceipt, R), WorthQueryEditStageResultDenial> {
        if !Arc::ptr_eq(&self.brand, &token.brand) {
            return Err(WorthQueryEditStageResultDenial::ForeignEnvelope);
        }
        let retained = Arc::into_inner(token.values)
            .and_then(|values| values.result.into_inner())
            .ok_or(WorthQueryEditStageResultDenial::StageValueUnavailable)?;
        Ok((self.receipt, retained.result))
    }
    pub fn stage_count(&self) -> usize {
        self.stage_count
    }
}
/// Committed carries live stage results. Canonically readmitted replay carries
/// recovered commit evidence; no handler runs and no live receipt or result is
/// reconstructed (milestone 3, D1675/D1676, superseding D1637).
pub enum WorthQueryEditEnvelopeOutcome {
    /// Resolution-only entry found no record; it executed no supplier/handler.
    Unseen,
    Committed(WorthQueryEditEnvelopeReceipt),
    AlreadyCommitted(WorthQueryApplicationCommitReceipt),
    IdempotencyIntentDrift,
    RecoveredCommitted(WorthQueryRecoveredApplicationCommitReceipt),
    Uncommitted(WorthQueryApplicationUncommitted),
    DomainDenied(WorthQueryEditStageDomainDenial),
    StageExecutionDenied(WorthQueryEditStageExecutionDenial),
    Cancelled {
        stage: usize,
    },
    DeadlineExceeded {
        stage: usize,
    },
    AdmissionBasisChanged(DeclaredEditStage),
    StageAfterProducer(DeclaredEditDependency),
    CyclicStages(DeclaredEditScopeCycle),
    Empty,
}

/// A domain denial belongs to the request and its exact authored stage; the
/// original Native cleanup/recovery outcome remains owned alongside it.
pub struct WorthQueryEditStageDomainDenial {
    pub(super) identity: ApplicationEditStageIdentity,
    pub(super) binding: &'static str,
    pub(super) brand: Arc<()>,
    pub(super) outcome: Option<WorthQueryApplicationUncommitted>,
    pub(super) domain_refusal_code: Option<String>,
}
impl std::fmt::Debug for WorthQueryEditStageDomainDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryEditStageDomainDenial")
            .finish_non_exhaustive()
    }
}

impl WorthQueryEditStageDomainDenial {
    pub fn commit_outcome(&self) -> Option<&WorthQueryApplicationUncommitted> {
        self.outcome.as_ref()
    }
    /// Transfer the original cleanup/recovery owner after projecting the denial.
    pub fn into_commit_outcome(self) -> Option<WorthQueryApplicationUncommitted> {
        self.outcome
    }
    pub fn into_stage_denial<R, D>(
        self,
        token: WorthQueryEditStageToken<R, D>,
    ) -> Result<D, WorthQueryEditStageResultDenial> {
        if !Arc::ptr_eq(&self.brand, &token.brand) {
            return Err(WorthQueryEditStageResultDenial::ForeignEnvelope);
        }
        Arc::into_inner(token.values)
            .and_then(|values| values.denial.into_inner())
            .ok_or(WorthQueryEditStageResultDenial::StageValueUnavailable)
    }
    pub fn identity(&self) -> &ApplicationEditStageIdentity {
        &self.identity
    }
    pub fn binding(&self) -> &'static str {
        self.binding
    }
    /// The refusing handler's structural code when its binding denies with the
    /// stock `WorthQueryOperationBodyDenial` or `WorthQueryDomainRefusal`;
    /// `None` for an application's own denial type. Never its message.
    pub fn domain_refusal_code(&self) -> Option<&str> {
        self.domain_refusal_code.as_deref()
    }
    pub fn denial<'stage, R, D>(
        &'stage self,
        token: &'stage WorthQueryEditStageToken<R, D>,
    ) -> Result<&'stage D, WorthQueryEditStageResultDenial> {
        if !Arc::ptr_eq(&self.brand, &token.brand) || token.ordinal != self.identity.ordinal() {
            return Err(WorthQueryEditStageResultDenial::ForeignEnvelope);
        }
        token
            .values
            .denial
            .get()
            .ok_or(WorthQueryEditStageResultDenial::StageValueUnavailable)
    }
}

/// The exact execution or interruption cause, beside its original abort outcome.
#[derive(Debug)]
pub struct WorthQueryEditStageExecutionDenial {
    pub(super) failure: AuthoredStageExecutionDenial,
    pub(super) outcome: WorthQueryApplicationUncommitted,
}
impl WorthQueryEditStageExecutionDenial {
    pub fn identity(&self) -> &ApplicationEditStageIdentity {
        &self.failure.identity
    }
    pub fn binding(&self) -> &'static str {
        self.failure.binding
    }
    pub fn cause(&self) -> &AuthoredStageExecutionCause {
        &self.failure.cause
    }
    pub fn commit_outcome(&self) -> &WorthQueryApplicationUncommitted {
        &self.outcome
    }
    /// Transfer the original cleanup/recovery owner after projecting the cause.
    pub fn into_commit_outcome(self) -> WorthQueryApplicationUncommitted {
        self.outcome
    }
}

impl std::fmt::Debug for WorthQueryEditEnvelopeOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unseen => f.write_str("Unseen"),
            Self::Committed(value) => f
                .debug_struct("Committed")
                .field("receipt", &value.receipt)
                .field("stage_count", &value.stage_count())
                .finish_non_exhaustive(),
            Self::AlreadyCommitted(value) => {
                f.debug_tuple("AlreadyCommitted").field(value).finish()
            }
            Self::IdempotencyIntentDrift => f.write_str("IdempotencyIntentDrift"),
            Self::RecoveredCommitted(value) => {
                f.debug_tuple("RecoveredCommitted").field(value).finish()
            }
            Self::Uncommitted(value) => f.debug_tuple("Uncommitted").field(value).finish(),
            Self::DomainDenied(value) => f
                .debug_struct("DomainDenied")
                .field("stage", &value.identity)
                .field("binding", &value.binding)
                .field("abort", &value.outcome)
                .finish_non_exhaustive(),
            Self::StageExecutionDenied(value) => f
                .debug_struct("StageExecutionDenied")
                .field("failure", &value.failure)
                .field("abort", &value.outcome)
                .finish(),
            Self::Cancelled { stage } => f.debug_struct("Cancelled").field("stage", stage).finish(),
            Self::DeadlineExceeded { stage } => f
                .debug_struct("DeadlineExceeded")
                .field("stage", stage)
                .finish(),
            Self::AdmissionBasisChanged(value) => {
                f.debug_tuple("AdmissionBasisChanged").field(value).finish()
            }
            Self::StageAfterProducer(value) => {
                f.debug_tuple("StageAfterProducer").field(value).finish()
            }
            Self::CyclicStages(value) => f.debug_tuple("CyclicStages").field(value).finish(),
            Self::Empty => f.write_str("Empty"),
        }
    }
}

pub(super) fn settled<D: 'static, R>(
    stage: usize,
    identity: ApplicationEditStageIdentity,
    binding: &'static str,
    brand: Arc<()>,
    values: &super::stage_values::StageValues<R, D>,
    outcome: crate::application_entry::mutation::WorthQueryApplicationMutationOutcome<D, R>,
) -> WorthQueryEditEnvelopeOutcome {
    use crate::application_entry::mutation::WorthQueryApplicationMutationOutcome as Outcome;
    match outcome {
        Outcome::AlreadyCommitted(receipt) => {
            WorthQueryEditEnvelopeOutcome::AlreadyCommitted(receipt)
        }
        Outcome::IdempotencyIntentDrift => WorthQueryEditEnvelopeOutcome::IdempotencyIntentDrift,
        Outcome::RecoveredCommitted(receipt) => {
            WorthQueryEditEnvelopeOutcome::RecoveredCommitted(receipt)
        }
        Outcome::Commit(cause) => WorthQueryEditEnvelopeOutcome::Uncommitted(cause),
        Outcome::Cancelled => WorthQueryEditEnvelopeOutcome::Cancelled { stage },
        Outcome::DeadlineExceeded => WorthQueryEditEnvelopeOutcome::DeadlineExceeded { stage },
        Outcome::DomainDenied(denial) => {
            let domain_refusal_code =
                crate::domain_refusal_code::stock_domain_refusal_code(&denial);
            values.retain_denial(denial);
            WorthQueryEditEnvelopeOutcome::DomainDenied(WorthQueryEditStageDomainDenial {
                identity,
                binding,
                brand,
                outcome: None,
                domain_refusal_code,
            })
        }
        Outcome::Committed { .. } => unreachable!("preparation never publishes a candidate"),
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryEditStageResultDenial, "query.edit.stage_result", "The edit stage result could not be read.",
    match {
        Self::ForeignEnvelope => (Authorization),
        Self::StageValueUnavailable => (Unavailable),
    }
);

worth_query_admission::query_denial_report!(
    WorthQueryEditStageDomainDenial,
    "query.edit.stage.domain",
    Invariant,
    "The application edit stage was refused."
);
impl std::error::Error for WorthQueryEditStageDomainDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.outcome
            .as_ref()
            .map(|cause| cause as &dyn std::error::Error)
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryEditStageExecutionDenial, forwarding failure
);
