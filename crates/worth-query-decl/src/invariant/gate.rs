//! `WorthGate`: a branch quality gate, decided by the spine on every
//! movement of a governed branch's ref — a commit, a merge, a revert, a
//! fast-forward, an undo or a redo. Like a [`WorthInvariant`], it chooses
//! one scope from the movement alone. A disclosed refusal names the gate
//! and optionally a public tag and subject. The gate may judge the
//! movement itself: who makes it ([`Landing::actor`]), how
//! ([`Landing::movement`]), which refs it publishes beside the head
//! ([`Landing::edits`]), and how each row stood before it
//! ([`Row::before`](crate::Row::before)), over only the rows it changed
//! ([`Scope::changed`]).
//!
//! [`WorthInvariant`]: crate::WorthInvariant

use worth_id::{BranchId, CommitId};

use super::follow::{Follow, FollowDecl};
use super::rows::{ScopeRows, StoredRow};
use super::rule::Violation;
use super::scope::{Scope, ScopeSelect};
use crate::decl::EntityDecl;
use crate::filter::ExpressionFilter;
use crate::{AbilityId, Error, Principal, WorthEntity};

/// How a branch's ref moves.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum LandingMove {
    /// A commit lands on the branch: an action, a cherry-pick, a
    /// reapplied merge, an adoption.
    Commit,
    /// A merge commit lands another branch's history.
    Merge,
    /// The ref fast-forwards to another branch's head.
    FastForward,
    /// An undo or a redo moves the ref along its own history.
    Rewind,
    /// A commit lands that reverts an earlier one.
    Revert,
}

/// The movement a gate decides.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Landing {
    pub target: BranchId,
    pub movement: LandingMove,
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
    /// Public rule tags safe for every caller, including readers of only
    /// part of the scope. Never distinguish hidden facts with these tags.
    /// Unlisted reasons and all message text are withheld, and a refusal
    /// without a listed reason reaches a remote caller as an absent
    /// resource: the gate may have judged rows the caller cannot read.
    /// For a row-specific failure use [`Violation::with_subject`]. After
    /// refusal the gate may run again over disclosed rows to select the
    /// witness. Choose the first failing row in the supplied id order.
    const REASONS: &'static [&'static str] = &[];
    type Entity: WorthEntity;

    /// The paths [`check`](WorthGate::check) reads into other rows, owned
    /// by anyone: from each row it decides, the `public_projection` fields
    /// of the rows a path reaches ([`Row::projected`](crate::Row::projected)).
    /// Each link of a path belongs to the row the gate decides or to the
    /// one it projects. A movement that changes a projected row, or a link
    /// to it, puts the rows that reach it in [`Scope::changed`].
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
    Typed(fn(&Landing) -> Result<ScopeSelect, Error>),
    /// A scope chosen untyped, admitted as a scope of the gate's entity.
    Untyped {
        select: fn(&Landing) -> ScopeSelect,
        admit: fn(ScopeSelect) -> Result<ScopeSelect, Error>,
    },
}

#[derive(Clone, Copy, Debug)]
enum Decide {
    Typed(
        fn(
            &Landing,
            ScopeSelect,
            &[StoredRow],
            Option<super::GateReads<'_>>,
        ) -> Result<(), Violation>,
    ),
    /// Every row of the scope standing after the movement satisfies the
    /// boolean expression over the entity's fields.
    Expression(&'static str),
}

/// A declared gate with its steps behind plain function pointers, as a
/// branch policy lists it.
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
        scope: fn(&Landing) -> ScopeSelect,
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

    /// A movement this gate refuses lands anyway for a principal holding
    /// the domain ability in slot `ability` on the branch; the bypass is
    /// recorded on the commit it lands.
    pub const fn bypassable_by(self, ability: AbilityId) -> Self {
        Self {
            bypass: Some(ability),
            ..self
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// Public tags the relational gate may disclose on refusal.
    pub const fn reasons(&self) -> &'static [&'static str] {
        self.reasons
    }

    /// The paths the gate reads along, in the order its rows carry what
    /// they reach.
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

    /// The gate made decidable over `entity`'s rows: an expression gate's
    /// expression admitted over its fields. Refused unless `entity` is
    /// exactly the declaration the gate was made over: a same-named twin
    /// shares the table, never the fields or policies the gate decides.
    pub fn lower(&self, entity: &EntityDecl) -> Result<LoweredGate, Error> {
        if *entity != self.subject {
            return Err(Error::invalid(
                self.name,
                "the gate reads an entity declared otherwise than the program declares it",
            ));
        }
        let filter = match self.decide {
            Decide::Typed(_) => None,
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
    pub fn prepare(&self, landing: &Landing) -> Result<ScopeSelect, Error> {
        match self.decl.prepare {
            Prepare::Typed(prepare) => prepare(landing),
            Prepare::Untyped { select, admit } => admit(select(landing)),
        }
    }

    /// Decides the rows of one scope.
    pub fn check(
        &self,
        landing: &Landing,
        scope: ScopeSelect,
        rows: &[StoredRow],
        reads: Option<super::GateReads<'_>>,
    ) -> Result<(), Violation> {
        match (self.decl.decide, &self.filter) {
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

fn prepare<G: WorthGate>(landing: &Landing) -> Result<ScopeSelect, Error> {
    admit_scope::<G::Entity>(G::prepare_scope(landing).select())
}

fn admit_scope<E: WorthEntity>(select: ScopeSelect) -> Result<ScopeSelect, Error> {
    Scope::<E>::admit(select).map(|scope| scope.select())
}

fn check<G: WorthGate>(
    landing: &Landing,
    select: ScopeSelect,
    rows: &[StoredRow],
    reads: Option<super::GateReads<'_>>,
) -> Result<(), Violation> {
    let scope = Scope::admit(select)?;
    let mut rows = ScopeRows::admit(rows, G::FOLLOWS)?.projecting();
    if select == ScopeSelect::Changed {
        rows.reads = reads;
    }
    // The public lowered check also keeps messages and witnesses private.
    G::check(landing, &scope, rows).map_err(|violation| {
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
