//! Managed graph and run progression outcomes shared by the execution lanes.

pub enum WorthQueryGraphStepOutcome<Active, Paused, Chunk, Completion, Terminal> {
    ForeignAdvancementPhase(Active),
    Continue(Paused),
    ChunkReady(Chunk),
    Completed(Completion),
    Cancelled(Terminal),
    TimedOut(Terminal),
    Exhausted(Terminal),
    Degraded(Terminal),
    Failed(Terminal),
}

#[must_use]
pub enum WorthQueryYieldOutcome<Yielded, Denial, Recovery> {
    Yielded(Yielded),
    Denied(Denial),
    RecoveryRequired(Recovery),
}

#[must_use]
pub enum WorthQueryCleanupOutcome<Receipt, Pending> {
    Complete(Receipt),
    Pending(Pending),
    RecoveryRequired(Receipt),
}

#[must_use]
pub enum WorthQueryReadmissionOutcome<Readmitted, Denial, Recovery> {
    Readmitted(Readmitted),
    Denied(Denial),
    RecoveryRequired(Recovery),
}

#[must_use]
pub enum WorthQueryReadmissionRecoveryRequired<Reassembly, Cleanup> {
    YieldReassembly(Reassembly),
    TerminalCleanup(Cleanup),
}

#[must_use]
pub enum WorthQueryReadmissionYieldReassemblyOutcome<Yielded, Recovery> {
    Yielded(Yielded),
    RecoveryRequired(Recovery),
}

impl<Active, Paused, Chunk, Completion, Terminal>
    WorthQueryGraphStepOutcome<Active, Paused, Chunk, Completion, Terminal>
{
    pub(super) fn terminal(
        terminal: Terminal,
        kind: super::WorthQueryManagedRunTerminalKind,
    ) -> Self {
        use super::WorthQueryManagedRunTerminalKind as Kind;
        match kind {
            Kind::Cancelled => Self::Cancelled(terminal),
            Kind::TimedOut => Self::TimedOut(terminal),
            Kind::Exhausted => Self::Exhausted(terminal),
            Kind::Degraded => Self::Degraded(terminal),
            Kind::Failed => Self::Failed(terminal),
            Kind::Completed => unreachable!("provider completion returns a completion authority"),
        }
    }
}
