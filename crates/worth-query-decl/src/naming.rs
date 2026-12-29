//! Persistent naming: the typed roles and discriminators a naming scheme
//! declares. The spine alone mints the names they key.

use worth_value::{TypeFingerprint, WorthBinaryValue};

/// The roles a persistent name can play, each with an explicit, stable tag.
// v2-guard: law-trait
pub trait WorthNameRole: Copy + Eq + 'static {
    /// The persisted namespace of the role set.
    const NAMESPACE: &'static str;
    /// Every `(tag, name)` pair, in declaration order.
    const ROLES: &'static [(u16, &'static str)];

    fn tag(self) -> u16;

    fn from_tag(tag: u16) -> Option<Self>;
}

/// The value that tells apart siblings playing the same role under one
/// parent. Its canonical bytes enter the name, so it is a
/// [`WorthBinaryValue`] and ordered.
// v2-guard: law-trait
pub trait WorthNameDiscriminator: WorthBinaryValue + Ord {
    type Role: WorthNameRole;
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
    entity: &'static str,
    roles: &'static str,
    role_tags: &'static [(u16, &'static str)],
    splits: &'static [SplitRule],
}

impl NamingSchemeDecl {
    /// A scheme naming an entity with the roles of `R`.
    pub const fn new<R: WorthNameRole>(
        name: &'static str,
        version: u16,
        entity: &'static str,
    ) -> Self {
        Self {
            name,
            version,
            entity,
            roles: R::NAMESPACE,
            role_tags: R::ROLES,
            splits: &[],
        }
    }

    pub const fn splits(self, splits: &'static [SplitRule]) -> Self {
        Self { splits, ..self }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn version(&self) -> u16 {
        self.version
    }

    pub const fn entity(&self) -> &'static str {
        self.entity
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
}
