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
        /// The closed table of derivation domains. Each label is distinct,
        /// and is part of every identity derived in its domain: changing
        /// one moves them all, so a label is never respelled.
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
    /// The record digest a relational commit id binds: its branch clock
    /// and its record bytes.
    CommitRecord => "worth.relational.commit",
    /// A table id from its declared name ([`crate::TableId::derive`]).
    Table => "worth.table.v1",
    /// A 32-bit id for a declared name within a name space ([`name_id`]).
    Name => "worth.name.v1",
    /// A row aspect id from its row name, role and position.
    Aspect => "worth.aspect.v1",
    /// A fresh entity slot from a private, Home-keyed run seed and
    /// local row or writer coordinates.
    Slot => "worth.relational.slot",
    /// A declared unique key's value digest over its parent and key fields.
    Unique => "worth.unique.v1",
    /// A unique-constraint claim row's bucket over its scope and value.
    UniqueClaim => "worth.relational.unique",
    /// The name a merge gives one member of an additive set.
    SetMember => "worth.set-member.v1",
    /// A naming occurrence key.
    Occurrence => "worth.occurrence.v1",
    /// A persistent name from its birth grammar.
    PersistentName => "worth.persistent-name.v1",
    /// A principal's authority posture on one branch.
    Posture => "worth.relational.posture",
    /// The disclosure basis of a principal's view, alike on every branch.
    Disclosure => "worth.relational.disclosure_basis",
    /// The rank the writer fence orders a read key by.
    FenceRank => "worth.relational.fence_rank",
    /// The cluster an owner row of a co-disclosure class is created in.
    OwnerCluster => "worth.relational.owner-cluster",
    /// The digest of a commit's read expectations.
    Expectation => "worth.relational.expectations",
    /// A keyed run's row key.
    KeyedRun => "worth.relational.keyed_run",
    /// A content review's reader-scoped key before branch addressing.
    QueryReviewKey => "worth.query.review-key.v1",
    /// What a keyed run's receipt binds.
    KeyedReceipt => "worth.relational.keyed_receipt",
    /// A memoised computation's input binding.
    Memo => "worth.memo.v1",
    /// An effect intent's payload digest, within its idempotency key.
    Effect => "worth.relational.effect_payload",
    /// A merge plan's identity.
    MergePlan => "worth.merge.plan.v1",
    /// A checkpoint page's content name.
    Page => "worth.relational.page",
    /// An admitted expression program's canonical identity.
    ExprProgram => "worth.expr.program.v1",
    /// A principal's entity slot from its registration key.
    Principal => "worth.principal.v1",
    /// A grant's entity slot from its label, or an elevation's request.
    Grant => "worth.grant.v1",
    /// A home record's slot and generation from its space and key.
    Record => "worth.record.v1",
    /// A program's spend-once digest's row from its space and digest.
    ProgramNonce => "worth.nonce.v1",
    /// A freshly inserted home entity's slot.
    HomeEntity => "worth.home-entity.v1",
    /// A freshly observed volatile entity's slot.
    VolatileEntity => "worth.volatile-entity.v1",
    /// An action's identity.
    Action => "worth.action.v1",
    /// A compute job's identity.
    /// A query cursor's binding.
    Cursor => "worth.cursor.v1",
    /// A secret reveal's audit binding.
    Reveal => "worth.reveal.v1",
    /// A salted commitment to a secret's plaintext.
    SecretDigest => "worth.secret.digest.v1",
    /// A key-encryption key derived from a key-encapsulation shared secret.
    SecretKeyWrap => "worth.secret.key-wrap.v1",
    /// Ordered index slots and derived target ordinals of one installation.
    Declarations => "worth.relational.declarations.v1",
    /// The canonical digest of a program's declared row rules.
    InvariantSet => "worth.invariant-set.v1",
    /// A typed action on one stored subject.
    ActionPlan => "worth.action-plan.v1",
    /// A transport's opaque client key, request binding and disclosed representation.
    HttpKey => "worth.http.key.v1",
    HttpRequest => "worth.http.request.v1",
    HttpRepresentation => "worth.http.representation.v1",
    RecoveryPage => "worth.recovery.page.v1",
    RecoveryPart => "worth.recovery.part.v1",
    RecoveryInventory => "worth.recovery.inventory.v1",
    RecoveryBase => "worth.recovery.base.v1",
    RecoveryLineage => "worth.recovery.lineage.v1",
    RecoveryRange => "worth.recovery.range.v1",
    AuditStart => "worth.audit.start.v1",
    AuditRecord => "worth.audit.record.v1",
    AuditLink => "worth.audit.link.v1",
    AuditAnchor => "worth.audit.anchor.v1",
    ClusterGenesis => "worth.cluster.genesis.v1",
    /// A branch row's slot from its table, scope and caller key
    /// ([`crate::EntityId::keyed`]).
    KeyedEntity => "worth.keyed-entity.v1",
    KeyedClassChild => "worth.keyed-class-child.v1",
    /// A hybrid signing key's id from both of its public keys.
    SsoSigningKey => "worth.sso.signing-key.v1",
    /// A downstream application's domain-separated content digest,
    /// sub-scoped by its non-empty application label via [`Derivation::application`].
    Application => "worth.application.v1",
    /// A lineage gate's row from its disclosure scope and name.
    NameScope => "worth.relational.name_scope",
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

    /// Starts a domain-separated SHA-256 derivation for a downstream
    /// application under [`Domain::Application`], length-framing `label`
    /// (for example `"worth.build.analysis.receipt.v1"`). Distinct labels
    /// never collide with one another or with any kernel [`Domain`].
    pub fn application(label: &str) -> Self {
        Self::new(Domain::Application).framed(label.as_bytes())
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

    /// The digest's first eight bytes, little-endian.
    pub fn word(self) -> u64 {
        let [b0, b1, b2, b3, b4, b5, b6, b7, ..] = self.finish();
        u64::from_le_bytes([b0, b1, b2, b3, b4, b5, b6, b7])
    }

    /// The 63-bit slot the digest names: its [`Self::word`] with the top
    /// bit cleared, as every derived slot keeps it.
    pub fn slot(self) -> u64 {
        self.word() >> 1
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

/// A 32-bit identity for the declared `name` in name `space`: the first
/// four bytes, little-endian, of its [`Domain::Name`] digest, never zero.
pub fn name_id(space: &str, name: &str) -> u32 {
    let [b0, b1, b2, b3, ..] = derive(Domain::Name, &[space.as_bytes(), name.as_bytes()]);
    u32::from_le_bytes([b0, b1, b2, b3]).max(1)
}

impl Domain {
    /// The 63-bit slot `key`, length-framed, derives in this domain.
    pub fn slot(self, key: &[u8]) -> u64 {
        Derivation::new(self).framed(key).slot()
    }
}

/// Whether `name` obeys the persisted-name law `worth_query_decl` enforces
/// at assembly: lowercase dotted identifiers such as `acme.account`.
pub fn is_persisted_name(name: &str) -> bool {
    !name.is_empty()
        && name.split('.').all(|part| {
            part.starts_with(|c: char| c.is_ascii_lowercase())
                && part
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        })
}
