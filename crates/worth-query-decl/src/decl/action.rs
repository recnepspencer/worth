//! Actions: the named, typed writes a program accepts.

use crate::decl::ApprovalRule;
use crate::decl::ApprovalTrigger;
use worth_authz::{Ability, AbilityId, AuthChallengePolicy, QuorumExpr};
use worth_value::SchemaDescriptor;

use crate::row::{lower, FieldDecl, FieldId};
use crate::Error;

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

/// Exact operation authorized by an opt-in edit. Other writes are never
/// emitted by generated handlers, even when they target the same row.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum EditVerb {
    Insert,
    Set,
    Delete,
    Link,
    Unlink,
    Other,
}
impl EditVerb {
    pub const fn code(self) -> u8 {
        match self {
            Self::Insert => 1,
            Self::Set => 2,
            Self::Delete => 3,
            Self::Link => 4,
            Self::Unlink => 5,
            Self::Other => 0,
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
    edit: Option<EditVerb>,
    reads: &'static [&'static str],
    composed: &'static [ActionDecl],
    external: bool,
    reviewed: bool,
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
    reads: &'static [crate::decl::Read],
    subject_name: &'static str,
    subject_table: worth_id::TableId,
}

impl ActionDecl {
    pub const fn new(name: &'static str, version: u16) -> Self {
        Self {
            name,
            version,
            fields: &[],
            writes: &[],
            edit: None,
            reads: &[],
            composed: &[],
            external: false,
            reviewed: false,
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

    pub const fn edit(mut self, verb: EditVerb) -> Self {
        self.edit = Some(verb);
        self
    }
    pub const fn edit_verb(&self) -> Option<EditVerb> {
        self.edit
    }

    /// Rows the action declares it reads.
    pub const fn reads(self, reads: &'static [&'static str]) -> Self {
        Self { reads, ..self }
    }

    /// Subactions this action composes via `writes_from(..)`.
    pub const fn composed(self, composed: &'static [ActionDecl]) -> Self {
        Self { composed, ..self }
    }

    /// The action sends an external effect, so it is refused on
    /// speculative refs.
    pub const fn external_effect(mut self) -> Self {
        self.external = true;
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
                subject_name: <C::Subject as crate::decl::WorthEntity>::ENTITY.name(),
                subject_table: <C::Subject as crate::decl::WorthEntity>::ENTITY.table(),
            }),
            ..self.branch_quorum(quorum)
        }
    }

    pub const fn approval_subject(&self) -> Option<(&'static str, worth_id::TableId)> {
        match self.case {
            Some(case) => Some((case.subject_name, case.subject_table)),
            None => None,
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

    pub const fn read_rows(&self) -> &'static [&'static str] {
        self.reads
    }

    pub const fn composed_actions(&self) -> &'static [ActionDecl] {
        self.composed
    }

    pub const fn is_external(&self) -> bool {
        self.external
    }

    /// Marks the action as requiring a reviewed-head basis.
    pub const fn reviewed(mut self) -> Self {
        self.reviewed = true;
        self
    }

    pub const fn is_reviewed(&self) -> bool {
        self.reviewed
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
    type Subject: Copy + Into<worth_id::EntityId>;
    const ACTION: ActionDecl;

    /// The action's subject row, derived from its declared `subject = field`
    /// or defaulting to the acting principal `actor`.
    fn subject(&self, actor: worth_id::EntityId) -> Self::Subject;
}

/// The writer of a program transition: it may read, write, and probe every
/// row and field of the program, and only a principal holding the home's
/// transition ability on the branch ever runs it through an installed
/// `#[worth_query_host::transition]`.
pub enum Transition {}

/// Only unreviewed actions without step-up or approval may share an attempt.
#[diagnostic::on_unimplemented(
    message = "cannot batch `{Self}`: run quorum, fresh_auth and reviewed actions individually"
)]
// v2-guard: law-trait
pub trait Batchable: WorthAction<Basis = Latest> {}

impl<T: ?Sized> Reads<T> for Transition {}
impl<T: ?Sized> Writes<T> for Transition {}
impl<E: ?Sized, F> WritesField<E, F> for Transition {}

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
pub trait WorthEmptyAction: WorthAction + crate::row::WorthRow + __EmptyAction {
    /// Construct the zero-field action value without fallible slot decoding.
    fn empty() -> Self;
}

/// A required, read-bound producer of a case row. Its canonical slots
/// and issued answer references travel together through the host.
// v2-guard: law-trait
pub trait WorthApprovalCase: 'static {
    type Subject: crate::decl::WorthEntity;
    type Output: crate::decl::WorthEntity;
    const NAME: &'static str;
    const VERSION: u16;
    const READS: &'static [crate::decl::Read];
}

/// This action includes the entire declared write set of A.
// v2-guard: law-trait
pub trait Composes<A: WorthAction>: WorthAction {}

/// Target type accepted in an action's `reads(...)` clause: any declared row
/// (entity, record, relation) or observed channel.
// v2-guard: law-trait
pub trait ReadableTarget: 'static {
    const TARGET_NAME: &'static str;
}

/// The action may read the rows of `T`: every type its
/// `writes(..)` or `reads(..)` names.
#[diagnostic::on_unimplemented(
    message = "action `{Self}` does not declare that it reads `{T}`",
    label = "this read is outside the action's declared `reads(..)` or `writes(..)`",
    note = "add `{T}` to the action's `reads(..)` or `writes(..)`"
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
pub trait WritesField<E: ?Sized, F>: 'static {}

/// Only authored fields can be assigned directly.
#[diagnostic::on_unimplemented(
    message = "field `{F}` is derived or maintained by WORTH. Write its source fields instead"
)]
// v2-guard: law-trait
pub trait AuthoredField<F> {}

/// The field's declared writer policy, independent of action scope.
#[diagnostic::on_unimplemented(
    message = "field `{F}` is guarded by written_by. Action `{A}` is not a listed writer"
)]
// v2-guard: law-trait
pub trait FieldWriter<F, A: ?Sized> {}

/// Both assignment and the active writer must be admitted.
// v2-guard: law-trait
pub trait WritableField<F, A: ?Sized>: AuthoredField<F> + FieldWriter<F, A> {}
impl<E: AuthoredField<F> + FieldWriter<F, A>, F, A: ?Sized> WritableField<F, A> for E {}
