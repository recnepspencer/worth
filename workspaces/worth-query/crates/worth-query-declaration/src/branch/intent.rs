use super::WorthQueryProductBranchOwners;

/// Pure authored meaning for creating one product branch from an explicitly
/// selected source occurrence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorthQueryProductBranchForkIntent {
    components: WorthQueryProductBranchOwners,
}

impl WorthQueryProductBranchForkIntent {
    pub const fn new(components: WorthQueryProductBranchOwners) -> Self {
        Self { components }
    }

    pub const fn components(self) -> WorthQueryProductBranchOwners {
        self.components
    }
}
