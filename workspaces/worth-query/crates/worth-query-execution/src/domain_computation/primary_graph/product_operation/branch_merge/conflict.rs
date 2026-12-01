//! What a merge cannot decide, by subject and by kind.
use worth_foundational::facade::{AspectFieldLocator, AspectValue};
use worth_relational::facade::identity::{EntityId, RelationId};
use worth_relational::facade::transactions::CustomInvariantSemanticIdentity;

/// One record of the product, named by its kind and its unique key, if it has
/// one. Every branch that holds the record names it alike.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryMergedEntity {
    pub(super) kind: String,
    pub(super) key: Option<AspectValue>,
    pub(super) identity: Option<EntityId>,
}

impl WorthQueryMergedEntity {
    pub fn kind(&self) -> &str {
        &self.kind
    }

    pub const fn key(&self) -> Option<&AspectValue> {
        self.key.as_ref()
    }

    /// Absent where only part of the product is shown: identities are issued in
    /// the order of births, which is of the whole product.
    pub const fn identity(&self) -> Option<EntityId> {
        self.identity
    }
}

/// One column, as its record declares it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryMergedColumn {
    pub(super) locator: AspectFieldLocator,
    pub(super) aspect: String,
    pub(super) field: String,
}

impl WorthQueryMergedColumn {
    pub const fn locator(&self) -> &AspectFieldLocator {
        &self.locator
    }

    pub fn aspect(&self) -> &str {
        &self.aspect
    }

    pub fn field(&self) -> &str {
        &self.field
    }
}

/// What a conflict is about.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryConflictSubject {
    Field {
        entity: WorthQueryMergedEntity,
        column: WorthQueryMergedColumn,
    },
    Relation {
        /// Absent where a record's identity is.
        relation: Option<RelationId>,
        kind: String,
        from: WorthQueryMergedEntity,
        to: WorthQueryMergedEntity,
    },
    EntityLifecycle {
        entity: WorthQueryMergedEntity,
    },
    Invariant {
        rule: WorthQueryViolatedRule,
    },
    /// Persistent names merge in a later phase. A schema that declares them is
    /// refused until then, so no merge reports this subject.
    Naming {
        name: String,
    },
    /// A merge is of the whole product, and needs its ability up front. A scope
    /// narrower than the product shows no other ability's conflict.
    Capability {
        ability: String,
    },
}

/// The rule the merged records violate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryViolatedRule {
    /// A rule the program declares.
    Declared(CustomInvariantSemanticIdentity),
    /// A law of the installed schema: uniqueness, cardinality, acyclicity.
    Schema,
}

/// How both sides disagree. A refusal is never one of these.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryConflictKind {
    BothModified,
    ConcurrentAddRemove,
    /// The target changed what the source removed.
    ModifyDelete,
    /// The target removed what the source changed.
    DeleteModify,
    /// Each side created a record under one unique key, with different content.
    CreateCreateIdentity,
    EndpointRetired,
    PostMergeInvariant,
    NamingConflict,
    CapabilityRequired,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryMergeConflict {
    pub(super) subject: WorthQueryConflictSubject,
    pub(super) kind: WorthQueryConflictKind,
    pub(super) bases_disagree: bool,
}

impl WorthQueryMergeConflict {
    pub(super) const fn new(
        subject: WorthQueryConflictSubject,
        kind: WorthQueryConflictKind,
    ) -> Self {
        Self {
            subject,
            kind,
            bases_disagree: false,
        }
    }

    pub const fn subject(&self) -> &WorthQueryConflictSubject {
        &self.subject
    }

    pub const fn kind(&self) -> WorthQueryConflictKind {
        self.kind
    }

    /// Each merge base of a criss-cross gave its own answer, so none is taken.
    pub const fn bases_disagree(&self) -> bool {
        self.bases_disagree
    }
}
