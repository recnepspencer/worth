//! Runtime-only free functions for inspecting and constructing [`Error`].
//!
//! These functions live at crate scope in `worth-query-runtime` rather than as
//! inherent methods on `Error`, so `worth-query-host` never exposes internal
//! engine error payloads to userland callers.

use worth_id::{BranchId, EntityId, HomeId};
use worth_query_decl::lowering::ProducerRefusal;

use super::{AnswerRefusal, Error, ErrorInner};

pub fn error_inner(error: &Error) -> &ErrorInner {
    error.inner()
}

pub fn error_from_inner(inner: ErrorInner) -> Error {
    Error::from_inner(inner)
}

pub fn error_into_inner(error: Error) -> ErrorInner {
    error.into_inner()
}

pub fn error_closed_effect(error: &Error) -> Option<u64> {
    let ErrorInner::Relational(inner) = error.inner() else {
        return None;
    };
    if let worth_relational::Error::EffectClosed { effect } = inner.as_ref() {
        return Some(*effect);
    }
    None
}

pub fn error_foreign_home(error: &Error) -> Option<HomeId> {
    if let ErrorInner::Store(inner) = error.inner()
        && let worth_store::Error::ForeignHome { found, .. } = inner.as_ref()
    {
        return Some(*found);
    }
    None
}

pub fn error_revoked_later(error: &Error) -> Option<&worth_home::PrefixReport> {
    let ErrorInner::RevokedLater(report) = error.inner() else {
        return None;
    };
    Some(report)
}

pub fn error_is_store_outside_coverage(error: &Error) -> bool {
    matches!(
        error.inner(),
        ErrorInner::Store(inner) if **inner == worth_store::Error::OutsideCoverage
    )
}

pub fn error_schedule_failures(error: &Error) -> Option<&[(EntityId, Error)]> {
    let ErrorInner::ScheduleFailures(failures) = error.inner() else {
        return None;
    };
    Some(failures)
}

pub fn error_backup_indeterminate(error: &Error) -> Option<worth_store::BackupId> {
    let ErrorInner::Store(inner) = error.inner() else {
        return None;
    };
    if let worth_store::Error::BackupIndeterminate { id } = inner.as_ref() {
        return Some(*id);
    }
    None
}

pub fn error_speculative_cut(
    error: &Error,
) -> Option<(&worth_store::RecoveryPoint, Option<BranchId>)> {
    let ErrorInner::SpeculativeCut { point, gesture } = error.inner() else {
        return None;
    };
    Some((point.as_ref(), *gesture))
}

/// Opening and recovery error inspection on [`Error`], shared by
/// `worth-query-open` and `worth-query-ops` (via `OpsErrorExt: OpenErrorExt`).
// v2-guard: law-trait
pub trait OpenErrorExt {
    /// When restore stopped because later archive records withdrew authority,
    /// returns the inspected prefix report.
    fn revoked_later(&self) -> Option<&worth_home::PrefixReport>;

    /// When a restore stopped at a speculative cut, returns the cut point and
    /// any active gesture branch.
    fn speculative_cut(&self) -> Option<(&worth_store::RecoveryPoint, Option<BranchId>)>;

    /// When an operation received a handle from a different home, returns
    /// the foreign home id.
    fn foreign_home(&self) -> Option<HomeId>;
}

impl OpenErrorExt for Error {
    fn revoked_later(&self) -> Option<&worth_home::PrefixReport> {
        error_revoked_later(self)
    }

    fn speculative_cut(&self) -> Option<(&worth_store::RecoveryPoint, Option<BranchId>)> {
        error_speculative_cut(self)
    }

    fn foreign_home(&self) -> Option<HomeId> {
        error_foreign_home(self)
    }
}

pub fn error_from_answer_refusal(
    name: &'static str,
    reason: &impl ProducerRefusal,
) -> Result<Error, Error> {
    let refusal = AnswerRefusal::new(name, reason)?;
    Ok(Error::from_inner(ErrorInner::AnswerRefused(Box::new(
        refusal,
    ))))
}

pub fn fatal_schedule_cause(error: &Error) -> Option<worth_relational::Error> {
    if let ErrorInner::ScheduleFailures(failures) = error.inner() {
        return failures
            .iter()
            .find_map(|(_, cause)| fatal_schedule_cause(cause));
    }
    if let ErrorInner::Store(inner) = error.inner()
        && error.is_fatal()
    {
        return Some(worth_relational::Error::Store((**inner).clone()));
    }
    if let ErrorInner::Relational(inner) = error.inner()
        && inner.is_fatal()
    {
        return Some((**inner).clone());
    }
    None
}
