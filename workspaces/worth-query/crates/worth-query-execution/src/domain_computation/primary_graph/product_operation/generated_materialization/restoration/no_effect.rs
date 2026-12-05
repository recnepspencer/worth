/// Why a generated output publication had no effect. In every case no owner and
/// no product reference moved.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryGeneratedOutputPublicationNoEffectCause {
    StaleIncarnation,
    DurableOpenRequired,
    /// The caller request refused admission before owner contact.
    ExecutionRequest(worth_execution::WorkCeilingDenial),
    /// The product head moved from the expected head.
    StaleExpectedProductHead,
    /// The publication was cancelled before the first owner effect.
    CancelledBeforeEffect,
    /// The deadline passed before the first owner effect.
    DeadlineBeforeEffect,
    /// An owner refused the publication before any effect.
    OwnerDeniedBeforeEffect,
    RelationalDenied(std::sync::Arc<worth_relational::facade::mvcc::RelationalPublicationDenial>),
    /// The separately admitted current control input no longer permits the
    /// original publication. This is distinct from a stale write target.
    CurrentReadDependency(worth_runtime_world::facade::CurrentProductReadDependencyDenial),
    /// The bridge correspondence moved from the prepared basis; prepare again.
    CorrespondenceRebindRequired,
    /// Bridge's exact pre-effect admission refusal, including transient postures.
    CorrespondenceAdmissionDenied(
        worth_runtime_bridge::facade::RuntimeWorldCorrespondenceAdmissionDenial,
    ),
    /// The product reference has no generation left to advance to.
    ReferenceGenerationExhausted,
    /// A publication capacity limit was reached.
    CapacityExhausted,
    /// An owner could not be reached.
    OwnerUnavailable,
    /// Relational's exact pre-effect stop, including its recovery/budget reason.
    RelationalDeferred(worth_relational::facade::mvcc::RelationalPublicationDeferred),
    /// The branch's protection refused the publication.
    BranchProtection(worth_runtime_world::facade::BranchProtectionDenial),
    /// The commit to merge was refused.
    MergeParents(worth_runtime_world_history_dag::facade::MergeParentsDenial),
    /// The publication plan failed a check before any effect.
    PreEffectFailure,
}

/// A generated output publication that had no effect: nothing was published.
/// Read the reason with [`cause`](Self::cause).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryGeneratedOutputPublicationNoEffect {
    cause: WorthQueryGeneratedOutputPublicationNoEffectCause,
}

impl WorthQueryGeneratedOutputPublicationNoEffect {
    pub(super) fn from_world(
        no_effect: worth_runtime_world::facade::NoEffectCompositePublication,
    ) -> Self {
        Self {
            cause: map_cause(no_effect.cause()),
        }
    }

    pub(super) const fn from_cause(
        cause: WorthQueryGeneratedOutputPublicationNoEffectCause,
    ) -> Self {
        Self { cause }
    }

    pub fn cause(&self) -> WorthQueryGeneratedOutputPublicationNoEffectCause {
        self.cause.clone()
    }
}

pub(in super::super) fn map_world_cause(
    cause: worth_runtime_world::facade::NoEffectCause,
) -> WorthQueryGeneratedOutputPublicationNoEffectCause {
    map_cause(cause)
}

fn map_cause(
    cause: worth_runtime_world::facade::NoEffectCause,
) -> WorthQueryGeneratedOutputPublicationNoEffectCause {
    use worth_runtime_world::facade::NoEffectCause as WorldCause;
    match cause {
        WorldCause::StaleIncarnation => {
            WorthQueryGeneratedOutputPublicationNoEffectCause::StaleIncarnation
        }
        WorldCause::DurableOpenRequired => {
            WorthQueryGeneratedOutputPublicationNoEffectCause::DurableOpenRequired
        }
        WorldCause::ExecutionRequest(cause) => {
            WorthQueryGeneratedOutputPublicationNoEffectCause::ExecutionRequest(cause)
        }
        WorldCause::StaleExpectedProductHead => {
            WorthQueryGeneratedOutputPublicationNoEffectCause::StaleExpectedProductHead
        }
        WorldCause::CancelledBeforeEffect => {
            WorthQueryGeneratedOutputPublicationNoEffectCause::CancelledBeforeEffect
        }
        WorldCause::DeadlineBeforeEffect => {
            WorthQueryGeneratedOutputPublicationNoEffectCause::DeadlineBeforeEffect
        }
        WorldCause::OwnerDeniedBeforeEffect => {
            WorthQueryGeneratedOutputPublicationNoEffectCause::OwnerDeniedBeforeEffect
        }
        WorldCause::RelationalDenied(cause) => {
            WorthQueryGeneratedOutputPublicationNoEffectCause::RelationalDenied(cause)
        }
        WorldCause::CurrentReadDependency(cause) => {
            WorthQueryGeneratedOutputPublicationNoEffectCause::CurrentReadDependency(cause)
        }
        WorldCause::CorrespondenceRebindRequired => {
            WorthQueryGeneratedOutputPublicationNoEffectCause::CorrespondenceRebindRequired
        }
        WorldCause::CorrespondenceAdmissionDenied(cause) => {
            WorthQueryGeneratedOutputPublicationNoEffectCause::CorrespondenceAdmissionDenied(cause)
        }
        WorldCause::ReferenceGenerationExhausted => {
            WorthQueryGeneratedOutputPublicationNoEffectCause::ReferenceGenerationExhausted
        }
        WorldCause::CapacityExhausted => {
            WorthQueryGeneratedOutputPublicationNoEffectCause::CapacityExhausted
        }
        WorldCause::OwnerUnavailable => {
            WorthQueryGeneratedOutputPublicationNoEffectCause::OwnerUnavailable
        }
        WorldCause::RelationalDeferred(reason) => {
            WorthQueryGeneratedOutputPublicationNoEffectCause::RelationalDeferred(reason)
        }
        WorldCause::BranchProtection(cause) => {
            WorthQueryGeneratedOutputPublicationNoEffectCause::BranchProtection(cause)
        }
        WorldCause::MergeParents(cause) => {
            WorthQueryGeneratedOutputPublicationNoEffectCause::MergeParents(cause)
        }
        WorldCause::PreEffectFailure => {
            WorthQueryGeneratedOutputPublicationNoEffectCause::PreEffectFailure
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_no_effect_causes_are_expressed_in_query_vocabulary() {
        assert_eq!(
            map_cause(worth_runtime_world::facade::NoEffectCause::CapacityExhausted),
            WorthQueryGeneratedOutputPublicationNoEffectCause::CapacityExhausted
        );
        let dependency =
            worth_runtime_world::facade::CurrentProductReadDependencyDenial::WorldHeadUnavailable;
        assert_eq!(
            map_cause(
                worth_runtime_world::facade::NoEffectCause::CurrentReadDependency(dependency)
            ),
            WorthQueryGeneratedOutputPublicationNoEffectCause::CurrentReadDependency(dependency)
        );
    }

    #[test]
    fn correspondence_admission_preserves_its_exact_bridge_cause() {
        use worth_runtime_bridge::facade::RuntimeWorldCorrespondenceAdmissionDenial as Bridge;
        for cause in [
            Bridge::AuthoredOwnerUnavailable,
            Bridge::AuthoredBranchUnavailable {
                signal_graph_instance_id: 17,
            },
            Bridge::InstalledGenerationDrift {
                expected_generation: 2,
                actual_generation: 3,
            },
        ] {
            assert_eq!(
                map_cause(
                    worth_runtime_world::facade::NoEffectCause::CorrespondenceAdmissionDenied(
                        cause
                    )
                ),
                WorthQueryGeneratedOutputPublicationNoEffectCause::CorrespondenceAdmissionDenied(
                    cause
                )
            );
        }
    }
}
