//! Writes: one door, [`Session::act`](crate::Session::act). Each call runs
//! a declared action's typed writes through one relational transaction;
//! the action's declaration bounds what it may write at compile time, the
//! spine decides the program's invariants as it seals the commit, and
//! each landed commit carries its own account.

mod account;
mod act;
mod action;
mod draft;
mod edges;
mod effect;
mod keyed;
mod leases;
mod naming;
mod neighborhood;
mod observed;
mod ordered;
mod outcome;
mod preconditions;
mod reads;
mod record;
mod relations;
mod rows;
mod secret;
mod transition;

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_id::EntityId;
use worth_query_decl::ActionDecl;
use worth_relational::{Reader, Tx};

pub(crate) use account::{note, settle_movement};
pub(crate) use act::act;
pub use action::action_intent;
pub use draft::Draft;
pub(crate) use effect::{action_id, schedulable};
pub use keyed::RunKey;
pub use ordered::{EditStage, EditView};
pub use outcome::{Acted, Committed, Run};
pub(crate) use secret::secret_binding;
pub use secret::SecretSlot;
pub use transition::Transition;

use crate::home::Core;
use crate::Error;

/// Whom a write by `actor` is authorized for: its principal, bound to no
/// purpose. A purpose narrows what a session reads, never what it may
/// write: an allow grant bound to a purpose opens no write, and a deny
/// binds every write alike.
pub(crate) fn writer(actor: Reader) -> Reader {
    Reader::new(actor.principal())
}

/// What one attempt of an action wrote, for its confinement and account.
#[derive(Default)]
pub(crate) struct WriteLog {
    fields: FieldLog,
    /// How many home rows the attempt wrote, minting each new one apart.
    homes: usize,
    summary: Option<String>,
    disclosure: ActionReads,
    /// Whether the attempt runs an action declaring an external effect.
    effects_admitted: bool,
}

/// Explicit reads to recheck only if the action changed its own relation epoch.
#[derive(Default)]
struct ActionReads {
    rows: std::collections::BTreeMap<EntityId, BTreeSet<worth_id::SchemaAspectId>>,
    needs_epoch: bool,
}

/// The only action evidence that setting fields can add. A batch collects
/// just its additions and hands them to the action after success.
#[derive(Default)]
struct FieldLog {
    created: BTreeSet<EntityId>,
    /// Each formula field the attempt wrote: its writer knows its source,
    /// whatever it may read of the row.
    formulas: BTreeSet<(EntityId, usize)>,
    /// Actual layout and slot targeted, including no-ops. A structural
    /// operation needs the whole row even when only one value changes.
    wrote: BTreeSet<(&'static str, Option<usize>)>,
}

impl WriteLog {
    fn wrote(&mut self, name: &'static str) {
        self.fields.wrote.insert((name, None));
    }
}

/// Runs `write` in `tx` as action `decl` (none for a program transition):
/// every front-door commit's body. The writes send effects only when the
/// action's posture is external, and touch only what it declares; the
/// spine decides the program's invariants when the commit seals. Answers
/// the summary the writes gave their commit; a refusal `write` raises is
/// answered as it raised it, and the transaction is dropped uncommitted.
pub(crate) fn write_in<P, A, R, E: From<Error>>(
    core: &Arc<Core>,
    tx: &mut Tx,
    decl: Option<&ActionDecl>,
    write: impl FnOnce(&mut Draft<'_, P, A>) -> Result<R, E>,
) -> Result<(R, WriteLog), E> {
    let mut log = WriteLog {
        effects_admitted: decl.is_some_and(action::sends_effects),
        ..WriteLog::default()
    };
    let answer = {
        // Visibility is judged at the head the transaction writes onto,
        // on the very root it began on: the write door opens no second
        // snapshot a commit landing in between could move.
        let view = tx.view().map_err(Error::from)?;
        write(&mut Draft::new(tx, core, &view, &mut log))?
    };
    if let Some(decl) = decl {
        action::confine(decl, &log)?;
    }
    Ok((answer, log))
}
