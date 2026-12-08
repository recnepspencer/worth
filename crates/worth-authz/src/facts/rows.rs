//! The coordinates authorization reads rows and relations by.

use worth_id::{EntityId, ScopeKey};

/// A named relation between entities, such as an item's containing folder.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RelationKind(u32);

impl RelationKind {
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

/// A row as disclosure sees it: the entity it stores and the disclosure
/// partition it belongs to.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RowRef {
    scope: ScopeKey,
    entity: EntityId,
}

impl RowRef {
    pub const fn new(entity: EntityId, scope: ScopeKey) -> Self {
        Self { scope, entity }
    }

    pub const fn entity(self) -> EntityId {
        self.entity
    }

    pub const fn scope(self) -> ScopeKey {
        self.scope
    }
}
