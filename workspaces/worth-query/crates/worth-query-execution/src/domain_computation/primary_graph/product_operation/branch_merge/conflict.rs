//! What a merge cannot decide, by subject and by kind.
use worth_foundational::facade::{AspectFieldLocator, AspectValue};
use worth_relational::facade::identity::{EntityId, RelationId};
use worth_relational::facade::lineage::PersistentNameKey;
use worth_relational::facade::transactions::CustomInvariantSemanticIdentity;

use super::explained::WorthQueryConflictValues;

/// One record of the product, named by its kind and its unique key, if it has
/// one. Every branch that holds the record names it alike.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct WorthQueryMergedEntity {
    pub(super) kind: Option<String>,
    pub(super) key: Option<AspectValue>,
    pub(super) identity: Option<EntityId>,
}

impl WorthQueryMergedEntity {
    /// Absent where no side holds the record any more.
    pub fn kind(&self) -> Option<&str> {
        self.kind.as_deref()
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
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct WorthQueryMergedColumn {
    /// The aspect and field names below already name it for display.
    #[serde(skip)]
    pub(super) locator: AspectFieldLocator,
    pub(super) aspect: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) aspect_path: Option<String>,
    pub(super) field: String,
}

impl WorthQueryMergedColumn {
    pub const fn locator(&self) -> &AspectFieldLocator {
        &self.locator
    }

    /// The installed aspect key used in the locator.
    pub fn aspect(&self) -> &str {
        &self.aspect
    }

    /// The declared fragment path, when this aspect came from a fragment.
    pub fn aspect_path(&self) -> Option<&str> {
        self.aspect_path.as_deref()
    }

    pub fn field(&self) -> &str {
        &self.field
    }
}

/// What a conflict is about.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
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
    RelationField {
        relation: Option<RelationId>,
        kind: String,
        from: WorthQueryMergedEntity,
        to: WorthQueryMergedEntity,
        column: WorthQueryMergedColumn,
    },
    EntityLifecycle {
        entity: WorthQueryMergedEntity,
    },
    Invariant {
        rule: WorthQueryViolatedRule,
    },
    /// A workflow instance, or a workflow's definitions.
    Workflow {
        /// What the workflow's definitions are published under.
        workflow: String,
        /// What the instance is about. Absent where the conflict is of definitions.
        subject: Option<WorthQueryMergedEntity>,
    },
    /// What a workflow's evidence read.
    WorkflowEvidence {
        workflow: String,
        subject: Option<WorthQueryMergedEntity>,
        read: WorthQueryMergedEntity,
        /// Absent where the evidence rests on the record or its relations.
        column: Option<WorthQueryMergedColumn>,
    },
    /// A persistent occurrence whose two lineages disagree.
    Naming {
        name: PersistentNameKey,
    },
    /// A merge is of the whole product, and needs its ability up front. A scope
    /// narrower than the product shows no other ability's conflict.
    Capability {
        ability: String,
    },
}

/// The rule the merged records violate.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub enum WorthQueryViolatedRule {
    /// A rule the program declares.
    Declared(CustomInvariantSemanticIdentity),
    /// A law of the installed schema: uniqueness, cardinality, acyclicity.
    Schema,
    AcyclicityViolation,
}

/// How both sides disagree. A refusal is never one of these.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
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
    /// An approval, or evidence one rests on, would not stand on the target: the
    /// other side changed what it read, or it had already fallen where it was made.
    WorkflowEvidenceStale,
    /// One side revoked or changed the grant an approval on the other side was
    /// authorized by: the decision would land under authority that no longer
    /// stands there.
    RebacGrantStale,
    /// Each side has a history of its own of one instance, or the merged records
    /// could not hold it: its subject is gone, or another live instance of the
    /// workflow is about the same subject.
    WorkflowDiverged,
    ValueConflict,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct WorthQueryMergeConflict {
    pub(super) subject: WorthQueryConflictSubject,
    pub(super) kind: WorthQueryConflictKind,
    pub(super) bases_disagree: bool,
    pub(super) values: Option<Box<WorthQueryConflictValues>>,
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
            values: None,
        }
    }

    pub(super) fn between(mut self, values: WorthQueryConflictValues) -> Self {
        self.values = Some(Box::new(values));
        self
    }

    pub(super) const fn parting_bases(mut self, bases_disagree: bool) -> Self {
        self.bases_disagree = bases_disagree;
        self
    }

    pub const fn subject(&self) -> &WorthQueryConflictSubject {
        &self.subject
    }

    pub const fn kind(&self) -> WorthQueryConflictKind {
        self.kind
    }

    /// What the conflict is between, and of a workflow's why.
    pub fn values(&self) -> Option<&WorthQueryConflictValues> {
        self.values.as_deref()
    }

    /// Each merge base of a criss-cross gave its own answer, so none is taken.
    pub const fn bases_disagree(&self) -> bool {
        self.bases_disagree
    }
}
