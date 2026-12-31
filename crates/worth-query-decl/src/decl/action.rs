//! Actions: the named, typed writes a program accepts.

use crate::{ApprovalRule, ApprovalTrigger};
use worth_authz::{Ability, AbilityId, AuthChallengePolicy, QuorumExpr};
use worth_value::SchemaDescriptor;

use crate::row::{lower, FieldDecl, FieldId};
use crate::Error;

/// Whether an action reaches outside the home. The posture decides where it
/// may run: an external effect cannot be taken back, so it is refused on a
/// speculative ref (a memory-only branch, a workspace gesture or a preview
/// before `.adopt()`) at admission.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum EffectPosture {
    /// Only writes rows; undo, discard and fork take it back completely.
    #[default]
    Pure,
    /// Sends something outside the home (a webhook, an email, a payment)
    /// through the effect ledger.
    ExternalEffect,
}

/// One entry in an action's write set. Only a whole row grants structural
/// operations such as insertion, replacement and deletion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActionWrite {
    Row(&'static str),
    Field(FieldId),
}

impl ActionWrite {
    pub const fn row(self) -> &'static str {
        match self {
            Self::Row(row) => row,
            Self::Field(field) => field.row(),
        }
    }
}

/// The declaration of one action: its typed input, the rows or fields it may write,
/// its effect posture and any step-up authentication it demands. Writes are
/// authorized per row by the program's `BranchAuthorization`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActionDecl {
    name: &'static str,
    version: u16,
    fields: &'static [FieldDecl],
    writes: &'static [ActionWrite],
    effect: EffectPosture,
    fresh_auth: Option<AuthChallengePolicy>,
    required_ability: Option<Ability>,
    approval: Option<ApprovalRule>,
    case: Option<CaseDecl>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct CaseDecl {
    producer: std::any::TypeId,
    name: &'static str,
    version: u16,
    reads: &'static [crate::Read],
}

impl ActionDecl {
    pub const fn new(name: &'static str, version: u16) -> Self {
        Self {
            name,
            version,
            fields: &[],
            writes: &[],
            effect: EffectPosture::Pure,
            fresh_auth: None,
            required_ability: None,
            approval: None,
            case: None,
        }
    }

    pub const fn fields(self, fields: &'static [FieldDecl]) -> Self {
        Self { fields, ..self }
    }

    /// Whole entities, records, relations or individual fields the action writes.
    pub const fn writes(self, writes: &'static [ActionWrite]) -> Self {
        Self { writes, ..self }
    }

    /// The action sends an external effect, so it is refused on
    /// speculative refs.
    pub const fn external_effect(mut self) -> Self {
        self.effect = EffectPosture::ExternalEffect;
        self
    }

    /// Every run needs a fresh-authentication proof satisfying `policy`,
    /// bound to the actor, the action's intent and its subject.
    pub const fn fresh_auth(mut self, policy: AuthChallengePolicy) -> Self {
        self.fresh_auth = Some(policy);
        self
    }

    /// Every run needs `ability` on its subject row, which the actor must
    /// see: decided when the action is admitted, before a keyed run replays
    /// its receipt, and again inside the run's commit, so a revocation
    /// landing meanwhile refuses it.
    pub const fn requires(mut self, ability: Ability) -> Self {
        self.required_ability = Some(ability);
        self
    }

    /// A branch contribution, reviewed through the publication gates.
    pub const fn branch_quorum(self, quorum: QuorumExpr) -> Self {
        assert!(
            self.approval.is_none(),
            "an action has one approval subject"
        );
        Self {
            approval: Some(ApprovalRule::new(
                self.name,
                ApprovalTrigger::Always,
                quorum,
            )),
            ..self
        }
    }

    /// Require a fresh evaluation of this case for each attempt.
    pub const fn quorum<C: WorthApprovalCase>(self, quorum: QuorumExpr) -> Self {
        assert!(!C::READS.is_empty(), "an approval case declares its reads");
        Self {
            case: Some(CaseDecl {
                producer: std::any::TypeId::of::<C>(),
                name: C::NAME,
                version: C::VERSION,
                reads: C::READS,
            }),
            ..self.branch_quorum(quorum)
        }
    }

    pub fn approval_case(&self) -> Option<(std::any::TypeId, crate::decl::ProducerDecl)> {
        let case = self.case?;
        let producer = crate::decl::ProducerDecl::new::<Vec<Option<worth_value::Value>>>(
            case.name,
            case.version,
        )
        .reads(case.reads)
        .require_fresh_occurrence();
        Some((case.producer, producer))
    }

    /// Allow an audited bypass of the declared quorum.
    pub const fn bypassable_by(mut self, ability: AbilityId) -> Self {
        if let Some(rule) = self.approval {
            self.approval = Some(rule.bypassable_by(ability));
        }
        self
    }

    pub const fn approval_rule(&self) -> Option<ApprovalRule> {
        self.approval
    }

    pub const fn version(&self) -> u16 {
        self.version
    }

    /// The ability every run needs on its subject, if any.
    pub const fn required_ability(&self) -> Option<Ability> {
        self.required_ability
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn field_decls(&self) -> &'static [FieldDecl] {
        self.fields
    }

    pub const fn written(&self) -> &'static [ActionWrite] {
        self.writes
    }

    pub const fn effect(&self) -> EffectPosture {
        self.effect
    }

    /// The step-up policy every run must satisfy, if any.
    pub const fn fresh_auth_policy(&self) -> Option<AuthChallengePolicy> {
        self.fresh_auth
    }

    /// The schema of the action's input, which its idempotency receipt
    /// records.
    pub fn input_schema(&self) -> Result<SchemaDescriptor, Error> {
        lower(self.name, self.version, self.fields)
    }
}

/// The default action basis. Publication can retry on a newer head.
pub enum Latest {}

/// Publication needs the exact revision shown to the actor.
pub enum Reviewed {}

mod sealed {
    // v2-guard: law-trait
    pub trait Basis {}
    impl Basis for super::Latest {}
    impl Basis for super::Reviewed {}
}

/// An action type; its fields are the action's input.
// v2-guard: law-trait
pub trait WorthAction: 'static {
    type Basis: sealed::Basis;
    const ACTION: ActionDecl;
}

/// Sealed marker emitted solely by `#[derive(WorthAction)]` on zero-field
/// action structs so external code cannot hand-implement [`WorthEmptyAction`]
/// on a field-bearing action.
#[doc(hidden)]
// v2-guard: law-trait
pub trait __EmptyAction {}

/// Marker implemented automatically by `#[derive(WorthAction)]` for
/// zero-field actions. Media, secret, and fieldless job routes bind on this
/// trait so mounting a field-bearing action fails at compile time.
#[diagnostic::on_unimplemented(
    message = "action `{Self}` declares input fields and cannot be mounted on a fieldless route",
    label = "this route only accepts a zero-field `WorthAction`",
    note = "use a zero-field `#[derive(WorthAction)]` struct, or mount on a typed JSON action route"
)]
// v2-guard: law-trait
pub trait WorthEmptyAction: WorthAction + crate::WorthRow + __EmptyAction {
    /// Construct the zero-field action value without fallible slot decoding.
    fn empty() -> Self;
}

/// A required, read-bound producer of a case row. Its canonical slots
/// and issued answer references travel together through the host.
// v2-guard: law-trait
pub trait WorthApprovalCase: 'static {
    type Subject: crate::WorthEntity;
    type Output: crate::WorthEntity;
    const NAME: &'static str;
    const VERSION: u16;
    const READS: &'static [crate::Read];
}

/// The producer selected by an entity action's `approves` declaration.
// v2-guard: law-trait
pub trait Approves: WorthAction<Basis = Latest> + crate::WorthRow {
    type Case: WorthApprovalCase;
}

/// This action includes the entire declared write set of A.
// v2-guard: law-trait
pub trait Composes<A: WorthAction>: WorthAction {}

/// The action may read the rows of `T`: every type its
/// `writes(..)` or `reads(..)` names. A draft reads an
/// [owned](crate::decl::RecordAccess::Owned) record only as such an action.
#[diagnostic::on_unimplemented(
    message = "action `{Self}` does not declare that it reads `{T}`, an owned record",
    label = "only an action declaring this record reads it",
    note = "add `{T}` to the action's `#[worth(reads(..))]` or `#[worth(writes(..))]`"
)]
// v2-guard: law-trait
pub trait Reads<T: ?Sized>: 'static {}

/// The action may write rows of `T` (an entity, an aspect or keyed record,
/// or a relation): `#[derive(WorthAction)]` implements it for every type
/// its `writes(..)` names, so a draft of the action writing anything else
/// does not compile.
#[diagnostic::on_unimplemented(
    message = "action `{Self}` does not declare that it writes `{T}`",
    label = "this write is outside the action's declaration",
    note = "add `{T}` to the action's `#[worth(writes(..))]`, or run the write as an action that declares it"
)]
// v2-guard: law-trait
pub trait Writes<T: ?Sized>: Reads<T> {}

/// The action may write field `F` (its declared position) of entity `E`:
/// `#[worth(writes(Account::LABEL))]` implements it for that field alone,
/// and `writes(Account)` for every field, so a field-scoped action writing
/// another field does not compile.
#[diagnostic::on_unimplemented(
    message = "action `{Self}` does not declare that it writes field {F} of `{E}`",
    label = "this field write is outside the action's declaration",
    note = "add the field (`Entity::FIELD`) or the whole entity to the action's `#[worth(writes(..))]`"
)]
// v2-guard: law-trait
pub trait WritesField<E: ?Sized, const F: u16>: 'static {}

/// Field `F` of a row is written by writes: every declared field but a
/// derived one (`#[worth(derived = "...")]`), which the commit computes.
/// `#[derive(WorthEntity)]` implements it per writable field, so a
/// `Draft::set` of a derived field does not compile.
#[diagnostic::on_unimplemented(
    message = "field {F} of `{Self}` is derived: the commit computes it, and no write sets it",
    label = "this field is derived",
    note = "write the fields its `#[worth(derived = \"...\")]` expression reads instead"
)]
// v2-guard: law-trait
pub trait WritableField<const F: u16> {}
