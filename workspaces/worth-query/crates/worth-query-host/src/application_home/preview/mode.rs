use worth_query_declaration::facade::branch::WorthQueryProductBranchComponents;

/// Component isolation for an application preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewMode {
    /// Fork Relational and reuse the exact Signal basis.
    RelationalOnly,
    /// Fork Signal against a committed Relational basis.
    SignalOnly,
    /// Fork both components in one product occurrence.
    Both,
    /// Read the exact committed component pair without forking either.
    ReadOverlay,
}

impl PreviewMode {
    pub(super) fn forks_relational(self) -> bool {
        matches!(self, Self::RelationalOnly | Self::Both)
    }

    pub(super) fn forks_signal(self) -> bool {
        matches!(self, Self::SignalOnly | Self::Both)
    }

    pub(super) fn components(self) -> WorthQueryProductBranchComponents {
        let parts = WorthQueryProductBranchComponents::new();
        match self {
            Self::RelationalOnly => parts.fork_relational().reuse_exact_signal_basis(),
            Self::SignalOnly => parts.reuse_exact_relational_basis().fork_signal(),
            Self::Both => parts.fork_relational().fork_signal(),
            Self::ReadOverlay => parts
                .reuse_exact_relational_basis()
                .reuse_exact_signal_basis(),
        }
    }
}
