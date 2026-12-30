//! A [`WorthGate`] checks branch movements except audit-only emergency elevation.
//! Its [`Landing`] supplies the mover, the movement, trusted time and
//! accompanying ref edits. [`Scope::changed`] selects affected rows,
//! including deletions, with their [prior values](crate::Row::before).

use super::{
    attempt::Attempt,
    follow::{Follow, FollowDecl},
    rows::{ScopeRows, StoredRow},
    rule::Violation,
    scope::{InvariantScope, Scope},
};
use crate::{decl::EntityDecl, filter::ExpressionFilter, AbilityId, Error, Principal, WorthEntity};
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
    pub fn approved_action<A: crate::WorthAction>(&self) -> Option<worth_id::EntityId> {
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
    /// ([`Row::projected`](crate::Row::projected)). Each link of a path belongs to the row the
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

#[derive(Clone, Copy, Debug)]
enum Decide {
    Typed(
        fn(&Landing, InvariantScope, &[StoredRow], super::CheckReads<'_>) -> Result<(), Violation>,
    ),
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
    subject: EntityDecl,
    prepare: Prepare,
    decide: Decide,
    follows: fn() -> Vec<FollowDecl>,
    reasons: &'static [&'static str],
    bypass: Option<AbilityId>,
}

impl BranchGateDecl {
    /// Require every standing deadline of E to be strictly in the future.
    pub const fn current<E: WorthEntity>() -> Self {
        Self {
            name: E::ROW_NAME,
            subject: E::ENTITY,
            prepare: Prepare::Typed(|_| Ok(InvariantScope::Changed)),
            decide: Decide::Current,
            follows: Vec::new,
            reasons: &["expired"],
            bypass: None,
        }
    }

    pub const fn of<G: WorthGate>() -> Self {
        Self {
            name: G::NAME,
            subject: <G::Entity as WorthEntity>::ENTITY,
            prepare: Prepare::Typed(prepare::<G>),
            decide: Decide::Typed(check::<G>),
            follows: || super::rule::follows(G::FOLLOWS),
            reasons: G::REASONS,
            bypass: None,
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
            subject: E::ENTITY,
            prepare: Prepare::Untyped {
                select: scope,
                admit: admit_scope::<E>,
            },
            decide: Decide::Expression(expression),
            follows: Vec::new,
            reasons: &[],
            bypass: None,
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
        matches!(self.decide, Decide::Current)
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
    pub const fn entity(&self) -> &'static str {
        self.subject.name()
    }
    pub const fn table(&self) -> worth_id::TableId {
        self.subject.table()
    }
    pub const fn bypass(&self) -> Option<AbilityId> {
        self.bypass
    }
    /// The gate made decidable over `entity`'s rows: an expression gate's expression admitted
    /// over its fields. Refused unless `entity` is exactly the declaration the gate was made
    /// over: a same-named twin shares the table, never the fields or policies the gate decides.
    pub fn lower(&self, entity: &EntityDecl) -> Result<LoweredGate, Error> {
        if *entity != self.subject {
            return Err(Error::invalid(
                self.name,
                "the gate reads an entity declared otherwise than the program declares it",
            ));
        }
        let filter = match self.decide {
            Decide::Current if entity.deadline().is_none() => {
                return Err(Error::invalid(
                    self.name,
                    "current requires a valid_until field",
                ))
            }
            Decide::Typed(_) | Decide::Current => None,
            Decide::Expression(source) => Some(entity.admit_expression(self.name, source)?),
        };
        Ok(LoweredGate {
            decl: *self,
            filter,
        })
    }
}

/// A gate ready to decide movements.
#[derive(Clone, Debug)]
pub struct LoweredGate {
    decl: BranchGateDecl,
    filter: Option<ExpressionFilter>,
}

impl LoweredGate {
    /// The scope `landing` decides.
    pub fn prepare(&self, landing: &Landing) -> Result<InvariantScope, Error> {
        match self.decl.prepare {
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
        match (self.decl.decide, &self.filter) {
            (Decide::Current, _) => {
                let unavailable = || Violation::new("missing deadline index");
                let (_, index) = self.decl.subject.deadline().ok_or_else(unavailable)?;
                let lookup = reads.lookups.ok_or_else(unavailable)?;
                let expired = crate::IndexProbe::Successor {
                    key: vec![crate::Value::Timestamp(crate::Timestamp::MIN)],
                    inclusive: true,
                    upper: Some(vec![crate::Value::Timestamp(landing.now)]),
                };
                if (lookup.probe)(index, None, &expired)?.is_empty() {
                    Ok(())
                } else {
                    Err(Violation::new("gate refused").with_reason("expired"))
                }
            }
            (Decide::Typed(check), _) => check(landing, scope, rows, reads),
            (Decide::Expression(_), Some(filter)) => {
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
            (Decide::Expression(_), None) => Err(Violation::new(
                "an expression gate decides only once lowered",
            )),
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
