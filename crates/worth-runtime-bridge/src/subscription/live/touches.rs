//! Bridge's live interpretation of the native publication coordinates.
use std::collections::BTreeSet;

use worth_relational::facade::{
    history::{BranchId, CommitId},
    identity::{EntityId, KindId},
    publication::{
        CommitTouchEntities, CommitTouchInterest, CommitTouchWindow, PatchStreamPosition,
        RelationMembership, TouchedCommit, TouchedCommits,
    },
    storage::{
        RelationalStorageSubject, RelationalStorageUnavailable, RelationalStorageUnavailableCause,
    },
    transactions::RelationalExecutionDenialCause,
};

use super::{
    BridgeLiveDeliveryCause, BridgeLiveSubscription, BridgeLiveSubscriptionConsumer,
    BridgeLiveSubscriptionOptions, BridgeLiveSubscriptionWake,
};
use crate::facade::RuntimeBridge;

/// Maximum distance in canonical publication positions for live catch-up.
pub const BRIDGE_LIVE_TOUCH_WINDOW_CAPACITY: usize = 1024;

/// Select all commits authored on the branch, or only matching native touches.
#[derive(Clone, Copy)]
pub enum BridgeLiveTouchScope<'a> {
    WholeBranch,
    Scoped(CommitTouchInterest<'a>),
}

impl<'a> BridgeLiveTouchScope<'a> {
    pub(super) fn native(self) -> CommitTouchInterest<'a> {
        match self {
            Self::WholeBranch => CommitTouchInterest::EveryCommit(CommitTouchEntities::Slice(&[])),
            Self::Scoped(interest) => interest,
        }
    }
}

pub(super) enum RetainedTouchScope {
    WholeBranch,
    Entities(BTreeSet<EntityId>),
    RelationMembership(RelationMembership),
    EntityKind(KindId),
    EntityAspect(EntityId, worth_foundational::facade::AspectKey),
}

impl RetainedTouchScope {
    pub(super) fn new(scope: BridgeLiveTouchScope<'_>) -> Self {
        match scope.native() {
            CommitTouchInterest::EveryCommit(_) => Self::WholeBranch,
            CommitTouchInterest::Entities(CommitTouchEntities::Set(entities)) => {
                Self::Entities(entities.clone())
            }
            CommitTouchInterest::Entities(CommitTouchEntities::Slice(entities)) => {
                Self::Entities(entities.iter().copied().collect())
            }
            CommitTouchInterest::RelationMembership(membership) => {
                Self::RelationMembership(membership)
            }
            CommitTouchInterest::EntityKind(kind) => Self::EntityKind(kind),
            CommitTouchInterest::EntityAspect(entity, aspect) => {
                Self::EntityAspect(entity, aspect.clone())
            }
        }
    }

    pub(super) fn native(&self) -> CommitTouchInterest<'_> {
        match self {
            Self::WholeBranch => BridgeLiveTouchScope::WholeBranch.native(),
            Self::Entities(entities) => {
                CommitTouchInterest::Entities(CommitTouchEntities::Set(entities))
            }
            Self::RelationMembership(membership) => {
                CommitTouchInterest::RelationMembership(*membership)
            }
            Self::EntityKind(kind) => CommitTouchInterest::EntityKind(*kind),
            Self::EntityAspect(entity, aspect) => {
                CommitTouchInterest::EntityAspect(*entity, aspect)
            }
        }
    }
}

#[derive(Debug)]
pub enum BridgeLiveTouchDenial {
    RelationalSourceUnavailable,
    UnknownCommit,
    CheckpointUnavailable,
    EmptyDeliveryWindow,
    Native(RelationalExecutionDenialCause),
}

pub struct BridgeScopedTouchObservation {
    pub branch: BranchId,
    pub from_position: Option<PatchStreamPosition>,
    pub through_position: Option<PatchStreamPosition>,
    pub window_gap: bool,
    matched_commits: Option<TouchedCommits>,
}

impl BridgeScopedTouchObservation {
    pub fn matched_commits(&self) -> &[TouchedCommit] {
        self.matched_commits
            .as_ref()
            .map_or(&[], TouchedCommits::commits)
    }

    pub fn work_remaining(&self) -> bool {
        self.matched_commits
            .as_ref()
            .is_some_and(|batch| batch.work_remaining)
    }

    pub fn caught_up_to_latest(&self) -> bool {
        self.matched_commits
            .as_ref()
            .is_some_and(|batch| batch.caught_up_to_latest)
    }
}

pub struct BridgeScopedTouchRequest<'a> {
    pub branch: &'a BranchId,
    pub after: Option<PatchStreamPosition>,
    pub through: Option<PatchStreamPosition>,
    pub maximum_commits: usize,
    pub scope: BridgeLiveTouchScope<'a>,
}

pub struct BridgeScopedPublicationRequest<'a> {
    pub branch: &'a BranchId,
    pub after: Option<PatchStreamPosition>,
    pub scope: BridgeLiveTouchScope<'a>,
    pub delivery: BridgeLiveSubscriptionOptions,
    pub wake: Option<std::sync::Arc<BridgeLiveSubscriptionWake>>,
}

pub struct BridgeScopedPublicationSubscription {
    _registration: BridgeLiveSubscription,
    consumer: BridgeLiveSubscriptionConsumer,
}

impl BridgeScopedPublicationSubscription {
    pub(super) fn new(
        registration: BridgeLiveSubscription,
        consumer: BridgeLiveSubscriptionConsumer,
    ) -> Self {
        Self {
            _registration: registration,
            consumer,
        }
    }

    pub fn consumer(&self) -> &BridgeLiveSubscriptionConsumer<BridgeLiveDeliveryCause> {
        &self.consumer
    }
}

impl RuntimeBridge {
    pub fn latest_touch_position(
        &self,
    ) -> Result<Option<PatchStreamPosition>, BridgeLiveTouchDenial> {
        Ok(self
            .relational_source()
            .ok_or(BridgeLiveTouchDenial::RelationalSourceUnavailable)?
            .with_commit_touches(|feed| feed.latest_position()))
    }

    pub fn touch_position_of(
        &self,
        commit: CommitId,
    ) -> Result<PatchStreamPosition, BridgeLiveTouchDenial> {
        self.relational_source()
            .ok_or(BridgeLiveTouchDenial::RelationalSourceUnavailable)?
            .with_commit_touches(|feed| feed.position_of(commit))
            .ok_or(BridgeLiveTouchDenial::UnknownCommit)
    }

    pub fn observe_scoped_touches_after(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        window: BridgeScopedTouchRequest<'_>,
    ) -> Result<BridgeScopedTouchObservation, BridgeLiveTouchDenial> {
        self.relational_source()
            .ok_or(BridgeLiveTouchDenial::RelationalSourceUnavailable)?
            .with_commit_touches(|feed| observe(feed, execution, window))
    }

    pub fn subscribe_scoped_publications(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        mut request: BridgeScopedPublicationRequest<'_>,
    ) -> Result<BridgeScopedPublicationSubscription, BridgeLiveTouchDenial> {
        let wake = request.wake.take();
        let subscription = self
            .relational_source()
            .ok_or(BridgeLiveTouchDenial::RelationalSourceUnavailable)?
            .with_commit_touches(|feed| {
                self.live_subscriptions
                    .attach_touch_feed(&feed, self.signal_runtime_custody.scoped_recipes());
                self.live_subscriptions.subscribe_scoped(
                    self.signal_runtime_key,
                    feed,
                    execution,
                    request,
                )
            })?;
        if let Some(wake) = wake {
            subscription.consumer.bind_wake(wake);
        }
        Ok(subscription)
    }
}

pub(super) fn observe(
    feed: worth_relational::facade::publication::CommitTouchFeed<'_>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    window: BridgeScopedTouchRequest<'_>,
) -> Result<BridgeScopedTouchObservation, BridgeLiveTouchDenial> {
    execution
        .consult()
        .map_err(|cause| BridgeLiveTouchDenial::Native(cause.into()))?;
    let branch = window.branch;
    let tip = feed.latest_position();
    let floor = tip.map_or(0, |pos| {
        pos.0
            .saturating_sub(BRIDGE_LIVE_TOUCH_WINDOW_CAPACITY as u64)
    });
    let selected = feed
        .selected_latest(Some(branch))
        .map_err(BridgeLiveTouchDenial::Native)?;
    let through = window
        .through
        .map_or(selected, |ceiling| selected.min(Some(ceiling)));
    let matched_commits = if live_window_gap(window.after, through, floor) {
        None
    } else {
        match feed.touched_commits_after(
            execution,
            CommitTouchWindow {
                branch: Some(branch),
                after: window.after,
                through,
                maximum_commits: window.maximum_commits,
                interest: window.scope.native(),
            },
        ) {
            Ok(batch) => Some(batch),
            Err(RelationalExecutionDenialCause::StorageUnavailable(
                RelationalStorageUnavailable {
                    subject: RelationalStorageSubject::Envelope(_),
                    cause: RelationalStorageUnavailableCause::MissingMember,
                },
            )) => None,
            Err(cause) => return Err(BridgeLiveTouchDenial::Native(cause)),
        }
    };
    Ok(BridgeScopedTouchObservation {
        branch: branch.clone(),
        from_position: window.after,
        through_position: matched_commits
            .as_ref()
            .map_or(through, |batch| batch.next_cursor),
        window_gap: matched_commits.is_none(),
        matched_commits,
    })
}

fn live_window_gap(
    after: Option<PatchStreamPosition>,
    through: Option<PatchStreamPosition>,
    floor: u64,
) -> bool {
    let after = after.map_or(0, |position| position.0);
    let through = through.map_or(0, |position| position.0);
    after < floor && after < through
}
