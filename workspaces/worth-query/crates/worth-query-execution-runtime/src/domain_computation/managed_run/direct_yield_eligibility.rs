use super::yield_eligibility::{preflight_yield, yield_preflight_kind, YieldPreflightDenial};
use super::{WorthQueryDirectYieldDenialKind, WorthQueryPausedDirectGraphExecution};

pub(super) fn classify_direct_yield_denial(
    paused: &WorthQueryPausedDirectGraphExecution,
) -> Option<(WorthQueryDirectYieldDenialKind, &'static str)> {
    let running = &paused.active.running;
    let denial = preflight_yield(
        running.installation_is_current(),
        || running.yield_is_installed(),
        &paused.safe_point,
    )
    .err()?;
    let detail =
        denial.detail("the installed operation generation changed after the run was admitted");
    Some((
        yield_preflight_kind!(WorthQueryDirectYieldDenialKind, denial),
        detail,
    ))
}
