//! Workspace gestures: a memory-only branch over the session's branch for
//! one interactive gesture (a drag, a resize). Its commits never sync the
//! media; adopting it lands every change on the parent as one durable
//! commit carrying its account; cancelling or dropping it discards them. One gesture
//! per branch at a time. Opening and adopting one need `Write` on the
//! parent itself and a parent that admits direct writes.

use crate::home::Core;
use crate::session::Session;
use crate::Error;
use std::sync::Arc;
use worth_authz::{Ability, BranchOperation};
use worth_home::{Receipt, ReplayActor};
use worth_id::BranchId;
use worth_query_decl::lowering::ProgramScope;
use worth_query_runtime::StoredGestureSlots as GestureSlots;
use worth_relational::Reader;

/// Own only the lifetime of the memory branch. Its reads and writes use Session.
pub(super) struct Gesture {
    core: Arc<Core>,
    parent: BranchId,
    gesture: BranchId,
    open: bool,
}

impl<P: worth_query_decl::WorthProgram> Session<P> {
    /// A session initially standing on a private memory branch. Dropping
    /// the owning session discards the branch unless it has been adopted.
    pub fn begin_gesture(&self) -> Result<Session<P>, Error> {
        let (parent, gesture) = self.inner.begin_gesture()?;
        let core = self.inner.core.clone();
        let owner = Gesture {
            core: core.clone(),
            parent,
            gesture,
            open: true,
        };
        let session = Session {
            inner: self.inner.part(),
            resources: self.resources.clone(),
            gesture: Some(owner),
            publication: None,
            program: std::marker::PhantomData,
        };
        session.settle(
            crate::home::Standing::claim(&core, gesture)?
                .ok_or(worth_relational::Error::UnknownBranch(gesture))?,
        )?;
        Ok(session)
    }
}

impl crate::session::SessionCore {
    fn begin_gesture(&self) -> Result<(BranchId, BranchId), Error> {
        let parent = self.current_branch()?;
        may_land(&self.core, parent, self.reader())?;
        let gesture = self
            .core
            .rel
            .begin_gesture(parent, Some(self.principal()))?;
        if let Ok(mut memo) = self.core.memo.lock() {
            memo.gestures.insert(
                gesture,
                GestureSlots {
                    parent,
                    offers: Default::default(),
                },
            );
        }
        Ok((parent, gesture))
    }
}

impl<P: ProgramScope> Session<P> {
    /// The parent of this session's temporary branch, if it owns one.
    pub fn parent(&self) -> Option<BranchId> {
        self.gesture.as_ref().map(|g| g.parent)
    }

    fn owned_gesture(&mut self) -> Result<&mut Gesture, Error> {
        let branch = self.current_branch()?;
        self.gesture
            .as_mut()
            .filter(|g| g.gesture == branch)
            .ok_or_else(|| worth_relational::Error::NotAGesture(branch).into())
    }

    /// Lands every gesture change on the parent as one durable commit,
    /// carrying an optional branch-readable summary in that same commit.
    pub fn adopt(mut self, summary: Option<&str>) -> Result<Receipt, Error>
    where
        P: worth_query_decl::WorthProgram,
    {
        let mut summary = Some(summary.unwrap_or_default().to_owned());
        let reader = self.reader();
        let actor = self.principal();
        let owner = self.owned_gesture()?;
        may_land(&owner.core, owner.parent, reader)?;
        let core = &owner.core;
        let readings = crate::read::capture_gesture(core, owner.gesture);
        let receipt = core.rel.adopt_gesture(
            owner.gesture,
            ReplayActor::Principal(reader),
            Some(&mut |tx| crate::write::note(core, tx, actor, summary.take())),
        )?;
        owner.open = false;
        if let Some(commit) = receipt.commit() {
            for reading in readings {
                // A cache miss cannot undo an already published adoption.
                drop(reading.promote(core, owner.parent, commit));
            }
        }
        Ok(receipt)
    }

    /// Discards every gesture change.
    pub fn cancel(mut self) -> Result<(), Error> {
        let owner = self.owned_gesture()?;
        owner.core.rel.cancel_gesture(owner.gesture)?;
        owner.open = false;
        Ok(())
    }
}

/// Refuses unless `actor` may land a gesture's changes on `parent`.
fn may_land(core: &Core, parent: BranchId, actor: Reader) -> Result<(), Error> {
    core.require_open()?;
    core.require(parent, actor, Ability::Commit)?;
    core.permits(parent, BranchOperation::DirectWrite)
}

impl Drop for Gesture {
    fn drop(&mut self) {
        if let Ok(mut memo) = self.core.memo.lock() {
            memo.gestures.remove(&self.gesture);
        }
        if self.open {
            // A drop cannot report; a gesture the home refuses to cancel
            // (it is sealed or closed) is memory-only and goes with it.
            drop(self.core.rel.cancel_gesture(self.gesture));
        }
    }
}
