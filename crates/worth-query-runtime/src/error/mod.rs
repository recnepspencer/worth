//! The opaque 8-byte refusal type of the query runtime and public facades.
//!
//! `Error` wraps a boxed `ErrorBox` (`size_of::<Error>() == 8`) so every
//! `Result<_, Error>` stays one machine word on hot paths and never exposes
//! raw internal engine error enums on the userland `worth-query-host` root.

mod constructors;
mod convert;
mod demanded;
mod detail;
mod external;
mod inner;
mod spec;
mod types;
mod unknown;

use std::fmt;

use worth_id::{BranchId, CommitId, EntityId, RefusalKind};
use worth_query_decl::lowering::{WorthAnswer, WorthProducer};

pub use demanded::Demanded;
pub use detail::{
    error_backup_indeterminate, error_closed_effect, error_from_answer_refusal, error_from_inner,
    error_inner, error_into_inner, error_is_store_outside_coverage, error_schedule_failures,
    fatal_schedule_cause, OpenErrorExt,
};
pub use inner::ErrorInner;
pub use types::{
    AnswerRefusal, CursorRefusal, EmissionOwner, ErrorKind, FormulaFault, GateRefusal,
    IdempotencyUnknownReason, Interruption, RecipeBinding, RefusalSpec, RefusedProducer, Violation,
    WriteReason, WriteViolation,
};
pub use unknown::Unknown;

/// Opaque 8-byte refusal returned by `worth-query-host`, `worth-query-open`,
/// and `worth-query-ops`.
#[derive(Clone, Debug)]
pub struct Error(Box<ErrorBox>);

#[derive(Clone, Debug)]
struct ErrorBox {
    inner: ErrorInner,
    gate: Option<GateRefusal>,
}

impl Error {
    pub(crate) fn from_inner(inner: ErrorInner) -> Self {
        let gate = extract_gate(&inner);
        Self(Box::new(ErrorBox { inner, gate }))
    }

    pub(crate) fn inner(&self) -> &ErrorInner {
        &self.0.inner
    }

    pub(crate) fn into_inner(self) -> ErrorInner {
        self.0.inner
    }

    /// The zero-based failing action and its original refusal, if item-local.
    pub fn batch_item(&self) -> Option<(usize, &Self)> {
        if let ErrorInner::BatchItem { index, source } = self.inner() {
            Some((*index, source))
        } else {
            None
        }
    }
    /// Coarse S8-safe refusal kind from [`Self::spec`].
    pub fn kind(&self) -> RefusalKind {
        self.spec().kind
    }

    /// Closed userland refusal category.
    pub fn category(&self) -> ErrorKind {
        spec::error_kind(self)
    }

    /// Stable machine-readable refusal metadata, including S8 oracle posture.
    pub fn spec(&self) -> worth_id::ErrorSpec {
        spec::refusal_spec(self)
    }

    /// Stable SCREAMING_SNAKE error code from [`Self::spec`].
    pub fn code(&self) -> &'static str {
        self.spec().code
    }

    /// Whether resubmitting the identical request may succeed once transient
    /// contention clears.
    pub fn is_retryable(&self) -> bool {
        self.spec().retryable
    }

    /// The WAL may have landed. Reconcile after recovery before retrying.
    pub fn is_indeterminate(&self) -> bool {
        matches!(self.inner(), ErrorInner::Indeterminate)
    }
    /// The release fence withheld this response.
    pub fn is_release_unavailable(&self) -> bool {
        matches!(self.inner(), ErrorInner::ReleaseUnavailable)
    }

    /// Whether a fresh attempt can resolve this publication race.
    pub fn is_lost_race(&self) -> bool {
        if let ErrorInner::Relational(error) = self.inner() {
            return error.is_lost_race();
        }
        matches!(self.inner(), ErrorInner::HeadMoved { .. })
    }

    /// Both transactional conflicts and contention are retryable.
    pub fn is_conflict(&self) -> bool {
        matches!(
            self.inner(),
            ErrorInner::ScheduleFailures(failures)
                if matches!(failures.as_slice(), [(_, cause)] if cause.is_conflict())
        ) || matches!(
            self.inner(),
            ErrorInner::Relational(e) if matches!(**e, worth_relational::Error::Conflict(_))
        ) || matches!(self.inner(), ErrorInner::Contended { .. })
    }

    /// Whether the home can no longer serve requests.
    pub fn is_fatal(&self) -> bool {
        self.is_indeterminate()
            || matches!(
                self.inner(),
                ErrorInner::Store(e)
                    if matches!(**e, worth_store::Error::Crashed | worth_store::Error::Poisoned)
            )
            || matches!(self.inner(), ErrorInner::Relational(e) if e.is_fatal())
            || matches!(
                self.inner(),
                ErrorInner::ScheduleFailures(failures)
                    if failures.iter().any(|(_, cause)| cause.is_fatal())
            )
    }

    /// What interrupted the attempt before it had an answer: cancelled, timed
    /// out, over budget, worker panic, or unreadable storage.
    pub fn interruption(&self) -> Option<Interruption> {
        if let ErrorInner::Exec(error) = self.inner() {
            return Some(Interruption::from_execution_stop(error.stop()));
        }
        if let ErrorInner::DemandStopped(stop) = self.inner() {
            return Some(Interruption::from_execution_stop(*stop));
        }
        if let ErrorInner::Relational(error) = self.inner() {
            return match error.interruption()? {
                worth_relational::Stop::Execution(stop) => {
                    Some(Interruption::from_execution_stop(stop))
                }
                worth_relational::Stop::Storage => Some(Interruption::Storage),
            };
        }
        matches!(self.inner(), ErrorInner::Store(_)).then_some(Interruption::Storage)
    }

    /// Decoded refusal payload when required producer `W` refused the commit.
    pub fn producer_refusal<W: WorthProducer>(&self) -> Option<W::Refusal> {
        let ErrorInner::ProducerRefused(refused) = self.inner() else {
            return None;
        };
        refused.of::<W>()?.ok()
    }

    /// Checked refusal decode when required producer `W` refused the commit.
    pub fn producer_refusal_checked<W: WorthProducer>(&self) -> Option<Result<W::Refusal, Error>> {
        let ErrorInner::ProducerRefused(refused) = self.inner() else {
            return None;
        };
        refused.of::<W>()
    }

    /// Producer name and subject when a required producer refused the commit.
    pub fn producer_refusal_meta(&self) -> Option<(&'static str, EntityId)> {
        let ErrorInner::ProducerRefused(refused) = self.inner() else {
            return None;
        };
        Some((refused.producer(), refused.subject()))
    }

    /// Decoded refusal payload when supplied answer `A`'s check refused.
    pub fn answer_refusal<A: WorthAnswer>(&self) -> Option<A::Refusal> {
        let ErrorInner::AnswerRefused(refused) = self.inner() else {
            return None;
        };
        refused.reason::<A>()
    }

    /// Canonical bytes of an answer refusal, when an answer check refused.
    pub fn answer_refusal_bytes(&self) -> Option<&[u8]> {
        let ErrorInner::AnswerRefused(refused) = self.inner() else {
            return None;
        };
        Some(refused.as_bytes())
    }

    /// The declared invariant violation that refused the write.
    pub fn invariant(&self) -> Option<&Violation> {
        let ErrorInner::Invariant(violation) = self.inner() else {
            return None;
        };
        Some(violation)
    }

    /// The formula admission fault that refused the write.
    pub fn formula(&self) -> Option<&FormulaFault> {
        let ErrorInner::Formula(fault) = self.inner() else {
            return None;
        };
        Some(fault)
    }

    /// The branch policy gate that refused the operation.
    pub fn gate(&self) -> Option<&GateRefusal> {
        self.0.gate.as_ref()
    }

    /// The missing or undisclosed entity id on a `NotFound` refusal.
    pub fn not_found(&self) -> Option<EntityId> {
        let ErrorInner::NotFound(entity) = self.inner() else {
            return None;
        };
        Some(*entity)
    }

    /// The subject requiring fresh step-up authentication.
    pub fn step_up_subject(&self) -> Option<EntityId> {
        let ErrorInner::StepUpRequired(entity, _) = self.inner() else {
            return None;
        };
        Some(*entity)
    }

    /// Why a pagination cursor was refused.
    pub fn cursor_refusal(&self) -> Option<CursorRefusal> {
        let ErrorInner::Cursor(refusal) = self.inner() else {
            return None;
        };
        Some(*refusal)
    }

    /// The field withheld or redacted from the reader.
    pub fn withheld_field(&self) -> Option<&'static str> {
        let ErrorInner::Withheld { field } = self.inner() else {
            return None;
        };
        Some(*field)
    }

    /// The producer name, subject, and contract defect when a producer broke
    /// its declared contract (S8-masked before reaching unauthorized readers).
    pub fn producer_defect(
        &self,
    ) -> Option<(&'static str, EntityId, worth_relational::ProducerDefect)> {
        let ErrorInner::ProducerDefect {
            producer,
            subject,
            defect,
        } = self.inner()
        else {
            return None;
        };
        Some((*producer, *subject, *defect))
    }

    /// Intent and coverage released by action admission after its authority checks.
    pub fn step_up_challenge(
        &self,
    ) -> Option<(worth_authz::IntentDigest, worth_authz::GrantTarget)> {
        let ErrorInner::StepUpRequired(subject, Some(intent)) = self.inner() else {
            return None;
        };
        Some((*intent, worth_authz::GrantTarget::Entity(*subject)))
    }
    pub fn write_violation(&self) -> Option<&WriteViolation> {
        if let ErrorInner::Write(v) = self.inner() {
            Some(v)
        } else {
            None
        }
    }
    pub fn recipe_binding(&self) -> Option<(&'static str, RecipeBinding)> {
        let ErrorInner::RecipeBinding { recipe, reason } = self.inner() else {
            return None;
        };
        Some((recipe, *reason))
    }
    /// Reader-to-supplier dependency path in declaration order.
    pub fn producer_order(
        &self,
    ) -> Option<(
        worth_relational::OrderProblem,
        &[worth_relational::DependencyStep],
    )> {
        let ErrorInner::ProducerOrder { problem, path } = self.inner() else {
            return None;
        };
        Some((*problem, path))
    }

    /// The declared reach name and exhausted traversal limit when a reach
    /// query could not finish within its bound.
    pub fn reach_incomplete(&self) -> Option<(&'static str, worth_relational::TraversalLimit)> {
        let ErrorInner::ReachIncomplete { reach, limit } = self.inner() else {
            return None;
        };
        Some((*reach, *limit))
    }

    /// The row and field name when a derived field formula could not be evaluated.
    pub fn derived_field(&self) -> Option<(&'static str, &'static str)> {
        let ErrorInner::DerivedField { row, field, .. } = self.inner() else {
            return None;
        };
        Some((*row, *field))
    }

    /// The producer and root table names when opening refused a ranked
    /// producer missing its scheduling footprint or global barrier.
    pub fn missing_ranked_footprint(&self) -> Option<(&'static str, &'static str)> {
        let ErrorInner::Schema { producer, root } = self.inner() else {
            return None;
        };
        Some((*producer, *root))
    }

    /// The stale commit id on a `SnapshotStale` refusal.
    pub fn snapshot_stale_commit(&self) -> Option<CommitId> {
        let ErrorInner::SnapshotStale { commit } = self.inner() else {
            return None;
        };
        Some(*commit)
    }

    /// Expected and observed positions from the same failed comparison.
    pub fn moved_heads(
        &self,
    ) -> Option<&(worth_relational::BranchHead, worth_relational::BranchHead)> {
        let ErrorInner::HeadMoved { heads, .. } = self.inner() else {
            return None;
        };
        heads.as_deref()
    }
    pub fn stale_plan_reason(&self) -> Option<worth_relational::StalePlanReason> {
        if let ErrorInner::Relational(error) = self.inner()
            && let worth_relational::Error::StalePlan(reason) = **error
        {
            return Some(reason);
        }
        matches!(self.inner(), ErrorInner::HeadMoved { .. })
            .then_some(worth_relational::StalePlanReason::HeadMoved)
    }

    /// The moved branch id on a `HeadMoved` refusal.
    pub fn head_moved_branch(&self) -> Option<BranchId> {
        let ErrorInner::HeadMoved { branch, .. } = self.inner() else {
            return None;
        };
        Some(*branch)
    }
}

fn extract_gate(inner: &ErrorInner) -> Option<GateRefusal> {
    let ErrorInner::Relational(error) = inner else {
        return None;
    };
    let gate = gate_of(error)?;
    let spec = error.spec();
    Some(GateRefusal::new(gate, spec.gate_reason, spec.gate_subject))
}

fn gate_of(error: &worth_relational::Error) -> Option<worth_authz::GateId> {
    if let worth_relational::Error::GateRefused { gate, .. } = error {
        return Some(*gate);
    }
    if let worth_relational::Error::Stage { cause, .. } = error {
        return gate_of(cause);
    }
    None
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        spec::fmt_inner(self.inner(), f)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Some((_, source)) = self.batch_item() {
            return Some(source);
        }
        if let ErrorInner::Declaration(error) = self.inner() {
            return Some(error.as_ref());
        }
        if let ErrorInner::Relational(error) = self.inner() {
            return Some(error.as_ref());
        }
        if let ErrorInner::Store(error) = self.inner() {
            return Some(error.as_ref());
        }
        if let ErrorInner::Authz(error) = self.inner() {
            return Some(error.as_ref());
        }
        if let ErrorInner::Exec(error) = self.inner() {
            return Some(error);
        }
        None
    }
}
