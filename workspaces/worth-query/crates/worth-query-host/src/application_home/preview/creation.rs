//! Exact-source creation and continuation under the Home's completion policy.
use super::*;
use crate::session::lease::{default_session_policy, open_policy_lease};
use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Wake, Waker};
use std::time::Duration;
use worth_execution::{ExecutionAllocationPolicy, ExecutionResourceLease};
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestTimeRemaining;
use worth_query_execution::facade::application_contribution::{
    WorthQueryAdvancementDenial, WorthQueryAdvancementPhase,
    WorthQueryManagedComputationResourceDenial,
};
use worth_query_execution::facade::product::{
    WorthQueryExpectedProductBranchCreationContinuation, WorthQueryProductBranchCreateError,
    WorthQueryProductBranchRecoveryDenial,
};
use worth_query_execution::facade::product::{
    WorthQueryProductBranch, WorthQueryWorkspaceGestureFork,
};

const FORK_CONTINUATION_RETRY_DELAY: Duration = Duration::from_millis(10);

pub(super) fn continue_expected_recovery<'home, Schema: ApplicationSchema, Program>(
    home: &'home WorthQueryApplicationHome<Schema, Program>,
    recovery: WorthQueryProductBranchCreationRecovery,
    scope: &WorthQueryRequestScope,
) -> Result<WorthQueryExpectedProductBranch<'home, Schema>, WorthQueryPreviewForkDenial> {
    let graph = home.graph_runtime();
    let lease = match preview_lease(graph, scope) {
        Ok(lease) => lease,
        Err(denial) => {
            return Err(WorthQueryPreviewForkDenial::ContinuationAdvancement { denial, recovery })
        }
    };
    continue_under_lease(home, recovery, scope, &lease)
}

fn continue_under_lease<'home, Schema: ApplicationSchema, Program>(
    home: &'home WorthQueryApplicationHome<Schema, Program>,
    mut recovery: WorthQueryProductBranchCreationRecovery,
    scope: &WorthQueryRequestScope,
    lease: &ExecutionResourceLease<'_>,
) -> Result<WorthQueryExpectedProductBranch<'home, Schema>, WorthQueryPreviewForkDenial> {
    use WorthQueryExpectedProductBranchCreationContinuation as Continued;
    let graph = home.graph_runtime();
    loop {
        let mut slot = Some(recovery);
        let step = match graph.with_funded_application_completion(
            scope,
            ExecutionAllocationPolicy::Execution(lease),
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
                if !wait_for_retry(scope) {
                    return Err(WorthQueryPreviewForkDenial::Recovery {
                        denial: WorthQueryProductBranchRecoveryDenial::Busy,
                        recovery,
                    });
                }
            }
            Err(failure) => {
                return Err(WorthQueryPreviewForkDenial::Recovery {
                    denial: failure.denial(),
                    recovery: failure.into_recovery(),
                });
            }
        }
    }
}

struct WakePreviewRetry(std::thread::Thread);

impl Wake for WakePreviewRetry {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// A timed caller can wait between attempts. An untimed caller keeps the
/// recovery handle as soon as it encounters contention.
fn wait_for_retry(scope: &WorthQueryRequestScope) -> bool {
    let delay = match scope.remaining() {
        WorthQueryRequestTimeRemaining::Remaining(remaining) => {
            remaining.min(FORK_CONTINUATION_RETRY_DELAY)
        }
        WorthQueryRequestTimeRemaining::Elapsed => return true,
        WorthQueryRequestTimeRemaining::Unbounded => return scope.cancellation().is_cancelled(),
    };
    let waker = Waker::from(Arc::new(WakePreviewRetry(std::thread::current())));
    let mut cancellation = std::pin::pin!(scope.cancellation().cancelled());
    if cancellation
        .as_mut()
        .poll(&mut Context::from_waker(&waker))
        .is_pending()
    {
        std::thread::park_timeout(delay);
    }
    true
}

fn preview_lease<'home, Schema: ApplicationSchema>(
    graph: &'home worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    scope: &WorthQueryRequestScope,
) -> Result<ExecutionResourceLease<'home>, WorthQueryAdvancementDenial> {
    if !graph
        .runtime_clock()
        .admission_clock()
        .same_clock(scope.clock())
    {
        return Err(WorthQueryAdvancementDenial::Resource(
            WorthQueryManagedComputationResourceDenial::ForeignAdmissionClock,
        ));
    }
    open_policy_lease(
        graph,
        default_session_policy(graph.installed_execution_policy()),
        scope,
    )
}

pub(super) fn fork_expected_from_active_with_scope<'home, Schema: ApplicationSchema, Program>(
    home: &'home WorthQueryApplicationHome<Schema, Program>,
    scope: &WorthQueryRequestScope,
    reserved_ordinal: Option<u64>,
    mode: PreviewMode,
) -> Result<WorthQueryExpectedProductBranch<'home, Schema>, WorthQueryPreviewForkDenial> {
    let graph = home.graph_runtime();
    let lease = preview_lease(graph, scope).map_err(WorthQueryPreviewForkDenial::Advancement)?;
    fork_expected_from_branch(
        home,
        home.active_branch(),
        scope,
        &lease,
        reserved_ordinal,
        mode,
        None,
        |_| Ok(()),
    )
    .map(|(branch, _)| branch)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fork_expected_from_branch<'home, Schema, Program, Denial>(
    home: &'home WorthQueryApplicationHome<Schema, Program>,
    source: WorthQueryProductBranch,
    scope: &WorthQueryRequestScope,
    lease: &worth_execution::ExecutionResourceLease,
    reserved_ordinal: Option<u64>,
    mode: PreviewMode,
    gesture: Option<WorthQueryWorkspaceGestureFork>,
    admit: impl FnOnce(&WorthQueryAdvancementPhase<'_>) -> Result<(), Denial>,
) -> Result<(WorthQueryExpectedProductBranch<'home, Schema>, bool), Denial>
where
    Schema: ApplicationSchema,
    Denial: From<WorthQueryPreviewForkDenial>,
{
    let graph = home.graph_runtime();
    let (initial, named_gesture) = graph
        .with_funded_application_completion(
            scope,
            ExecutionAllocationPolicy::Execution(lease),
            |phase| {
                let _lifecycle = gesture.map(|_| home.environments.lifecycle());
                let _root_change = gesture.map(|_| home.lock_root_change());
                let named_gesture = gesture.is_some() && source != home.active_branch();
                let selected = graph
                    .on_branch(source)
                    .select(&phase)
                    .map_err(WorthQueryPreviewForkDenial::Selection)?;
                admit(&phase)?;
                let mut fork = graph
                    .branches()
                    .fork_expected(selected)
                    .map_err(WorthQueryPreviewForkDenial::Selection)?;
                if let Some(ordinal) = reserved_ordinal {
                    fork = fork.with_reserved_ordinal(ordinal);
                }
                if let Some(gesture) = gesture {
                    fork = fork.as_workspace_gesture(gesture);
                }
                let created = fork.components(|_| mode.components()).create(&phase);
                Ok::<_, Denial>((created, named_gesture))
            },
        )
        .map_err(WorthQueryPreviewForkDenial::Advancement)??;
    match initial {
        Ok(candidate) => Ok((candidate, named_gesture)),
        Err(WorthQueryProductBranchCreateError::ProductUnpublished(recovery)) => {
            continue_under_lease(home, recovery, scope, lease)
                .map(|candidate| (candidate, named_gesture))
                .map_err(Denial::from)
        }
        Err(cause) => Err(Denial::from(WorthQueryPreviewForkDenial::Create(cause))),
    }
}
