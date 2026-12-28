//! Who reads a view: a principal, and the purpose it reads for. A purpose
//! only selects which purpose-bound grants and path rules apply; it opens
//! nothing a grant does not, and switching it moves the reader's posture.

use worth_authz::{Audience, PurposeId};
use worth_id::{BranchId, EntityId};
use worth_value::Timestamp;

/// A principal reading for a purpose, or for none.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Reader {
    principal: EntityId,
    purpose: Option<PurposeId>,
}

impl Reader {
    /// `principal` reading for no declared purpose.
    pub const fn new(principal: EntityId) -> Self {
        Self {
            principal,
            purpose: None,
        }
    }

    /// The same principal reading for `purpose`.
    #[must_use]
    pub const fn for_purpose(self, purpose: Option<PurposeId>) -> Self {
        Self { purpose, ..self }
    }

    pub const fn principal(self) -> EntityId {
        self.principal
    }

    pub const fn purpose(self) -> Option<PurposeId> {
        self.purpose
    }

    /// The audience this reader forms on `branch` at `at`.
    pub const fn on(self, branch: BranchId, at: Timestamp) -> Audience {
        Audience::new(self.principal, branch, at).with_purpose(self.purpose)
    }
}

impl From<Audience> for Reader {
    fn from(audience: Audience) -> Self {
        Self::new(audience.principal()).for_purpose(audience.purpose())
    }
}

impl From<EntityId> for Reader {
    fn from(principal: EntityId) -> Self {
        Self::new(principal)
    }
}
