//! Workspace gestures: a memory-only branch over the session's branch for
//! one interactive gesture (a drag, a resize). Its commits never sync the
//! media; adopting it lands every change on the parent as one durable
//! commit carrying its account; cancelling or dropping it discards them. One gesture
//! per branch at a time. Opening and adopting one need `Write` on the
//! parent itself and a parent that admits direct writes.

use std::marker::PhantomData;
use std::sync::Arc;

use worth_authz::{Ability, BranchOperation};
use worth_id::{BranchId, EntityId};
use worth_relational::Receipt;

use crate::diagnostics::TransactionKind;
use crate::home::Core;
use crate::lifecycle::FrontDoorOp;
use crate::read::{PinnedSnapshot, ReadAccess};
use crate::session::Session;
use crate::write::Batch;
use crate::Error;

/// One open gesture.
pub struct WorkspaceGesture<P> {
    core: Arc<Core>,
    parent: BranchId,
    gesture: BranchId,
    principal: EntityId,
    open: bool,
    program: PhantomData<fn() -> P>,
}

impl<P> Session<P> {
    /// Opens a gesture over the session's branch.
    pub fn begin_gesture(&self) -> Result<WorkspaceGesture<P>, Error> {
        let parent = self.branch()?;
        may_land(&self.core, parent, self.principal())?;
        let gesture = self.core.rel.begin_gesture(parent)?;
        Ok(WorkspaceGesture {
            core: self.core.clone(),
            parent,
            gesture,
            principal: self.principal(),
            open: true,
            program: PhantomData,
        })
    }
}

impl<P> WorkspaceGesture<P> {
    /// The memory-only branch the gesture commits on.
    pub fn branch(&self) -> BranchId {
        self.gesture
    }

    pub fn parent(&self) -> BranchId {
        self.parent
    }

    /// A batch on the gesture: committed in memory, never synced.
    pub fn batch(&self) -> Batch<'_, P> {
        Batch::new(&self.core, self.gesture, self.principal)
    }

    /// Lands every gesture change on the parent as one durable commit,
    /// carrying its account in that same commit.
    pub fn adopt(mut self) -> Result<Receipt, Error> {
        may_land(&self.core, self.parent, self.principal)?;
        let actor = (TransactionKind::GestureAdopt, self.principal);
        let core = &self.core;
        let mut refusal = None;
        let receipt = core
            .rel
            .adopt_gesture(
                self.gesture,
                Some(&mut |tx| crate::write::settle_movement(core, tx, actor.1, &mut refusal)),
            )
            .map_err(|refused| refusal.take().unwrap_or(refused.into()))?;
        self.open = false;
        core.announce(actor, self.parent, &receipt)?;
        Ok(receipt)
    }

    /// Discards every gesture change.
    pub fn cancel(mut self) -> Result<(), Error> {
        self.open = false;
        self.core.rel.cancel_gesture(self.gesture)?;
        Ok(())
    }
}

/// Refuses unless `principal` may land a gesture's changes on `parent`.
fn may_land(core: &Core, parent: BranchId, principal: EntityId) -> Result<(), Error> {
    core.admit(FrontDoorOp::Gesture)?;
    core.require(parent, principal, Ability::Commit)?;
    core.permits(parent, BranchOperation::DirectWrite)
}

impl<P> ReadAccess<P> for WorkspaceGesture<P> {
    fn pin(&self) -> Result<PinnedSnapshot<P>, Error> {
        PinnedSnapshot::head(&self.core, self.gesture, self.principal)
    }
}

impl<P> Drop for WorkspaceGesture<P> {
    fn drop(&mut self) {
        if self.open {
            // A drop cannot report; a gesture the home refuses to cancel
            // (it is sealed or closed) is memory-only and goes with it.
            drop(self.core.rel.cancel_gesture(self.gesture));
        }
    }
}
