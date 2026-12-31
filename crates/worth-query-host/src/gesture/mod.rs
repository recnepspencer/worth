//! Workspace gestures: a memory-only branch over the session's branch for
//! one interactive gesture (a drag, a resize). Its commits never sync the
//! media; adopting it lands every change on the parent as one durable
//! commit carrying its account; cancelling or dropping it discards them. One gesture
//! per branch at a time. Opening and adopting one need `Write` on the
//! parent itself and a parent that admits direct writes.

use std::marker::PhantomData;
use std::sync::Arc;

use worth_authz::{Ability, BranchOperation};
use worth_home::{Receipt, ReplayActor};
use worth_id::{BranchId, EntityId};
use worth_query_decl::lowering::{Action, Declares, WorthAction};
use worth_relational::Reader;

use crate::home::Core;
use crate::memo::stored::GestureSlots;
use crate::read::PinnedSnapshot;
use crate::session::Session;
use crate::write::{Acted, Draft, Run};
use crate::Error;

/// One open gesture.
pub struct WorkspaceGesture<P> {
    core: Arc<Core>,
    parent: BranchId,
    gesture: BranchId,
    actor: Reader,
    open: bool,
    program: PhantomData<fn() -> P>,
}

impl<P: worth_query_decl::WorthProgram> Session<P> {
    /// Opens a gesture over the session's branch.
    #[inline]
    pub fn begin_gesture(&self) -> Result<WorkspaceGesture<P>, Error> {
        let (parent, gesture) = self.inner.begin_gesture()?;
        Ok(WorkspaceGesture {
            core: self.inner.core.clone(),
            parent,
            gesture,
            actor: self.reader(),
            open: true,
            program: PhantomData,
        })
    }
}

impl crate::session::SessionCore {
    fn begin_gesture(&self) -> Result<(BranchId, BranchId), Error> {
        let parent = self.branch()?;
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

impl<P> WorkspaceGesture<P> {
    /// The memory-only branch the gesture commits on.
    pub fn branch(&self) -> BranchId {
        self.gesture
    }

    pub fn parent(&self) -> BranchId {
        self.parent
    }

    /// Pins the gesture's head as its principal observes it.
    pub fn pin(&self) -> Result<PinnedSnapshot<P>, Error> {
        PinnedSnapshot::head(&self.core, self.gesture, self.actor)
    }

    /// The principal the gesture writes as.
    pub fn principal(&self) -> EntityId {
        self.actor.principal()
    }

    /// Runs declared action `A` on the gesture as
    /// [`Session::act`] does on the session's branch: committed in memory,
    /// never synced.
    pub fn act<
        A: WorthAction<Basis = worth_query_decl::lowering::Latest>
            + worth_query_decl::lowering::WorthRow,
        R,
    >(
        &self,
        run: Run<'_, A>,
        mut write: impl FnMut(&mut Draft<'_, P, A>, &A) -> Result<R, Error>,
    ) -> Result<Acted<R>, Error>
    where
        P: Declares<Action, A>,
    {
        let target = (self.gesture, self.actor);
        let request = run.resolve(self.gesture)?;
        let claim = (request.subject, request.proof, None);
        crate::write::act(
            &self.core,
            target,
            claim,
            request.approved,
            request.repeat,
            &mut |draft| write(draft, &request.input),
            None,
        )
    }

    /// Lands every gesture change on the parent as one durable commit,
    /// carrying its account in that same commit.
    pub fn adopt(self) -> Result<Receipt, Error>
    where
        P: worth_query_decl::WorthProgram,
    {
        self.adopt_with_summary(String::new())
    }

    /// Adopt with a summary visible to every branch reader, even when
    /// the changed rows are hidden. Keep private row contents out of it.
    pub fn adopt_with_summary(mut self, summary: impl Into<String>) -> Result<Receipt, Error>
    where
        P: worth_query_decl::WorthProgram,
    {
        let mut summary = Some(summary.into());
        may_land(&self.core, self.parent, self.actor)?;
        let actor = self.actor.principal();
        let core = &self.core;
        let readings = GestureSlots::capture(core, self.gesture);
        let receipt = core.rel.adopt_gesture(
            self.gesture,
            ReplayActor::Principal(self.actor),
            Some(&mut |tx| crate::write::note(core, tx, actor, summary.take())),
        )?;
        self.open = false;
        if let Some(commit) = receipt.commit() {
            for reading in readings {
                // A cache miss cannot undo an already published adoption.
                drop(reading.promote(core, self.parent, commit));
            }
        }
        Ok(receipt)
    }

    /// Discards every gesture change.
    pub fn cancel(mut self) -> Result<(), Error> {
        self.open = false;
        self.core.rel.cancel_gesture(self.gesture)?;
        Ok(())
    }
}

/// Refuses unless `actor` may land a gesture's changes on `parent`.
fn may_land(core: &Core, parent: BranchId, actor: Reader) -> Result<(), Error> {
    core.require_open()?;
    core.require(parent, actor, Ability::Commit)?;
    core.permits(parent, BranchOperation::DirectWrite)
}

impl<P> Drop for WorkspaceGesture<P> {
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
