//! `WorthInvariant`: one trait, two steps, one read per scope.

use std::fmt;

use super::follow::{Follow, FollowDecl};
use super::rows::{ScopeRows, StoredRow};
use super::scope::{ChangedKey, KeyChange, Scope, ScopeSelect};
use super::{RuleChanges, Watch, WorthRule};
use crate::{Error, FieldRef, FieldType, WorthEntity, WorthRow};

/// Why a rule refused a candidate, and the declared fields that witness it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Violation {
    message: String,
    reason: Option<&'static str>,
    witnesses: Vec<(&'static str, &'static str)>,
}

impl Violation {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            reason: None,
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
    pub fn witness<R: WorthRow, T: FieldType, const I: u16>(
        mut self,
        field: FieldRef<R, T, I>,
    ) -> Self {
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
        Self::new(error.to_string())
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
/// A rule may also read across relations: each [`Follow`] in
/// [`WorthInvariant::FOLLOWS`] hands every row of a scope the neighbours
/// one hop along a declared relation ([`Row::targets`](crate::Row::targets),
/// [`Row::sources`](crate::Row::sources)). The spine then decides a row
/// again whenever one of its followed edges is added or removed, or a
/// neighbour changes, on every commit, rebase and merge.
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
/// a program lists it.
#[derive(Clone, Copy, Debug)]
pub struct RuleDecl {
    name: &'static str,
    entity: &'static str,
    table: worth_id::TableId,
    input: RuleInput,
}

/// A row callback never receives a measured value.
#[derive(Clone, Copy, Debug)]
pub enum RuleInput {
    Changes {
        watch: &'static [Watch],
        reads: &'static [crate::EntityDecl],
        check: fn(&RuleChanges<'_>) -> Result<(), Violation>,
    },
    Rows {
        follows: fn() -> Vec<FollowDecl>,
        prepare: fn(&KeyChange) -> Result<ScopeSelect, Error>,
        check: fn(ScopeSelect, &[StoredRow]) -> Result<(), Error>,
    },
    Nonnegative {
        index: crate::IndexDecl,
        owner: worth_id::TableId,
    },
}

impl<I: WorthInvariant> WorthRule for I {
    const RULE: RuleDecl = RuleDecl {
        name: I::NAME,
        entity: <I::Entity as crate::WorthRow>::ROW_NAME,
        table: <I::Entity as WorthEntity>::ENTITY.table(),
        input: RuleInput::Rows {
            follows: follows::<I>,
            prepare: prepare::<I>,
            check: check::<I>,
        },
    };
}

impl RuleDecl {
    pub const fn of<I: WorthRule>() -> Self {
        I::RULE
    }

    /// Check net edits to one or more row types or relations. The first
    /// watch supplies the program catalog's subject (a link's source).
    /// Only the listed reads may be loaded by `RuleChanges::candidate`.
    /// As with scoped rules, use a public refusal message without row values.
    pub const fn changes<const N: usize>(
        name: &'static str,
        watch: &'static [Watch; N],
        reads: &'static [crate::EntityDecl],
        check: fn(&RuleChanges<'_>) -> Result<(), Violation>,
    ) -> Self {
        const { assert!(N > 0, "a changed-row rule needs at least one watch") }
        let (Watch::Rows(first) | Watch::Links(_, first, _)) = watch[0];
        Self {
            name,
            entity: first.name(),
            table: first.table(),
            input: RuleInput::Changes {
                watch,
                reads,
                check,
            },
        }
    }

    /// Protect each bucket of the installed index, including blind writes.
    pub const fn nonnegative<I: crate::GroupIndex>(name: &'static str) -> Self
    where
        I::On: WorthEntity,
    {
        Self {
            name,
            entity: I::On::ROW_NAME,
            table: I::On::ENTITY.table(),
            input: RuleInput::Nonnegative {
                index: I::INDEX,
                owner: I::Owner::ENTITY.table(),
            },
        }
    }

    pub const fn input(&self) -> RuleInput {
        self.input
    }

    /// Declared dependency for rule inspection.
    pub fn measure(&self) -> Option<crate::IndexDecl> {
        match self.input {
            RuleInput::Rows { .. } | RuleInput::Changes { .. } => None,
            RuleInput::Nonnegative { index, .. } => Some(index),
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// The entity whose changed keys the rule watches.
    pub const fn entity(&self) -> &'static str {
        self.entity
    }

    /// The table of the watched entity's rows.
    pub const fn table(&self) -> worth_id::TableId {
        self.table
    }

    /// The relations the rule reads along, in the order its rows carry
    /// their neighbours.
    pub fn follows(&self) -> Vec<FollowDecl> {
        match self.input {
            RuleInput::Rows { follows, .. } => follows(),
            RuleInput::Nonnegative { .. } | RuleInput::Changes { .. } => Vec::new(),
        }
    }

    /// The scope `change` affects.
    pub fn prepare(&self, change: &KeyChange) -> Result<ScopeSelect, Error> {
        match self.input {
            RuleInput::Rows { prepare, .. } => prepare(change),
            RuleInput::Changes { .. } => Err(Error::invalid(
                self.name,
                "a changed-row rule has no row scope",
            )),
            RuleInput::Nonnegative { .. } => Err(Error::invalid(
                self.name,
                "a measured rule has no row scope",
            )),
        }
    }

    /// Checks the rows of one scope.
    pub fn check(&self, scope: ScopeSelect, rows: &[StoredRow]) -> Result<(), Error> {
        match self.input {
            RuleInput::Rows { check, .. } => check(scope, rows),
            RuleInput::Changes { .. } => Err(Error::invalid(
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

fn follows<I: WorthInvariant>() -> Vec<FollowDecl> {
    I::FOLLOWS.iter().map(Follow::decl).collect()
}

fn prepare<I: WorthInvariant>(change: &KeyChange) -> Result<ScopeSelect, Error> {
    Ok(I::prepare_scope(ChangedKey::admit(change)?).select())
}

fn check<I: WorthInvariant>(scope: ScopeSelect, rows: &[StoredRow]) -> Result<(), Error> {
    let scope = Scope::admit(scope)?;
    let rows = ScopeRows::admit(rows, I::FOLLOWS)?;
    I::check(&scope, rows).map_err(|violation| Error::RuleViolated {
        rule: I::NAME,
        message: violation.described(),
    })
}
