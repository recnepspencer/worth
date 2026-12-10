//! Domain-separated SHA-256 derivation: the one way a WORTH package turns
//! named inputs into a stable digest, table id or slot.
//!
//! Every derivation starts from a [`Domain`]: its label and a zero byte are
//! hashed first, so two domains never share a digest whatever their inputs.
//! Inside one domain the caller's grammar must be unambiguous: fixed-width
//! fields go through [`Derivation::fixed`] or [`Derivation::u64`], and
//! variable-length fields through [`Derivation::framed`], which prefixes
//! their length.

use sha2::{Digest, Sha256};

macro_rules! domains {
    ($($(#[$meta:meta])* $name:ident => $label:literal,)+) => {
        /// The closed table of derivation domains. Each label is distinct
        /// and versioned; changing one moves every identity derived in it.
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub enum Domain {
            $($(#[$meta])* $name,)+
        }

        impl Domain {
            /// Every domain, in declaration order.
            pub const ALL: &'static [Domain] = &[$(Domain::$name,)+];

            /// The label hashed, with a terminating zero byte, before any input.
            pub const fn label(self) -> &'static str {
                match self {
                    $(Domain::$name => $label,)+
                }
            }
        }
    };
}

domains! {
    /// A commit over its parents and delta digest ([`crate::CommitId`]).
    Commit => "worth.commit.v1",
    /// The record digest a relational commit id binds.
    CommitRecord => "worth.commit-record.v1",
    /// A table id from its declared name ([`crate::TableId::derive`]).
    Table => "worth.table.v1",
    /// A 32-bit id for a declared name within a name space.
    Name => "worth.name.v1",
    /// A row aspect id from its row name, role and position.
    Aspect => "worth.aspect.v1",
    /// A fresh entity slot from a branch, clock and allocation counter.
    Slot => "worth.slot.v1",
    /// A unique-constraint claim over its scope and key values.
    Unique => "worth.unique.v1",
    /// A naming occurrence key.
    Occurrence => "worth.occurrence.v1",
    /// A persistent name from its birth grammar.
    PersistentName => "worth.persistent-name.v1",
    /// A naming scheme's identity.
    NamingScheme => "worth.naming-scheme.v1",
    /// The disclosure fingerprint of a principal's view.
    Disclosure => "worth.disclosure.v1",
    /// The digest of a commit's read expectations.
    Expectation => "worth.expectation.v1",
    /// A keyed run's row key and receipt binding.
    KeyedRun => "worth.keyed-run.v1",
    /// A memoised computation's input binding.
    Memo => "worth.memo.v1",
    /// An effect intent's idempotency key.
    Effect => "worth.effect.v1",
    /// A content-addressed tree page.
    Page => "worth.page.v1",
    /// A merge plan's identity.
    MergePlan => "worth.merge-plan.v1",
    /// A principal's entity slot from its registration key.
    Principal => "worth.principal.v1",
    /// A grant's entity slot from its label.
    Grant => "worth.grant.v1",
    /// A home record's slot and generation from its space and key.
    Record => "worth.record.v1",
    /// A freshly inserted home entity's slot.
    HomeEntity => "worth.home-entity.v1",
    /// A freshly observed volatile entity's slot.
    VolatileEntity => "worth.volatile-entity.v1",
    /// An action's identity.
    Action => "worth.action.v1",
    /// A producer recipe's identity.
    Producer => "worth.producer.v1",
    /// A compute job's identity.
    ComputeJob => "worth.compute-job.v1",
    /// A query cursor's binding.
    Cursor => "worth.cursor.v1",
    /// A secret reveal's audit binding.
    Reveal => "worth.reveal.v1",
    /// A salted commitment to a secret's plaintext.
    SecretDigest => "worth.secret.digest.v1",
    /// A key-encryption key derived from a key-encapsulation shared secret.
    SecretKeyWrap => "worth.secret.key-wrap.v1",
    /// The canonical digest of a program's declared row rules.
    InvariantSet => "worth.invariant-set.v1",
}

/// A running domain-separated SHA-256 over one domain's input grammar.
#[derive(Clone, Debug)]
pub struct Derivation(Sha256);

impl Derivation {
    pub fn new(domain: Domain) -> Self {
        let mut hash = Sha256::new();
        hash.update(domain.label().as_bytes());
        hash.update([0]);
        Self(hash)
    }

    /// Appends a field whose width the domain's grammar fixes.
    #[must_use]
    pub fn fixed(mut self, field: &[u8]) -> Self {
        self.0.update(field);
        self
    }

    /// Appends `value` as eight little-endian bytes.
    #[must_use]
    pub fn u64(self, value: u64) -> Self {
        self.fixed(&value.to_le_bytes())
    }

    /// Appends a variable-length field after its 64-bit little-endian length.
    #[must_use]
    pub fn framed(self, field: &[u8]) -> Self {
        // Lossless on every supported target (see `crate::usize_to_u64`);
        // spelled out so this leaf module depends on no sibling.
        let length = u64::try_from(field.len()).unwrap_or(u64::MAX);
        self.u64(length).fixed(field)
    }

    pub fn finish(self) -> [u8; 32] {
        self.0.finalize().into()
    }
}

/// The digest of `fields`, each length-framed, in `domain`.
pub fn derive(domain: Domain, fields: &[&[u8]]) -> [u8; 32] {
    fields
        .iter()
        .fold(Derivation::new(domain), |derivation, field| {
            derivation.framed(field)
        })
        .finish()
}

impl Domain {
    /// The 63-bit slot `key` derives in this domain: the first eight digest
    /// bytes, little-endian, with the top bit cleared, as every derived slot
    /// keeps it.
    pub fn slot(self, key: &[u8]) -> u64 {
        let [b0, b1, b2, b3, b4, b5, b6, b7, ..] = derive(self, &[key]);
        u64::from_le_bytes([b0, b1, b2, b3, b4, b5, b6, b7]) >> 1
    }
}
