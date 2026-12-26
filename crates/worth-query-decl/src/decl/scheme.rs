//! Entity names, roles and split discriminators.
use crate::naming::WorthNameRole;
use crate::row::WorthRow;
use worth_value::TypeFingerprint;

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

/// A naming scheme over rows of [`WorthNamingScheme::Target`]; derive it
/// with `#[derive(WorthNamingScheme)]`. The host checks its target and split roles.
// v2-guard: law-trait
pub trait WorthNamingScheme: 'static {
    /// The entity whose rows are named.
    type Target: WorthRow;
    type Role: WorthNameRole;
    const SCHEME: NamingSchemeDecl;
}

/// Scheme `Self` declares discriminator type `D` for at least one role.
/// The role value selects the exact rule at the call site.
// v2-guard: law-trait
pub trait SplitsWith<D>: WorthNamingScheme {}
