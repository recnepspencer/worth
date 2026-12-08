use worth_store_physical_backend::OwnershipReleaseOutcome;

/// Inert terminal result preserving OS-lease release certainty separately
/// from runtime close/abort classification.
#[derive(Clone)]
pub enum MediaShutdownOutcome<Terminal> {
    Released(Terminal),
    ReleaseUnconfirmed {
        terminal: Terminal,
        release: OwnershipReleaseOutcome,
    },
}

impl<Terminal> MediaShutdownOutcome<Terminal> {
    pub(in crate::physical_runtime) fn new(
        terminal: Terminal,
        release: OwnershipReleaseOutcome,
    ) -> Self {
        match release {
            OwnershipReleaseOutcome::Released => Self::Released(terminal),
            release @ OwnershipReleaseOutcome::ReleaseUnconfirmed { .. } => {
                Self::ReleaseUnconfirmed { terminal, release }
            }
        }
    }

    pub(in crate::physical_runtime) fn map_terminal<Next>(
        self,
        map: impl FnOnce(Terminal) -> Next,
    ) -> MediaShutdownOutcome<Next> {
        match self {
            Self::Released(terminal) => MediaShutdownOutcome::Released(map(terminal)),
            Self::ReleaseUnconfirmed { terminal, release } => {
                MediaShutdownOutcome::ReleaseUnconfirmed {
                    terminal: map(terminal),
                    release,
                }
            }
        }
    }

    pub const fn terminal(&self) -> &Terminal {
        match self {
            Self::Released(terminal) | Self::ReleaseUnconfirmed { terminal, .. } => terminal,
        }
    }

    pub const fn release(&self) -> OwnershipReleaseOutcome {
        match self {
            Self::Released(_) => OwnershipReleaseOutcome::Released,
            Self::ReleaseUnconfirmed { release, .. } => *release,
        }
    }
}
