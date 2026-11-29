use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientKeySymbolPolicy {
    Disabled,
    PreferInterned,
    RequireInterned,
}

impl ClientKeySymbolPolicy {
    pub const fn allows_raw_strings(self) -> bool {
        matches!(self, Self::Disabled)
    }

    pub const fn interns_requested_strings(self) -> bool {
        matches!(self, Self::PreferInterned | Self::RequireInterned)
    }

    pub const fn requires_interned_strings(self) -> bool {
        matches!(self, Self::RequireInterned)
    }
}
