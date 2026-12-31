//! [`Session::act`](crate::Session::act) and [`Session::act_reviewed`](crate::Session::act_reviewed)
//! share one write path. Each call runs a declared action's
//! typed writes through one relational transaction; the action's declaration bounds what it may
//! write at compile time, the spine decides the program's invariants as it seals the commit, and
//! each landed commit carries its own account.

mod account;
mod answer;
pub use answer::{Asked, Supplying};
mod act;
mod action;
mod draft;
mod edges;
mod effect;
mod keyed;
mod leases;
mod naming;
mod neighborhood;
mod nonce;
mod observed;
mod ordered;
mod outcome;
mod preconditions;
mod preview;
mod reads;
pub use reads::SignedTotal;
mod record;
pub use record::PlatformRecordGrant;
mod relations;
mod rows;
mod secret;
mod standing;
mod stored;
mod transition;

use std::{collections::BTreeSet, sync::Arc};
use worth_id::EntityId;
use worth_query_decl::lowering::ActionDecl;
use worth_relational::Tx;

pub(crate) use account::note;
pub(crate) use act::{act, publish_preview};
pub use action::action_intent;
pub(crate) use action::{sends_effects, ActionRun};
pub use draft::Draft;
pub(crate) use draft::DraftCore;
pub(crate) use effect::{action_id, schedulable};
pub use keyed::RunKey;
pub use ordered::{EditStage, EditView};
use ordered::{EditStageCore, EditViewCore};
pub(crate) use outcome::Repeat;
pub use outcome::{Acted, Committed};
mod run;
pub(crate) use preview::{prepare_preview, preview};
pub use preview::{PreparedPreview, StagedPreview};
pub use rows::EffectField;
pub(crate) use run::Request;
pub use run::{ActionPlan, Run};
pub(crate) use secret::secret_binding;

pub use transition::Transition;

use crate::{home::Core, Error};

/// What one attempt of an action wrote, for its confinement and account.
#[derive(Default)]
pub(crate) struct WriteLog {
    fields: FieldLog,
    /// How many home rows the attempt wrote, minting each new one apart.
    homes: usize,
    pub(crate) summary: Option<String>,
    /// Whether the attempt runs an action declaring an external effect.
    effects_admitted: bool,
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

/// Runs `write` in `tx` as action `decl` (none for a program transition): every front-door
/// commit's body. The writes send effects only when the action's posture is external, and touch
/// only what it declares; the spine decides the program's invariants when the commit seals.
/// Answers the summary the writes gave their commit; a refusal `write` raises is answered as it
/// raised it, and the transaction is dropped uncommitted. Visibility is judged through `view`,
/// the transaction's own view of the head it writes onto ([`Tx::view`]), on the very root it
/// began on: the write door opens no second snapshot a commit landing in between could move, and
/// the caller releases what the writes disclosed through it.
pub(crate) fn write_in<P, A, R, E: From<Error>>(
    core: &Arc<Core>,
    (tx, view): (&mut Tx, &worth_relational::ReadView),
    decl: Option<&ActionDecl>,
    write: impl FnOnce(&mut Draft<'_, P, A>) -> Result<R, E>,
) -> Result<(R, WriteLog), E> {
    let mut log = WriteLog {
        effects_admitted: decl.is_some_and(action::sends_effects),
        ..WriteLog::default()
    };
    let answer = write(&mut Draft::new(tx, core, view, &mut log))?;
    if let Some(decl) = decl {
        action::confine(decl, &log)?;
    }
    Ok((answer, log))
}
