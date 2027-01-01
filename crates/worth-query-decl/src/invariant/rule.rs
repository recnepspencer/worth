//! `WorthInvariant`: one trait, two steps, one read per scope.

use std::any::TypeId;
use std::fmt;

use super::attempt::Attempt;
use super::bound::{WorthBoundChangeRule, WorthBoundInvariant};
use super::follow::{Follow, FollowDecl};
use super::rows::{ScopeRows, StoredRow};
use super::scope::{ChangedKey, ChangedRow, InvariantScope, Scope};
use super::{RuleChanges, Watch, WorthRule};
use crate::decl::WorthEntity;
use crate::field::FieldType;
use crate::row::FieldRef;
use crate::row::WorthRow;
use crate::{decl::EntityDecl, Error};

/// A floor covers the whole disclosure owner or one integer bucket within it.
// v2-guard: law-trait
pub trait FloorKey<O: WorthEntity>: crate::group::GroupKey {}
impl<O: WorthEntity> FloorKey<O> for (i64,) {}
impl<O: WorthEntity> FloorKey<O> for crate::EntityRef<O> {}

/// Why a rule refused a candidate, and the declared fields that witness it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Violation {
    message: String,
    reason: Option<&'static str>,
    pub(super) read_failed: bool,
    pub(super) subject: Option<worth_id::EntityId>,
    witnesses: Vec<(&'static str, &'static str)>,
}

impl Violation {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            reason: None,
            subject: None,
            read_failed: false,
            witnesses: Vec::new(),
        }
    }

    /// Select a public schema tag declared in `WorthGate::REASONS`.
    /// The message and witnesses stay private on gate refusals.
    #[must_use]
    pub fn with_reason(mut self, reason: &'static str) -> Self {
        self.reason = Some(reason);
        self
    }

    pub fn reason(&self) -> Option<&'static str> {
        self.reason
    }

    /// Names `field` of row type `R` as a witness of the violation: the
    /// refusal reports it as `row.field`.
    #[must_use]
    pub fn witness<R: WorthRow, T: FieldType, I>(mut self, field: FieldRef<R, T, I>) -> Self {
        if let Some(decl) = R::FIELDS.get(field.index()) {
            self.witnesses.push((R::ROW_NAME, decl.name()));
        }
        self
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    /// The witnessing fields, each as its row's and its own declared name.
    pub fn witnesses(&self) -> &[(&'static str, &'static str)] {
        &self.witnesses
    }

    /// The message with its witnesses, as a refusal reports it.
    pub(super) fn described(&self) -> String {
        if self.witnesses.is_empty() {
            return self.message.clone();
        }
        let named: Vec<String> = (self.witnesses.iter())
            .map(|(row, field)| format!("{row}.{field}"))
            .collect();
        format!("{} (witnesses: {})", self.message, named.join(", "))
    }
}

impl From<Error> for Violation {
    fn from(error: Error) -> Self {
        Self {
            read_failed: true,
            ..Self::new(error.to_string())
        }
    }
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// A business invariant over rows of [`WorthInvariant::Entity`].
///
/// [`WorthInvariant::prepare_scope`] maps each changed key to the scope it
/// affects, from keys alone; the platform deduplicates scopes and reads each
/// once for [`WorthInvariant::check`]. Reading a row while choosing a scope
/// is unrepresentable, so a rule never reads the same rows twice.
///
/// A rule can read across relations with [`Row::reached`](crate::invariant::Row::reached).
/// Each [`Follow`] in [`WorthInvariant::FOLLOWS`] declares a path starting
/// with [`FollowPath::targets`](crate::invariant::FollowPath::targets) or
/// [`FollowPath::sources`](crate::invariant::FollowPath::sources). On every commit,
/// rebase and merge the spine checks a row again whenever a followed edge
/// is added or removed or a reached row changes.
///
/// A refusal's message reaches the writer as written, whatever they may
/// read: name the rule's condition, never a neighbour's field values.
// v2-guard: law-trait
pub trait WorthInvariant: 'static {
    /// The persisted rule name.
    const NAME: &'static str;
    type Entity: WorthEntity;

    /// The relations [`WorthInvariant::check`] reads along; none by default.
    const FOLLOWS: &'static [Follow<Self::Entity>] = &[];

    fn prepare_scope(changed: ChangedKey<'_, Self::Entity>) -> Scope<Self::Entity>;

    fn check(
        scope: &Scope<Self::Entity>,
        rows: ScopeRows<'_, Self::Entity>,
    ) -> Result<(), Violation>;
}

/// A declared rule with its typed steps behind plain function pointers, as
/// a program lists it. A host-bound rule's decision is no part of it: each
/// home binds one ([`crate::invariant::RuleBinding`]).
#[derive(Clone, Copy, Debug)]
pub struct RuleDecl {
    name: &'static str,
    /// The exact declaration of the entity the rule decides, which the
    /// program must declare identically.
    subject: EntityDecl,
    input: RuleInput,
    /// The host-bound rule type, so only a binding made for that very
    /// type decides it; `None` for a rule deciding by its declared check.
    bound_type: Option<fn() -> TypeId>,
    /// The type [`RuleDecl::of`] took the rule from.
    listed_as: Option<fn() -> TypeId>,
}

/// A row callback never receives a measured value. A host-bound rule
/// declares what it reads; each home binds the closure that decides it.
#[derive(Clone, Copy, Debug)]
pub enum RuleInput {
    Changes {
        watch: &'static [Watch],
        reads: &'static [crate::decl::EntityDecl],
        check: fn(&RuleChanges<'_>) -> Result<(), Violation>,
    },
    BoundChanges {
        watch: &'static [Watch],
        reads: &'static [crate::decl::EntityDecl],
    },
    Rows {
        follows: fn() -> Vec<FollowDecl>,
        prepare: fn(&ChangedRow) -> Result<InvariantScope, Error>,
        check: fn(InvariantScope, &[StoredRow], super::CheckReads<'_>) -> Result<(), Error>,
    },
    BoundRows {
        follows: fn() -> Vec<FollowDecl>,
        prepare: fn(&ChangedRow) -> Result<InvariantScope, Error>,
    },
    Nonnegative {
        index: crate::decl::ReductionDecl,
        /// The exact declaration of the group's owner entity.
        owner: EntityDecl,
    },
}

impl<I: WorthInvariant> WorthRule for I {
    const RULE: RuleDecl = RuleDecl {
        name: I::NAME,
        subject: <I::Entity as WorthEntity>::ENTITY,
        input: RuleInput::Rows {
            follows: || follows(I::FOLLOWS),
            prepare: |change| prepare(change, I::prepare_scope),
            check: |scope, rows, reads| decide(I::NAME, I::FOLLOWS, (scope, rows, reads), I::check),
        },
        bound_type: None,
        listed_as: Some(TypeId::of::<I>),
    };
}

impl RuleDecl {
    pub const fn of<I: WorthRule>() -> Self {
        Self {
            listed_as: Some(TypeId::of::<I>),
            ..I::RULE
        }
    }

    pub(crate) fn listed_as(&self) -> Option<TypeId> {
        self.listed_as.map(|rule| rule())
    }

    /// Check net edits to one or more row types or relations. The first
    /// watch supplies the program catalog's subject (a link's source).
    /// Only the listed reads may be loaded by `RuleChanges::candidate`.
    /// As with scoped rules, use a public refusal message without row values.
    pub const fn changes<const N: usize>(
        name: &'static str,
        watch: &'static [Watch; N],
        reads: &'static [crate::decl::EntityDecl],
        check: fn(&RuleChanges<'_>) -> Result<(), Violation>,
    ) -> Self {
        const { assert!(N > 0, "a changed-row rule needs at least one watch") }
        Self {
            name,
            subject: *watch[0].entity(),
            input: RuleInput::Changes {
                watch,
                reads,
                check,
            },
            bound_type: None,
            listed_as: None,
        }
    }

    /// A changed-row rule whose decision each home binds with
    /// `HomeBuilder::bind_changes`, reading what `R` declares.
    pub const fn bound_changes<R: WorthBoundChangeRule>() -> Self {
        const {
            assert!(
                !R::WATCH.is_empty(),
                "a changed-row rule needs at least one watch"
            )
        }
        let [first, ..] = R::WATCH else {
            unreachable!()
        };
        let bound_type: fn() -> TypeId = TypeId::of::<R>;
        Self {
            name: R::NAME,
            subject: *first.entity(),
            input: RuleInput::BoundChanges {
                watch: R::WATCH,
                reads: R::READS,
            },
            bound_type: Some(bound_type),
            listed_as: Some(TypeId::of::<R>),
        }
    }

    /// A scoped invariant whose check each home binds with
    /// `HomeBuilder::bind_invariant`, over the scopes `I` prepares.
    pub const fn bound_invariant<I: WorthBoundInvariant>() -> Self {
        let bound_type: fn() -> TypeId = TypeId::of::<I>;
        Self {
            name: I::NAME,
            subject: <I::Entity as WorthEntity>::ENTITY,
            input: RuleInput::BoundRows {
                follows: || follows(I::FOLLOWS),
                prepare: |change| prepare(change, I::prepare_scope),
            },
            bound_type: Some(bound_type),
            listed_as: Some(TypeId::of::<I>),
        }
    }

    /// Protect each bucket of the installed index, including blind writes.
    pub const fn nonnegative<I: crate::reduction::WorthReduction>(name: &'static str) -> Self
    where
        <I::Group as crate::group::WorthGroup>::Key:
            FloorKey<<I::Group as crate::group::WorthGroup>::Owner>,
    {
        let index = crate::decl::ReductionDecl::of::<I>();
        Self {
            name,
            subject: *index.row,
            input: RuleInput::Nonnegative {
                index,
                owner: *index.owner,
            },
            bound_type: None,
            listed_as: None,
        }
    }

    pub const fn input(&self) -> RuleInput {
        self.input
    }

    /// Declared dependency for rule inspection.
    pub fn measure(&self) -> Option<crate::decl::ReductionDecl> {
        match self.input {
            RuleInput::Rows { .. }
            | RuleInput::BoundRows { .. }
            | RuleInput::Changes { .. }
            | RuleInput::BoundChanges { .. } => None,
            RuleInput::Nonnegative { index, .. } => Some(index),
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// The entity whose changed keys the rule watches.
    pub const fn entity(&self) -> &'static str {
        self.subject.name()
    }

    /// The table of the watched entity's rows.
    pub const fn table(&self) -> worth_id::TableId {
        self.subject.table()
    }

    /// The exact declaration of the watched entity.
    pub(crate) const fn subject(&self) -> &EntityDecl {
        &self.subject
    }

    /// Whether both are host-bound rules declared by the very same type.
    pub(super) fn bound_by_same_type(&self, other: &Self) -> bool {
        (self.bound_type.zip(other.bound_type)).is_some_and(|(made, declared)| made() == declared())
    }

    /// The relations the rule reads along, in the order its rows carry
    /// their neighbours.
    pub fn follows(&self) -> Vec<FollowDecl> {
        match self.input {
            RuleInput::Rows { follows, .. } | RuleInput::BoundRows { follows, .. } => follows(),
            RuleInput::Nonnegative { .. }
            | RuleInput::Changes { .. }
            | RuleInput::BoundChanges { .. } => Vec::new(),
        }
    }

    /// The scope `change` affects.
    pub fn prepare(&self, change: &ChangedRow) -> Result<InvariantScope, Error> {
        match self.input {
            RuleInput::Rows { prepare, .. } | RuleInput::BoundRows { prepare, .. } => {
                prepare(change)
            }
            RuleInput::Changes { .. } | RuleInput::BoundChanges { .. } => Err(Error::invalid(
                self.name,
                "a changed-row rule has no row scope",
            )),
            RuleInput::Nonnegative { .. } => Err(Error::invalid(
                self.name,
                "a measured rule has no row scope",
            )),
        }
    }

    /// Checks the rows of one scope by the rule's declared check; a
    /// host-bound rule is checked by its home's binding ([`crate::invariant::RuleCheck`]).
    pub fn check(
        &self,
        scope: InvariantScope,
        rows: &[StoredRow],
        reads: super::CheckReads<'_>,
    ) -> Result<(), Error> {
        match self.input {
            RuleInput::Rows { check, .. } => check(scope, rows, reads),
            RuleInput::BoundRows { .. } => Err(super::bound::unbound(self.name)),
            RuleInput::Changes { .. } | RuleInput::BoundChanges { .. } => Err(Error::invalid(
                self.name,
                "a changed-row rule requires deltas",
            )),
            RuleInput::Nonnegative { .. } => Err(Error::invalid(
                self.name,
                "a measured rule requires an installed index",
            )),
        }
    }
}

pub(super) fn follows<E: WorthEntity>(follows: &'static [Follow<E>]) -> Vec<FollowDecl> {
    follows.iter().map(Follow::decl).collect()
}
fn prepare<E: WorthEntity>(
    c: &ChangedRow,
    s: fn(ChangedKey<'_, E>) -> Scope<E>,
) -> Result<InvariantScope, Error> {
    Ok(s(ChangedKey::admit(c)?).select())
}
/// Admits one scope's rows as rows of `E` following `follows`, and decides them by `check`.
pub(super) fn decide<E: WorthEntity>(
    name: &'static str,
    follows: &'static [Follow<E>],
    (scope, rows, reads): (InvariantScope, &[StoredRow], super::CheckReads<'_>),
    check: impl FnOnce(&Scope<E>, ScopeRows<'_, E>) -> Result<(), Violation>,
) -> Result<(), Error> {
    let scope = Scope::admit(scope)?;
    let attempt = Attempt::new(reads.within(scope.select()));
    let answer = check(&scope, ScopeRows::admit(rows, follows, &attempt)?);
    attempt.into_fault().conclude(name, answer)
}
