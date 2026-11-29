//! World recovery and publication refusals retain their actual request disposition.
use super::super::protocol::{
    BankHttpDenial, BankHttpDenialKind as Kind, BankHttpNextAction as Next,
};
use worth_query_host::facade::primary_graph::{
    CompanionPreflightStop, CurrentProductReadDependencyDenial, NoEffectCause,
    RelationalPublicationDeferred, RelationalPublicationDenial,
    RelationalPublicationReadDependencyDenial, RuntimeWorldBranchAdmissionDenial,
    RuntimeWorldCorrespondenceAdmissionDenial, RuntimeWorldRecoveryDenial,
};

use super::operator_denial;

pub(super) fn recovery(cause: RuntimeWorldRecoveryDenial) -> BankHttpDenial {
    use RuntimeWorldRecoveryDenial as D;
    match cause {
        D::HomeProgramTransitionRequired => {
            BankHttpDenial::new(Kind::Unavailable, Next::ContactOperator)
        }
        D::TooYoung | D::OutputCapacityExhausted | D::CallerCapabilityLive => unavailable(),
        D::Busy | D::StaleIncarnation => operator_denial::denial(&cause),
        _ => operator(),
    }
}

pub(super) fn native_admission(cause: CompanionPreflightStop) -> BankHttpDenial {
    super::relational_execution_denial::companion(cause)
}

pub(super) fn publication(cause: NoEffectCause) -> BankHttpDenial {
    match cause {
        NoEffectCause::ExecutionRequest(cause) => super::advancement_denial::request(cause),
        NoEffectCause::CurrentReadDependency(cause) => current_read(cause),
        NoEffectCause::RelationalDenied(cause) => match cause.as_ref() {
            RelationalPublicationDenial::CurrentReadDependency(denial) => {
                current_read(CurrentProductReadDependencyDenial::Native(*denial))
            }
            RelationalPublicationDenial::CutoverDeadlineElapsed => {
                operator_denial::denial(&NoEffectCause::DeadlineBeforeEffect)
            }
            _ => operator(),
        },
        NoEffectCause::CorrespondenceAdmissionDenied(cause) => correspondence(cause),
        NoEffectCause::RelationalDeferred(RelationalPublicationDeferred::CompanionPreflight(
            cause,
        )) => native_admission(cause),
        NoEffectCause::RelationalDeferred(_) | NoEffectCause::CapacityExhausted => unavailable(),
        NoEffectCause::CancelledBeforeEffect
        | NoEffectCause::DeadlineBeforeEffect
        | NoEffectCause::StaleExpectedProductHead
        | NoEffectCause::StaleIncarnation => operator_denial::denial(&cause),
        _ => operator(),
    }
}

fn correspondence(cause: RuntimeWorldCorrespondenceAdmissionDenial) -> BankHttpDenial {
    use RuntimeWorldCorrespondenceAdmissionDenial as D;
    match cause {
        D::InstalledCorrespondenceNotCurrent | D::InstalledGenerationDrift { .. } => {
            BankHttpDenial::new(Kind::Stale, Next::ContactOperator)
        }
        D::AuthoredOwnerUnavailable | D::AuthoredBranchUnavailable { .. } => {
            BankHttpDenial::new(Kind::Unavailable, Next::ContactOperator)
        }
        D::ForeignBridgeRuntime { .. } | D::SignalBranchBasisRequired => operator(),
    }
}

pub(super) fn current_read(cause: CurrentProductReadDependencyDenial) -> BankHttpDenial {
    use CurrentProductReadDependencyDenial as D;
    use RelationalPublicationReadDependencyDenial as Read;
    match cause {
        D::Branch(cause) => branch(cause),
        D::WorldHeadUnavailable | D::Native(Read::CandidateUnavailable) => unavailable(),
        D::CutoverDeadlineElapsed | D::Native(Read::NotCurrent) => operator_denial::denial(&cause),
        _ => operator(),
    }
}

fn branch(cause: RuntimeWorldBranchAdmissionDenial) -> BankHttpDenial {
    use RuntimeWorldBranchAdmissionDenial as D;
    match cause {
        D::OwnerUnavailable | D::CapacityExhausted | D::CustodyCapacityExhausted => unavailable(),
        D::RetiredBranch | D::HistoryEntryUnavailable => {
            BankHttpDenial::new(Kind::Stale, Next::Refresh)
        }
        D::CancelledBeforeEffect
        | D::DeadlineBeforeEffect
        | D::StaleIncarnation
        | D::StaleSourceHead
        | D::ForkSourceChanged => operator_denial::denial(&cause),
        _ => operator(),
    }
}

fn unavailable() -> BankHttpDenial {
    BankHttpDenial::new(Kind::Unavailable, Next::Retry)
}

fn operator() -> BankHttpDenial {
    BankHttpDenial::new(Kind::InternalDenied, Next::ContactOperator)
}

#[cfg(test)]
mod incarnation_tests {
    use super::*;
    #[test]
    fn stale_world_capabilities_require_refresh_without_requesting_effect_replay() {
        let expected = BankHttpDenial::new(Kind::Stale, Next::Refresh);
        assert_eq!(
            recovery(RuntimeWorldRecoveryDenial::StaleIncarnation),
            expected
        );
        assert_eq!(publication(NoEffectCause::StaleIncarnation), expected);
        assert_eq!(
            branch(RuntimeWorldBranchAdmissionDenial::StaleIncarnation),
            expected
        );
    }
    #[test]
    fn pending_home_program_transition_requires_operator_action() {
        assert_eq!(
            recovery(RuntimeWorldRecoveryDenial::HomeProgramTransitionRequired),
            BankHttpDenial::new(Kind::Unavailable, Next::ContactOperator)
        );
    }
    #[test]
    fn correspondence_refusals_preserve_currentness_and_owner_availability_without_effect_replay() {
        use RuntimeWorldCorrespondenceAdmissionDenial as D;
        for (cause, kind) in [
            (D::InstalledCorrespondenceNotCurrent, Kind::Stale),
            (
                D::InstalledGenerationDrift {
                    expected_generation: 1,
                    actual_generation: 2,
                },
                Kind::Stale,
            ),
            (D::AuthoredOwnerUnavailable, Kind::Unavailable),
            (
                D::AuthoredBranchUnavailable {
                    signal_graph_instance_id: 1,
                },
                Kind::Unavailable,
            ),
            (
                D::ForeignBridgeRuntime {
                    expected_runtime_key: 1,
                    actual_runtime_key: 2,
                },
                Kind::InternalDenied,
            ),
            (D::SignalBranchBasisRequired, Kind::InternalDenied),
        ] {
            assert_eq!(
                publication(NoEffectCause::CorrespondenceAdmissionDenied(cause)),
                BankHttpDenial::new(kind, Next::ContactOperator),
            );
        }
    }
}
