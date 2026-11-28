//! Exact-source creation and continuation under the Home's completion policy.
use super::*;
use std::time::Duration;
use worth_query_execution::facade::product::{
    WorthQueryExpectedProductBranchCreationContinuation, WorthQueryProductBranchCreateError,
    WorthQueryProductBranchRecoveryDenial,
};

const FORK_CONTINUATION_TIMEOUT: Duration = Duration::from_secs(15);
const FORK_CONTINUATION_RETRY_DELAY: Duration = Duration::from_millis(10);

pub(super) fn continue_expected_recovery<'home, Schema: ApplicationSchema, Program>(
    home: &'home WorthQueryApplicationHome<Schema, Program>,
    mut recovery: WorthQueryProductBranchCreationRecovery,
    scope: &WorthQueryRequestScope,
) -> Result<WorthQueryExpectedProductBranch<'home, Schema>, WorthQueryPreviewForkDenial> {
    use WorthQueryExpectedProductBranchCreationContinuation as Continued;
    let graph = home.primary_graph();
    let deadline = worth_execution::MonotonicClock::system().now() + FORK_CONTINUATION_TIMEOUT;
    while worth_execution::MonotonicClock::system().now() < deadline {
        let mut slot = Some(recovery);
        let step = match graph.with_funded_application_completion(
            scope,
            ExecutionAllocationPolicy::SystemAllocation,
            |phase| {
                let current = slot.take().expect("advancement runs once");
                graph.branches().continue_expected(current, &phase)
            },
        ) {
            Ok(step) => step,
            Err(denial) => match slot.take() {
                Some(recovery) => {
                    return Err(WorthQueryPreviewForkDenial::ContinuationAdvancement {
                        denial,
                        recovery,
                    });
                }
                None => return Err(WorthQueryPreviewForkDenial::Advancement(denial)),
            },
        };
        match step {
            Ok(Continued::Performed(candidate)) => return Ok(candidate),
            Ok(Continued::NoEffect(receipt)) => {
                return Err(WorthQueryPreviewForkDenial::NoEffect(receipt));
            }
            Ok(Continued::ReleasedOriginal(receipt)) => {
                return Err(WorthQueryPreviewForkDenial::ReleasedOriginal(receipt));
            }
            Err(failure) if failure.denial() == WorthQueryProductBranchRecoveryDenial::Busy => {
                recovery = failure.into_recovery();
                std::thread::sleep(FORK_CONTINUATION_RETRY_DELAY);
            }
            Err(failure) => {
                return Err(WorthQueryPreviewForkDenial::Recovery {
                    denial: failure.denial(),
                    recovery: failure.into_recovery(),
                });
            }
        }
    }
    Err(WorthQueryPreviewForkDenial::Recovery {
        denial: WorthQueryProductBranchRecoveryDenial::Busy,
        recovery,
    })
}

pub(super) fn fork_expected_from_active_with_scope<'home, Schema: ApplicationSchema, Program>(
    home: &'home WorthQueryApplicationHome<Schema, Program>,
    scope: &WorthQueryRequestScope,
    reserved_ordinal: Option<u64>,
    mode: PreviewMode,
) -> Result<WorthQueryExpectedProductBranch<'home, Schema>, WorthQueryPreviewForkDenial> {
    let active = home.active_branch();
    let graph = home.primary_graph();
    let initial = graph
        .with_funded_application_completion(
            scope,
            ExecutionAllocationPolicy::SystemAllocation,
            |phase| {
                let selected = graph
                    .on_branch(active)
                    .select(&phase)
                    .map_err(WorthQueryPreviewForkDenial::Selection)?;
                let mut fork = graph
                    .branches()
                    .fork_expected(selected)
                    .map_err(WorthQueryPreviewForkDenial::Selection)?;
                if let Some(ordinal) = reserved_ordinal {
                    fork = fork.with_reserved_ordinal(ordinal);
                }
                fork.components(|_| mode.components())
                    .create(&phase)
                    .map_err(WorthQueryPreviewForkDenial::Create)
            },
        )
        .map_err(WorthQueryPreviewForkDenial::Advancement)?;
    let recovery = match initial {
        Ok(candidate) => return Ok(candidate),
        Err(WorthQueryPreviewForkDenial::Create(
            WorthQueryProductBranchCreateError::ProductUnpublished(original),
        )) => original,
        Err(other) => return Err(other),
    };
    continue_expected_recovery(home, recovery, scope)
}
