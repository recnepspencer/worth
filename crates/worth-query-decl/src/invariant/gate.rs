//! A [`WorthGate`] checks branch movements except audit-only emergency elevation.
//! Its [`Landing`] supplies the mover, the movement, trusted time and
//! accompanying ref edits. [`Scope::changed`] selects affected rows,
//! including deletions, with their [prior values](crate::invariant::Row::before).

use super::{
    attempt::Attempt,
    follow::{Follow, FollowDecl},
    rows::{ScopeRows, StoredRow},
    rule::Violation,
    scope::{InvariantScope, Scope},
};
use crate::decl::WorthEntity;
use crate::{decl::EntityDecl, filter::ExpressionFilter, Error, Principal};
use worth_authz::AbilityId;
use worth_id::{BranchId, CommitId};

pub use worth_value::RefMove;
/// The movement a gate decides.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Landing {
    pub target: BranchId,
    pub movement: RefMove,
    /// The home's trusted clock for this decision. Publication checks again
    /// at its own instant if time advanced after a preview or seal. The
    /// full and disclosed checks of one decision see the same timestamp.
    pub now: crate::Timestamp,
    /// The principal moving the ref; `None` for a movement bound to none.
    /// Compare it with a [`Principal`] field the rows disclose, never
    /// with what a commit log records, and never name it in a refusal.
    pub actor: Option<Principal>,
    /// For a merge or fast-forward: the source head it lands.
    pub source_head: Option<CommitId>,
    /// For a merge or fast-forward: every merge base.
    pub bases: Vec<CommitId>,
    /// Every pin, tag and freeze the mover lands in the same frame.
    pub edits: worth_authz::PublicationEdits,
}

impl Landing {
    /// Only an admitted merge can supply a subject for this declaration.
    pub fn approved_action<A: crate::decl::WorthAction>(&self) -> Option<worth_id::EntityId> {
        self.edits
            .signed()
            .filter(|a| a.name == A::ACTION.name() && a.version == A::ACTION.version())
            .map(|a| a.subject)
    }
    pub fn approval_digest(&self) -> Option<[u8; 32]> {
        self.edits.signed().map(|a| a.digest)
    }
}

impl Violation {
    /// Refuse a gate on a row of its scope. Only a declared reason and
    /// a subject selected over disclosed rows can reach the caller.
    pub fn with_subject<E: WorthEntity>(reason: &'static str, row: crate::EntityRef<E>) -> Self {
        let mut refusal = Self::new("gate refused").with_reason(reason);
        refusal.subject = Some(row.id());
        refusal
    }
    /// A failed field read cannot witness a refusal under disclosure.
    pub fn read_failed(&self) -> bool {
        self.read_failed
    }
    pub fn subject(&self) -> Option<worth_id::EntityId> {
        self.subject
    }
}

/// A gate with no caller-selected scope or predicate. Its obligations
/// are compiled from all registered entities during assembly.
// v2-guard: law-trait
pub trait WorthReferenceGate: 'static {
    const NAME: &'static str;
    const SCOPE: ReferenceScope = ReferenceScope::Named;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReferenceScope {
    Named,
    Field(&'static str, u16),
    AllFollows,
}

/// The union of every generated `#[worth(follows)]` field gate in the
/// assembled program. List it in `#[worth(..., gates(AllFollows))]`
/// to check the destination of updates to a protected branch, including
/// fast-forwards. Creating a branch with `Home::fork` does not run the gate.
pub struct AllFollows;

impl WorthReferenceGate for AllFollows {
    const NAME: &'static str = "worth.all_follows";
    const SCOPE: ReferenceScope = ReferenceScope::AllFollows;
}

impl PolicyGate for AllFollows {
    const GATE: BranchGateDecl = BranchGateDecl::reference::<Self>();
}

/// Generated only for a field declared with `#[worth(follows)]`.
#[diagnostic::on_unimplemented(message = "this field requires #[worth(follows)]")]
// v2-guard: law-trait
pub trait Follows<I>: WorthEntity {
    const GATE: &'static str;
}

impl<R: Follows<I>, E: crate::pending::EmittedEntity, I: crate::row::FieldMarker + 'static>
    WorthReferenceGate for crate::row::FieldRef<R, crate::FollowRef<E>, I>
{
    const NAME: &'static str = R::GATE;
    const SCOPE: ReferenceScope = ReferenceScope::Field(R::ROW_NAME, I::POSITION);
}

/// Any gate (row gate or reference gate) that can be listed in `#[derive(WorthPolicy)]`.
// v2-guard: law-trait
pub trait PolicyGate: 'static {
    const GATE: BranchGateDecl;
}

/// A branch quality gate over rows of [`WorthGate::Entity`].
// v2-guard: law-trait
pub trait WorthGate: 'static {
    /// The persisted gate name.
    const NAME: &'static str;
    /// Public rule tags safe for every caller, including readers of only part of the scope.
    /// Never distinguish hidden facts with these tags. Unlisted reasons and all message text are
    /// withheld, and a refusal without a listed reason reaches a remote caller as an absent
    /// resource: the gate may have judged rows the caller cannot read. For a row-specific
    /// failure use [`Violation::with_subject`]. After refusal the gate may run again over
    /// disclosed rows to select the witness. Choose the first failing row in the supplied id
    /// order.
    const REASONS: &'static [&'static str] = &[];
    type Entity: WorthEntity;

    /// The paths [`check`](WorthGate::check) reads into other rows, owned by anyone: from each
    /// row it decides, the `public_projection` fields of the rows a path reaches
    /// ([`Row::projected`](crate::invariant::Row::projected)). Each link of a path belongs to the row the
    /// gate decides or to the one it projects. A movement that changes a projected row, or a
    /// link to it, puts the rows that reach it in [`Scope::changed`].
    const FOLLOWS: &'static [Follow<Self::Entity>] = &[];

    fn prepare_scope(landing: &Landing) -> Scope<Self::Entity>;

    fn check(
        landing: &Landing,
        scope: &Scope<Self::Entity>,
        rows: ScopeRows<'_, Self::Entity>,
    ) -> Result<(), Violation>;
}

#[derive(Clone, Copy, Debug)]
enum Prepare {
    Typed(fn(&Landing) -> Result<InvariantScope, Error>),
    /// A scope chosen untyped, admitted as a scope of the gate's entity.
    Untyped {
        select: fn(&Landing) -> InvariantScope,
        admit: fn(InvariantScope) -> Result<InvariantScope, Error>,
    },
}

type GateCheck =
    fn(&Landing, InvariantScope, &[StoredRow], super::CheckReads<'_>) -> Result<(), Violation>;

#[derive(Clone, Copy, Debug)]
enum Decide {
    Typed(GateCheck),
    /// Every row of the scope standing after the movement satisfies the
    /// boolean expression over the entity's fields.
    Expression(&'static str),
    Current,
}

/// A declared gate with its steps behind plain function pointers, as a branch policy lists it.
#[derive(Clone, Copy, Debug)]
pub struct BranchGateDecl {
    name: &'static str,
    /// The exact declaration of the entity the gate decides, which the
    /// program must declare identically.
    rule: Option<(EntityDecl, Prepare, Decide)>,
    pub(crate) reference: ReferenceScope,
    follows: fn() -> Vec<FollowDecl>,
    reasons: &'static [&'static str],
    bypass: Option<AbilityId>,
}

impl BranchGateDecl {
    /// Require every standing deadline of E to be strictly in the future.
    pub const fn current<E: WorthEntity>() -> Self {
        Self {
            name: E::ROW_NAME,
            rule: Some((
                E::ENTITY,
                Prepare::Typed(|_| Ok(InvariantScope::Changed)),
                Decide::Current,
            )),
            follows: Vec::new,
            reasons: &["expired"],
            bypass: None,
            reference: ReferenceScope::Named,
        }
    }

    pub const fn of<G: WorthGate>() -> Self {
        Self {
            name: G::NAME,
            rule: Some((
                G::Entity::ENTITY,
                Prepare::Typed(prepare::<G>),
                Decide::Typed(check::<G>),
            )),
            follows: || super::rule::follows(G::FOLLOWS),
            reasons: G::REASONS,
            bypass: None,
            reference: ReferenceScope::Named,
        }
    }
    pub const fn reference<G: WorthReferenceGate>() -> Self {
        Self {
            name: G::NAME,
            rule: None,
            follows: Vec::new,
            reasons: &["broken_reference"],
            bypass: None,
            reference: G::SCOPE,
        }
    }
    /// Gate `name` holds when every row of `E` in the scope `scope` chooses
    /// for a movement (admitted as a scope of `E`) satisfies `expression`,
    /// a boolean over `E`'s fields admitted when the program assembles.
    pub const fn expression<E: WorthEntity>(
        name: &'static str,
        scope: fn(&Landing) -> InvariantScope,
        expression: &'static str,
    ) -> Self {
        Self {
            name,
            rule: Some((
                E::ENTITY,
                Prepare::Untyped {
                    select: scope,
                    admit: admit_scope::<E>,
                },
                Decide::Expression(expression),
            )),
            follows: Vec::new,
            reasons: &[],
            bypass: None,
            reference: ReferenceScope::Named,
        }
    }
    /// A movement this gate refuses lands anyway for a principal holding the domain ability in
    /// slot `ability` on the branch; the bypass is recorded on the commit it lands.
    pub const fn bypassable_by(self, ability: AbilityId) -> Self {
        Self {
            bypass: Some(ability),
            ..self
        }
    }
    /// Only the built-in current gate ignores the landing clock when
    /// its table has no standing deadline. Custom scopes can read now.
    pub const fn is_current(&self) -> bool {
        matches!(self.rule, Some((_, _, Decide::Current)))
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }
    /// Public tags the relational gate may disclose on refusal.
    pub const fn reasons(&self) -> &'static [&'static str] {
        self.reasons
    }
    /// The paths the gate reads along, in the order its rows carry what they reach.
    pub fn follows(&self) -> Vec<FollowDecl> {
        (self.follows)()
    }
    pub const fn subject(&self) -> Option<EntityDecl> {
        match self.rule {
            Some((entity, ..)) => Some(entity),
            None => None,
        }
    }
    pub const fn bypass(&self) -> Option<AbilityId> {
        self.bypass
    }
    /// The gate made decidable over `entity`'s rows: an expression gate's expression admitted
    /// over its fields. Refused unless `entity` is exactly the declaration the gate was made
    /// over: a same-named twin shares the table, never the fields or policies the gate decides.
    pub fn lower(&self, entity: &EntityDecl) -> Result<LoweredGate, Error> {
        let Some((subject, prepare, decide)) = self.rule else {
            return Err(Error::invalid(
                self.name,
                "reference gates always judge the full destination",
            ));
        };
        if *entity != subject {
            return Err(Error::invalid(
                self.name,
                "the gate reads an entity declared otherwise than the program declares it",
            ));
        }
        let decide = match decide {
            Decide::Typed(check) => LoweredDecision::Typed(check),
            Decide::Current => {
                let (_, index) = entity.deadline().ok_or_else(|| {
                    Error::invalid(self.name, "current requires a valid_until field")
                })?;
                LoweredDecision::Current(index)
            }
            Decide::Expression(source) => {
                LoweredDecision::Expression(entity.admit_expression(self.name, source)?)
            }
        };
        Ok(LoweredGate { prepare, decide })
    }
}

#[derive(Clone, Debug)]
enum LoweredDecision {
    Typed(GateCheck),
    Current(&'static str),
    Expression(ExpressionFilter),
}

/// A gate ready to decide movements.
#[derive(Clone, Debug)]
pub struct LoweredGate {
    prepare: Prepare,
    decide: LoweredDecision,
}

impl LoweredGate {
    /// The scope `landing` decides.
    pub fn prepare(&self, landing: &Landing) -> Result<InvariantScope, Error> {
        match self.prepare {
            Prepare::Typed(prepare) => prepare(landing),
            Prepare::Untyped { select, admit } => admit(select(landing)),
        }
    }
    /// Decides the rows of one scope.
    pub fn check(
        &self,
        landing: &Landing,
        scope: InvariantScope,
        rows: &[StoredRow],
        reads: super::CheckReads<'_>,
    ) -> Result<(), Violation> {
        match &self.decide {
            LoweredDecision::Current(index) => {
                let lookup = reads
                    .lookups
                    .ok_or_else(|| Violation::new("missing deadline index"))?;
                let expired = crate::probe::RawIndexProbe::Successor {
                    key: vec![worth_value::Value::Timestamp(crate::Timestamp::MIN)],
                    inclusive: true,
                    upper: Some(vec![worth_value::Value::Timestamp(landing.now)]),
                };
                if (lookup.probe)(index, None, &expired)?.is_empty() {
                    Ok(())
                } else {
                    Err(Violation::new("gate refused").with_reason("expired"))
                }
            }
            LoweredDecision::Typed(check) => check(landing, scope, rows, reads),
            LoweredDecision::Expression(filter) => {
                // A row the movement deleted stands nowhere to hold it.
                for row in rows.iter().filter(|row| !row.is_deleted()) {
                    if !filter.matches(row.values())? {
                        return Err(Violation::new(
                            "a row of the gate's scope fails its expression",
                        ));
                    }
                }
                Ok(())
            }
        }
    }
}

fn prepare<G: WorthGate>(landing: &Landing) -> Result<InvariantScope, Error> {
    admit_scope::<G::Entity>(G::prepare_scope(landing).select())
}

fn admit_scope<E: WorthEntity>(select: InvariantScope) -> Result<InvariantScope, Error> {
    Scope::<E>::admit(select).map(|scope| scope.select())
}

fn check<G: WorthGate>(
    landing: &Landing,
    select: InvariantScope,
    rows: &[StoredRow],
    reads: super::CheckReads<'_>,
) -> Result<(), Violation> {
    let scope = Scope::admit(select)?;
    let attempt = Attempt::new(reads.within(select));
    let rows = ScopeRows::admit(rows, G::FOLLOWS, &attempt)?.projecting();
    let answer = G::check(landing, &scope, rows);
    // Neither a pass nor a refusal survives a failed charge or lookup.
    let answer = match attempt.into_fault().into_kept() {
        Some(fault) => Err(fault.into()),
        None => answer,
    };
    // The public lowered check also keeps messages and witnesses private.
    answer.map_err(|violation| {
        let mut refused = Violation::new("gate refused");
        refused.subject = violation.subject();
        refused.read_failed = violation.read_failed();
        match G::REASONS
            .iter()
            .find(|tag| !tag.is_empty() && Some(**tag) == violation.reason())
        {
            Some(tag) => refused.with_reason(tag),
            None => refused,
        }
    })
}
