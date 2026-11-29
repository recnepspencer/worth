//! Commit disposition carried through provider preparation and completion.

#[derive(Clone, Copy)]
pub(crate) enum ApplicationCommitMode {
    Publish,
    DryRun,
}

impl ApplicationCommitMode {
    pub(super) const fn is_dry_run(self) -> bool {
        match self {
            Self::Publish => false,
            Self::DryRun => true,
        }
    }
}
