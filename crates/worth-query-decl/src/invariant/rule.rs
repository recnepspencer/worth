//! `WorthInvariant`: one trait, two steps, one read per scope.

use std::collections::BTreeSet;
use std::fmt;

use super::rows::{ScopeRows, StoredRow};
use super::scope::{ChangedKey, KeyChange, Scope, ScopeSelect};
use crate::{Error, WorthEntity};

/// Why a rule refused a candidate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Violation {
    message: String,
}

impl Violation {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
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
// v2-guard: law-trait
pub trait WorthInvariant: 'static {
    /// The persisted rule name.
    const NAME: &'static str;
    type Entity: WorthEntity;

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
    prepare: fn(&KeyChange) -> Result<ScopeSelect, Error>,
    check: fn(ScopeSelect, &[StoredRow]) -> Result<(), Error>,
}

impl RuleDecl {
    pub const fn of<I: WorthInvariant>() -> Self {
        Self {
            name: I::NAME,
            entity: <I::Entity as crate::WorthRow>::NAME,
            prepare: prepare::<I>,
            check: check::<I>,
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// The entity whose changed keys the rule watches.
    pub const fn entity(&self) -> &'static str {
        self.entity
    }

    /// The scope `change` affects.
    pub fn prepare(&self, change: &KeyChange) -> Result<ScopeSelect, Error> {
        (self.prepare)(change)
    }

    /// Checks the rows of one scope.
    pub fn check(&self, scope: ScopeSelect, rows: &[StoredRow]) -> Result<(), Error> {
        (self.check)(scope, rows)
    }

    /// Checks a candidate's changed keys: each distinct scope is loaded by
    /// `load` exactly once, in scope order, and checked.
    pub fn check_changes(
        &self,
        changes: &[KeyChange],
        mut load: impl FnMut(ScopeSelect) -> Result<Vec<StoredRow>, Error>,
    ) -> Result<(), Error> {
        self.check_changes_with(changes, &mut load)
    }

    fn check_changes_with(
        &self,
        changes: &[KeyChange],
        load: &mut dyn FnMut(ScopeSelect) -> Result<Vec<StoredRow>, Error>,
    ) -> Result<(), Error> {
        let scopes = changes
            .iter()
            .map(|change| self.prepare(change))
            .collect::<Result<BTreeSet<_>, _>>()?;
        scopes
            .into_iter()
            .try_for_each(|scope| self.check(scope, &load(scope)?))
    }
}

fn prepare<I: WorthInvariant>(change: &KeyChange) -> Result<ScopeSelect, Error> {
    Ok(I::prepare_scope(ChangedKey::admit(change)?).select())
}

fn check<I: WorthInvariant>(scope: ScopeSelect, rows: &[StoredRow]) -> Result<(), Error> {
    let scope = Scope::admit(scope)?;
    let rows = ScopeRows::admit(rows)?;
    I::check(&scope, rows).map_err(|violation| Error::RuleViolated {
        rule: I::NAME,
        message: violation.message,
    })
}
