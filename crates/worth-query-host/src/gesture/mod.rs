//! Workspace gestures: a memory-only branch over the session's branch for
//! one interactive gesture (a drag, a resize). Its commits never sync the
//! media; adopting it lands every change on the parent as one durable
//! commit; cancelling or dropping it discards them. One gesture per
//! branch at a time.

use std::marker::PhantomData;
use std::sync::Arc;

use worth_id::{BranchId, EntityId};
use worth_relational::Receipt;

use crate::diagnostics::{TransactionEvent, TransactionKind};
use crate::home::Core;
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
        self.core.admit()?;
        let parent = self.branch()?;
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

    /// Lands every gesture change on the parent as one durable commit.
    pub fn adopt(mut self) -> Result<Receipt, Error> {
        let receipt = self.core.rel.adopt_gesture(self.gesture)?;
        self.open = false;
        let event = TransactionEvent {
            kind: TransactionKind::GestureAdopt,
            branch: self.parent,
            commit: receipt.commit(),
            actor: Some(self.principal),
            lsn: receipt.lsn(),
        };
        self.core.transactions.lock()?.publish(event);
        Ok(receipt)
    }

    /// Discards every gesture change.
    pub fn cancel(mut self) -> Result<(), Error> {
        self.open = false;
        self.core.rel.cancel_gesture(self.gesture)?;
        Ok(())
    }
}

impl<P> ReadAccess<P> for WorkspaceGesture<P> {
    fn pin(&self) -> Result<PinnedSnapshot<P>, Error> {
        PinnedSnapshot::head(&self.core, self.gesture, self.principal)
    }
}

impl<P> Drop for WorkspaceGesture<P> {
    fn drop(&mut self) {
        if self.open {
            let _ = self.core.rel.cancel_gesture(self.gesture);
        }
    }
}
