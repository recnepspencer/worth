//! The coordinates authorization reads rows and relations by.

use worth_id::{EntityId, SchemaAspectId, ScopeKey};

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
/// partition it belongs to. Its order groups rows by partition, so it keys
/// authorization's own maps and never the order an audience is shown.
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

/// One declared field of an entity, as a path-rule predicate reads it: the
/// aspect row holding it and its position in that row.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FieldRef {
    aspect: SchemaAspectId,
    index: u32,
}

impl FieldRef {
    pub const fn new(aspect: SchemaAspectId, index: u32) -> Self {
        Self { aspect, index }
    }

    pub const fn aspect(self) -> SchemaAspectId {
        self.aspect
    }

    pub const fn index(self) -> u32 {
        self.index
    }
}
