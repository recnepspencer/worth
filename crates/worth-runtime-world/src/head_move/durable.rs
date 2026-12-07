//! A durable head move's plan entry rides in the World record's WAL member.
use super::{HeadMoveAdmission, WorldHeadMoveFate, WorldHeadMovePlan};
use crate::durability::{WorldDurableMediumBinding, WorldDurableMediumDenial};
use std::sync::{Arc, Mutex};
use worth_foundational::facade::WorldDurableJournal;

/// Implemented by World; called by the trusted Home adapter under the Home
/// journal writer. The entry commits with the lead World record or not at all.
pub trait WorldHeadMoveFollower: std::fmt::Debug + Send + Sync {
    fn entry(&self) -> Vec<u8>;
    /// Settled exactly once with the shared member's fate.
    fn settle(&self, fate: WorldHeadMoveFate);
}

/// Holds the medium's mandatory offer until the lead publication returns.
#[must_use]
pub struct HeadMoveFollowerScope(Option<Box<dyn FnOnce()>>);

impl HeadMoveFollowerScope {
    pub fn new(withdraw: impl FnOnce() + 'static) -> Self {
        Self(Some(Box::new(withdraw)))
    }
}

impl Drop for HeadMoveFollowerScope {
    fn drop(&mut self) {
        if let Some(withdraw) = self.0.take() {
            withdraw();
        }
    }
}

#[derive(Debug)]
struct PlanFollower {
    entry: Vec<u8>,
    plan: Mutex<Option<Box<dyn WorldHeadMovePlan>>>,
}

impl WorldHeadMoveFollower for PlanFollower {
    fn entry(&self) -> Vec<u8> {
        self.entry.clone()
    }

    fn settle(&self, fate: WorldHeadMoveFate) {
        let plan = self.plan.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(plan) = plan {
            plan.settle(fate);
        }
    }
}

impl Drop for PlanFollower {
    fn drop(&mut self) {
        // An offer withdrawn before its lead published had no effect.
        self.settle(WorldHeadMoveFate::ProvenNoEffect);
    }
}

impl HeadMoveAdmission {
    /// Offers the plan's entry as a mandatory follower of the next World
    /// record published on `journal` by this thread. From here on the
    /// member's fate, not this admission, settles the plan.
    pub(crate) fn offer_durable(
        &mut self,
        binding: &WorldDurableMediumBinding,
        journal: WorldDurableJournal,
    ) -> Result<Option<HeadMoveFollowerScope>, WorldDurableMediumDenial> {
        let Some(plan) = self.take_plan() else {
            return Ok(None);
        };
        let follower = Arc::new(PlanFollower {
            entry: plan.entry(),
            plan: Mutex::new(Some(plan)),
        });
        binding
            .scope_head_move_follower(journal, follower)
            .map(Some)
            .ok_or(WorldDurableMediumDenial::Unavailable)
    }

    /// The plan's entry and settlement for a member another follower frames.
    /// The planless witness stays with the caller.
    pub(crate) fn take_follower(&mut self) -> Option<Arc<dyn WorldHeadMoveFollower>> {
        let plan = self.take_plan()?;
        Some(Arc::new(PlanFollower {
            entry: plan.entry(),
            plan: Mutex::new(Some(plan)),
        }))
    }
}
