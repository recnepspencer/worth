//! A branch's protection settings, as its branch ref records them.

/// What a branch demands beyond ordinary rights.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct BranchProtection {
    forbid_direct_writes: bool,
    require_distinct_approver: bool,
}

impl BranchProtection {
    /// No protection: rights alone decide.
    pub const fn open() -> Self {
        Self {
            forbid_direct_writes: false,
            require_distinct_approver: false,
        }
    }

    /// Changes land only by merge; direct writes are refused.
    #[must_use]
    pub const fn forbid_direct_writes(mut self) -> Self {
        self.forbid_direct_writes = true;
        self
    }

    /// Every merge needs an approver other than the merging principal.
    #[must_use]
    pub const fn require_distinct_approver(mut self) -> Self {
        self.require_distinct_approver = true;
        self
    }

    pub const fn forbids_direct_writes(self) -> bool {
        self.forbid_direct_writes
    }

    pub const fn requires_distinct_approver(self) -> bool {
        self.require_distinct_approver
    }
}
