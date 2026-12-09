//! Persistent naming: typed roles and discriminators that mint stable
//! [`PersistentNameId`]s.

use sha2::{Digest, Sha256};
use worth_id::usize_to_u64;
use worth_value::{encode_column, PersistentNameId, WorthBinaryValue};

use crate::Error;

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

/// A role and its discriminator in canonical form: the part of a name a
/// parent does not supply.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct NameKey {
    namespace: &'static str,
    role: u16,
    discriminator: Vec<u8>,
}

impl NameKey {
    /// The key of a sibling playing `role`, told apart by `discriminator`.
    pub fn new<D: WorthNameDiscriminator>(role: D::Role, discriminator: &D) -> Result<Self, Error> {
        Ok(Self {
            namespace: <D::Role as WorthNameRole>::NAMESPACE,
            role: role.tag(),
            discriminator: encode_column(discriminator)?.into_vec(),
        })
    }

    pub fn role_tag(&self) -> u16 {
        self.role
    }

    /// The name of this key under `parent` (a root name when `None`). The
    /// same inputs always mint the same name, on every machine.
    pub fn name_under(&self, parent: Option<PersistentNameId>) -> PersistentNameId {
        let mut hash = Sha256::new();
        hash.update(b"worth.persistent_name.v1");
        match parent {
            Some(parent) => {
                hash.update([1]);
                hash.update(parent.to_bytes());
            }
            None => hash.update([0]),
        }
        for part in [self.namespace.as_bytes(), &self.discriminator] {
            hash.update(usize_to_u64(part.len()).to_le_bytes());
            hash.update(part);
        }
        hash.update(self.role.to_le_bytes());
        PersistentNameId::from_bytes(hash.finalize().into())
    }
}
