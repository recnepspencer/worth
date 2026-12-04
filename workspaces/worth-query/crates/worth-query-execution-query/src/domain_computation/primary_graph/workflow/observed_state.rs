/// Recorded instance state, independent of whether a command is currently legal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryWorkflowObservedState {
    Ready,
    Completed,
    Cancelled,
    Migrated,
    Terminated,
    DeadlineElapsed,
}
