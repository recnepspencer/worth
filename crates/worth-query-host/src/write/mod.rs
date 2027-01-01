//! [`run_plan`] admits latest and reviewed actions for immediate execution
//! or staging. Each attempt applies the installed handler in one transaction.
//! The declaration bounds the writes at compile time. The spine checks the
//! program's invariants at sealing, and each landed commit carries its account.

mod account;
mod answer;
pub(crate) use answer::effect_fence;
pub use answer::{Asked, SuppliedQuestion};
mod act;
mod action;
mod batch;
pub use batch::Batch;
mod confine;
mod draft;
mod tx;
pub use tx::{RowCursor, Tx};
mod edges;
mod effect;
mod installed;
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
mod record;
mod relations;
mod rows;
pub use rows::Settable;
mod secret;
mod standing;
mod stored;

use std::{
    collections::BTreeSet,
    sync::{Arc, OnceLock},
};
use worth_home::Receipt;
use worth_id::EntityId;
use worth_query_decl::lowering::{ActionDecl, ProgramScope};

pub(crate) use account::note;
pub(crate) use act::{act, run_plan, Preparation};
pub(crate) use action::{sends_effects, ActionRun, DraftAuthority};
pub use draft::Draft;
pub(crate) use draft::DraftCore;
pub use installed::{
    EphemeralAction, InstalledAction, InstalledTransition, PreparedAction, ScheduledAction,
};
pub use keyed::{Delivery, IdempotencyKey, ReplayReceipt};
pub use ordered::{EditStage, EditView};
use ordered::{EditStageCore, EditViewCore};
pub use outcome::Refused;
pub(crate) use outcome::Repeat;
mod plan;
pub(crate) use plan::Request;
pub use plan::{Plan, QueryCondition, RetryPolicy};
pub(crate) use preview::stage;
pub use preview::{Proposal, ProposedWorld, World, WorldDiff};
pub(crate) use secret::secret_binding;

use crate::{home::Core, Error};

/// One recorded row or slot write, crediting the action (or `None` for a
/// program transition) that performed it.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct SlotWrite {
    verb: worth_query_decl::lowering::EditVerb,
    pub(super) row: &'static str,
    pub(super) slot: Option<usize>,
    pub(super) writer: Option<&'static str>,
    pub(super) born: bool,
    pub(super) matches_initial: bool,
}

/// What one attempt of an action wrote, for its confinement and account.
#[derive(Default)]
pub(crate) struct WriteLog {
    fields: FieldLog,
    /// How many home rows the attempt wrote, minting each new one apart.
    homes: usize,
    pub(crate) summary: Option<String>,
    /// Whether the attempt runs an action declaring an external effect.
    effects_admitted: bool,
    /// The root's evidence limits every descendant, even across ordinary subactions.
    preparation_allowed: bool,
    /// Set when any composed subaction returned `Err`; prevents committing
    /// partial writes even if the caller caught the refusal.
    poisoned: bool,
}

/// The only action evidence that setting fields can add. A batch collects
/// just its additions and hands them to the action after success.
#[derive(Default)]
struct FieldLog {
    created: BTreeSet<EntityId>,
    birth_order: Option<Vec<EntityId>>,
    /// Each formula field the attempt wrote: its writer knows its source,
    /// whatever it may read of the row.
    formulas: BTreeSet<(EntityId, usize)>,
    /// Actual layout, slot, crediting action, and birth flag targeted,
    /// including no-ops. A structural operation needs the whole row even when
    /// only one value changes.
    wrote: BTreeSet<SlotWrite>,
}

impl FieldLog {
    fn born(&mut self, entity: EntityId) {
        self.created.insert(entity);
        if let Some(ids) = &mut self.birth_order {
            ids.push(entity);
        }
    }
    fn attempts(&self) -> impl Iterator<Item = &SlotWrite> {
        self.wrote.iter()
    }
}
impl WriteLog {
    fn wrote(&mut self, name: &'static str, writer: Option<&'static str>) {
        self.fields.wrote.insert(SlotWrite {
            verb: worth_query_decl::lowering::EditVerb::Other,
            row: name,
            slot: None,
            writer,
            born: false,
            matches_initial: false,
        });
    }
}

/// Runs `write` in `tx` as action `decl` (none for a program transition): every front-door
/// commit's body. The writes send effects only when the action's posture is external, and touch
/// only what it declares; the spine decides the program's invariants when the commit seals.
pub(crate) fn write_in<P: ProgramScope, A, R, E: From<Error>>(
    core: &Arc<Core>,
    (tx, view): (&mut worth_relational::Tx, &worth_relational::ReadView),
    decl: Option<&ActionDecl>,
    resources: &P::Resources,
    write: impl FnOnce(&mut Draft<'_, P, A>) -> Result<R, E>,
) -> Result<(R, WriteLog), E> {
    let mut log = WriteLog {
        effects_admitted: decl.is_some_and(action::sends_effects),
        preparation_allowed: decl.is_some_and(act::allows_preparation),
        ..WriteLog::default()
    };
    let active = decl.map(ActionDecl::name);
    let answer = write(&mut Draft::new(
        tx,
        core,
        view,
        &mut log,
        active,
        resources.clone(),
    ))?;
    if log.poisoned {
        return Err(Error::unsupported(
            active.unwrap_or("transition"),
            "a failed subaction poisoned this transaction; its writes cannot commit",
        )
        .into());
    }
    if let Some(decl) = decl {
        confine::confine(core, decl, &log)?;
    }
    Ok((answer, log))
}

#[derive(Default)]
pub(crate) struct DeliverySlot {
    pub(crate) published: OnceLock<Receipt>,
    pub(crate) first: OnceLock<Delivery>,
}

pub(crate) fn record_delivery<R>(
    slot: Option<&DeliverySlot>,
    (made, delivery): (R, Option<Delivery>),
) -> (R, Option<Delivery>) {
    if let Some(Delivery::Published(receipt)) = &delivery {
        if !receipt.changed() {
            return (made, None);
        }
        if let Some(slot) = slot {
            slot.published.get_or_init(|| receipt.clone());
        }
    }
    if let (Some(slot), Some(value)) = (slot, &delivery) {
        slot.first.get_or_init(|| value.clone());
    }
    (made, delivery)
}
