use super::offline_store_inspection::{OfflineInspectionClock, SystemInspectionClock};

pub(crate) fn reject_inspection_interruption(
    budget: crate::OfflineInspectionBudget,
    cancellation: &crate::OfflineInspectionCancellation,
    started_at: std::time::Instant,
) -> Result<(), crate::OfflineInspectionDenial> {
    reject_inspection_interruption_at(budget, cancellation, started_at, &SystemInspectionClock)
}

pub(crate) fn reject_inspection_interruption_at(
    budget: crate::OfflineInspectionBudget,
    cancellation: &crate::OfflineInspectionCancellation,
    started_at: std::time::Instant,
    clock: &dyn OfflineInspectionClock,
) -> Result<(), crate::OfflineInspectionDenial> {
    reject_inspection_cancellation_or_deadline(budget, cancellation, clock)?;
    if let Some(limit) = budget.max_elapsed() {
        let elapsed = worth_execution::MonotonicClock::system()
            .now()
            .duration_since(started_at);
        if elapsed >= limit {
            return Err(crate::OfflineInspectionDenial::DeadlineExceeded { elapsed, limit });
        }
    }
    Ok(())
}

pub(super) fn reject_inspection_cancellation_or_deadline(
    budget: crate::OfflineInspectionBudget,
    cancellation: &crate::OfflineInspectionCancellation,
    clock: &dyn OfflineInspectionClock,
) -> Result<(), crate::OfflineInspectionDenial> {
    if cancellation.is_cancelled() {
        return Err(crate::OfflineInspectionDenial::Cancelled);
    }
    if let Some(deadline) = budget.deadline() {
        let now = clock
            .now()
            .map_err(crate::OfflineInspectionDenial::TimeUnavailable)?;
        if now >= deadline {
            return Err(crate::OfflineInspectionDenial::AbsoluteDeadlineReached { deadline });
        }
    }
    Ok(())
}
