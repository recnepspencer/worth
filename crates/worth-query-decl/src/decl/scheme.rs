//! Persistent naming schemes: what a scheme names (entities, relation edges
//! or groups of related entities), the roles its names play, how siblings
//! of a role are told apart when a name splits, and how lineage continues
//! across splits and merges.

use sha2::{Digest, Sha256};
use worth_id::usize_to_u64;
use worth_value::TypeFingerprint;

use crate::naming::WorthNameRole;
use crate::row::WorthRow;

/// What a naming scheme names.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum NamedKind {
    /// Rows of the entity.
    Entity(&'static str),
    /// Edges of the relation; parallel edges of one role are told apart by
    /// their discriminator.
    Relation(&'static str),
    /// Groups of entities the relation connects (orbits, components); a
    /// group has no row of its own, so its continuity rules decide which
    /// successor keeps its name.
    Group { relation: &'static str },
}

/// How a group's name continues when its members change: the first rule, in
/// declared order, that identifies a unique successor decides.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ContinuityRule {
    /// The successor holding the group's anchor member keeps the name.
    Anchor,
    /// The successor sharing the most boundary edges with the group keeps
    /// the name.
    Boundary,
    /// The successor the producer marks with the group's role keeps the
    /// name.
    ProducerRole,
}

/// What a split or merge does to the name it consumes.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum LineagePosture {
    /// One result keeps the consumed name; the others are minted beside it.
    KeepParent,
    /// Every result is minted new, with the consumed names as parents.
    #[default]
    MintNew,
}

/// The discriminator that tells apart siblings of one role when a name
/// splits.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SplitRule {
    role: u16,
    discriminator: TypeFingerprint,
}

impl SplitRule {
    pub const fn new(role: u16, discriminator: TypeFingerprint) -> Self {
        Self {
            role,
            discriminator,
        }
    }

    /// The role tag the rule splits.
    pub const fn role(&self) -> u16 {
        self.role
    }

    pub const fn discriminator(&self) -> TypeFingerprint {
        self.discriminator
    }
}

/// The declaration of one naming scheme.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NamingSchemeDecl {
    name: &'static str,
    version: u16,
    kind: NamedKind,
    roles: &'static str,
    role_tags: &'static [(u16, &'static str)],
    splits: &'static [SplitRule],
    continuity: &'static [ContinuityRule],
    on_split: LineagePosture,
    on_merge: LineagePosture,
}

impl NamingSchemeDecl {
    /// A scheme naming `kind` with the roles of `R`.
    pub const fn new<R: WorthNameRole>(name: &'static str, version: u16, kind: NamedKind) -> Self {
        Self {
            name,
            version,
            kind,
            roles: R::NAMESPACE,
            role_tags: R::ROLES,
            splits: &[],
            continuity: &[],
            on_split: LineagePosture::MintNew,
            on_merge: LineagePosture::MintNew,
        }
    }

    pub const fn splits(self, splits: &'static [SplitRule]) -> Self {
        Self { splits, ..self }
    }

    pub const fn continuity(self, continuity: &'static [ContinuityRule]) -> Self {
        Self { continuity, ..self }
    }

    pub const fn on_split(self, on_split: LineagePosture) -> Self {
        Self { on_split, ..self }
    }

    pub const fn on_merge(self, on_merge: LineagePosture) -> Self {
        Self { on_merge, ..self }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn version(&self) -> u16 {
        self.version
    }

    pub const fn kind(&self) -> NamedKind {
        self.kind
    }

    /// The namespace of the scheme's role set.
    pub const fn role_namespace(&self) -> &'static str {
        self.roles
    }

    pub const fn role_tags(&self) -> &'static [(u16, &'static str)] {
        self.role_tags
    }

    pub const fn split_rules(&self) -> &'static [SplitRule] {
        self.splits
    }

    /// The discriminator that splits `role`; `None` when names of that role
    /// never split.
    pub fn split_rule(&self, role: u16) -> Option<SplitRule> {
        self.splits.iter().copied().find(|rule| rule.role == role)
    }

    pub const fn continuity_rules(&self) -> &'static [ContinuityRule] {
        self.continuity
    }

    pub const fn split_posture(&self) -> LineagePosture {
        self.on_split
    }

    pub const fn merge_posture(&self) -> LineagePosture {
        self.on_merge
    }

    /// The scheme's 32-byte identity, from its persisted name and version:
    /// the first part of every name it mints.
    pub fn scheme_id(&self) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(b"worth.naming_scheme.v1");
        hash.update(usize_to_u64(self.name.len()).to_le_bytes());
        hash.update(self.name.as_bytes());
        hash.update(self.version.to_le_bytes());
        hash.finalize().into()
    }
}

/// A naming scheme over rows of [`WorthNamingScheme::Target`]; derive it
/// with `#[derive(WorthNamingScheme)]`. The host mints its typed
/// `PersistentName<Self>` values.
// v2-guard: law-trait
pub trait WorthNamingScheme: 'static {
    /// The entity, or the relation whose edges or groups are named.
    type Target: WorthRow;
    type Role: WorthNameRole;
    const SCHEME: NamingSchemeDecl;
}
