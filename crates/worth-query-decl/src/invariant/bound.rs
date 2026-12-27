//! Host-bound rules: the program declares what a rule reads and how it
//! scopes; each home binds the closure that decides it, so two homes of
//! one program may decide it by different runtime configuration.

use std::fmt;
use std::sync::Arc;

use super::follow::Follow;
use super::rows::{ScopeRows, StoredRow};
use super::rule::decide;
use super::scope::{ChangedKey, InvariantScope, Scope};
use super::{RuleChanges, RuleDecl, RuleInput, Violation, Watch};
use crate::{EntityDecl, Error, WorthEntity};

/// A changed-row rule ([`RuleDecl::changes`]) whose decision each home
/// binds: `HomeBuilder::bind_changes::<Self>(..)`. Declare it with
/// `impl WorthRule for R { const RULE: RuleDecl = RuleDecl::bound_changes::<R>(); }`
/// and list it in the program's `rules`. A refusal's message reaches the
/// writer as written: name the rule's condition, never a neighbour's field
/// values.
// v2-guard: law-trait
pub trait WorthBoundChangeRule: 'static {
    /// The persisted rule name.
    const NAME: &'static str;
    /// The watched rows and relations; the first supplies the subject.
    const WATCH: &'static [Watch];
    /// The rows `RuleChanges::candidate` may read; none by default.
    const READS: &'static [EntityDecl] = &[];
}

/// A scoped invariant ([`crate::WorthInvariant`]) whose check each home
/// binds: `HomeBuilder::bind_invariant::<Self>(..)`. Declare it with
/// `impl WorthRule for I { const RULE: RuleDecl = RuleDecl::bound_invariant::<I>(); }`
/// and list it in the program's `rules`. A refusal's message reaches the
/// writer as written: name the rule's condition, never a neighbour's field
/// values.
// v2-guard: law-trait
pub trait WorthBoundInvariant: 'static {
    /// The persisted rule name.
    const NAME: &'static str;
    type Entity: WorthEntity;

    /// The relations the bound check reads along; none by default.
    const FOLLOWS: &'static [Follow<Self::Entity>] = &[];

    fn prepare_scope(changed: ChangedKey<'_, Self::Entity>) -> Scope<Self::Entity>;
}

type ChangesCheck = dyn Fn(&RuleChanges<'_>) -> Result<(), Violation> + Send + Sync;
type RowsCheck = dyn Fn(InvariantScope, &[StoredRow], Option<super::GateReads<'_>>) -> Result<(), Error>
    + Send
    + Sync;

#[derive(Clone)]
enum Decide {
    Changes(Arc<ChangesCheck>),
    Rows(Arc<RowsCheck>),
}

/// The closure one home decides a host-bound rule by, made for exactly
/// that rule's declaration.
#[derive(Clone)]
pub struct RuleBinding {
    made_for: RuleDecl,
    decide: Decide,
}

impl RuleBinding {
    /// Decides host-bound changed-row rule `R` by `check`.
    pub fn changes<R: WorthBoundChangeRule>(
        check: impl Fn(&RuleChanges<'_>) -> Result<(), Violation> + Send + Sync + 'static,
    ) -> Self {
        Self {
            made_for: RuleDecl::bound_changes::<R>(),
            decide: Decide::Changes(Arc::new(check)),
        }
    }

    /// Checks each scope of host-bound invariant `I` by `check`, over its
    /// rows admitted exactly as a declared invariant's are.
    pub fn invariant<I: WorthBoundInvariant>(
        check: impl Fn(&Scope<I::Entity>, ScopeRows<'_, I::Entity>) -> Result<(), Violation>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        let check = move |scope: InvariantScope,
                          rows: &[StoredRow],
                          reads: Option<super::GateReads<'_>>| {
            decide(I::NAME, I::FOLLOWS, (scope, rows, reads), &check)
        };
        Self {
            made_for: RuleDecl::bound_invariant::<I>(),
            decide: Decide::Rows(Arc::new(check)),
        }
    }

    /// The name of the rule it decides.
    pub fn name(&self) -> &'static str {
        self.made_for.name()
    }

    /// Whether this binding was made for `rule`: declared by the very same
    /// host-bound type, of the same kind over the same subject, with the
    /// same watches and reads or followed paths.
    fn made_for(&self, rule: &RuleDecl) -> bool {
        let made = &self.made_for;
        let same = match (made.input(), rule.input()) {
            (
                RuleInput::BoundChanges { watch, reads },
                RuleInput::BoundChanges {
                    watch: declared,
                    reads: read,
                },
            ) => watch == declared && reads == read,
            (RuleInput::BoundRows { .. }, RuleInput::BoundRows { .. }) => {
                made.follows() == rule.follows()
            }
            _ => false,
        };
        same && made.bound_by_same_type(rule) && made.subject() == rule.subject()
    }
}

impl fmt::Debug for RuleBinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("RuleBinding").field(&self.name()).finish()
    }
}

/// A declared rule with what decides it in one home: its own declared
/// check, or the closure the home bound to it.
#[derive(Clone)]
pub struct RuleCheck {
    rule: RuleDecl,
    bound: Option<Decide>,
}

pub(super) fn unbound(rule: &'static str) -> Error {
    Error::RuleBinding {
        rule,
        reason: "is host-bound and its home binds no closure to it",
    }
}

impl RuleDecl {
    /// The rule decided in one home: by its declared check when `binding`
    /// is `None`, by `binding` when the rule is host-bound. Refused unless
    /// a binding is given exactly when the rule is host-bound, and was made
    /// for this declaration.
    pub fn decided_by(self, binding: Option<RuleBinding>) -> Result<RuleCheck, Error> {
        let refuse = |reason| Error::RuleBinding {
            rule: self.name(),
            reason,
        };
        let bound = match self.input() {
            RuleInput::BoundChanges { .. } | RuleInput::BoundRows { .. } => true,
            RuleInput::Changes { .. } | RuleInput::Rows { .. } | RuleInput::Nonnegative { .. } => {
                false
            }
        };
        match (bound, binding) {
            (false, None) => Ok(RuleCheck {
                rule: self,
                bound: None,
            }),
            (false, Some(_)) => Err(refuse("decides by its declared check and takes no binding")),
            (true, None) => Err(unbound(self.name())),
            (true, Some(binding)) if binding.made_for(&self) => Ok(RuleCheck {
                rule: self,
                bound: Some(binding.decide),
            }),
            (true, Some(_)) => Err(refuse("is bound by a closure made for another declaration")),
        }
    }
}

impl RuleCheck {
    pub fn rule(&self) -> RuleDecl {
        self.rule
    }

    /// Checks the rows of one scope.
    pub fn check(
        &self,
        scope: InvariantScope,
        rows: &[StoredRow],
        reads: Option<super::GateReads<'_>>,
    ) -> Result<(), Error> {
        match &self.bound {
            Some(Decide::Rows(check)) => check(scope, rows, reads),
            Some(Decide::Changes(_)) | None => self.rule.check(scope, rows, reads),
        }
    }

    /// The closure the home bound to a changed-row rule.
    pub(super) fn bound_changes(&self) -> Option<&ChangesCheck> {
        match &self.bound {
            Some(Decide::Changes(check)) => Some(&**check),
            Some(Decide::Rows(_)) | None => None,
        }
    }
}
