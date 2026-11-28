use std::sync::Arc;

use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    history::BranchId,
    publication::{CommitTouchFeed, CommitTouchPublication, PatchStreamPosition},
};

use super::super::touches::{observe, RetainedTouchScope};
use super::super::{
    BridgeLiveTouchDenial, BridgeScopedPublicationRequest, BridgeScopedPublicationSubscription,
    BridgeScopedTouchRequest, DeliveryCoalescing, BRIDGE_LIVE_TOUCH_WINDOW_CAPACITY,
};
use super::{
    BridgeLiveDeliveryCause, BridgeLiveSubscription, BridgeLiveSubscriptionEngine, DeliveryWindow,
    Registration,
};

pub(super) type TouchListener = dyn Fn(CommitTouchPublication<'_>) + Send + Sync;

pub(super) struct TouchRegistration {
    branch: BranchId,
    scope: RetainedTouchScope,
    replayed_through: Option<PatchStreamPosition>,
}

impl BridgeLiveSubscriptionEngine {
    pub(crate) fn attach_touch_feed(
        self: &Arc<Self>,
        feed: &CommitTouchFeed<'_>,
        recipes: &Arc<crate::correspondence::ScopedRecipeRegistry>,
    ) {
        self.touch_listener.get_or_init(|| {
            let weak = Arc::downgrade(self);
            let recipes = Arc::downgrade(recipes);
            let listener: Arc<TouchListener> = Arc::new(move |publication| {
                if let Some(recipes) = recipes.upgrade() {
                    recipes.publish(publication);
                }
                if let Some(engine) = weak.upgrade() {
                    engine.publish_touch(publication);
                }
            });
            feed.listen(&listener);
            listener
        });
    }

    pub(crate) fn subscribe_scoped(
        self: &Arc<Self>,
        owner: u64,
        feed: CommitTouchFeed<'_>,
        execution: &ExecutionRequest<'_, '_>,
        request: BridgeScopedPublicationRequest<'_>,
    ) -> Result<BridgeScopedPublicationSubscription, BridgeLiveTouchDenial> {
        if request.delivery.coalescing == DeliveryCoalescing::BoundedBatch(0) {
            return Err(BridgeLiveTouchDenial::EmptyDeliveryWindow);
        }
        let id = self.allocate_id();
        let window = Arc::new(DeliveryWindow::new((owner, id), request.delivery));
        let consumer = window.add_consumer(None).expect("new delivery window");
        let mut registry = self.registry();
        let replayed_through = feed.latest_position();
        let observation = observe(
            feed,
            execution,
            BridgeScopedTouchRequest {
                branch: request.branch,
                after: request.after,
                through: Some(replayed_through.unwrap_or(PatchStreamPosition(0))),
                maximum_commits: BRIDGE_LIVE_TOUCH_WINDOW_CAPACITY,
                scope: request.scope,
            },
        )?;
        let registration = BridgeLiveSubscription {
            engine: Arc::downgrade(self),
            window: Arc::downgrade(&window),
            id,
        };
        if observation.window_gap {
            window.publish(
                BridgeLiveDeliveryCause::RefreshRequired {
                    through: replayed_through,
                },
                None,
            );
            // A refresh outcome is terminal for this starting cursor.
            registry.registrations.insert(
                id,
                Registration {
                    window,
                    _observation: None,
                    branch: None,
                    touch: None,
                },
            );
        } else {
            for commit in observation.matched_commits() {
                window.publish(
                    BridgeLiveDeliveryCause::ScopedRelational {
                        commit: commit.commit,
                        position: commit.position,
                    },
                    None,
                );
            }
            registry
                .touch_branches
                .entry(request.branch.clone())
                .or_default()
                .insert(id);
            registry.registrations.insert(
                id,
                Registration {
                    window,
                    _observation: None,
                    branch: None,
                    touch: Some(TouchRegistration {
                        branch: request.branch.clone(),
                        scope: RetainedTouchScope::new(request.scope),
                        replayed_through: replayed_through.max(request.after),
                    }),
                },
            );
        }
        Ok(BridgeScopedPublicationSubscription::new(
            registration,
            consumer,
        ))
    }

    fn publish_touch(&self, publication: CommitTouchPublication<'_>) {
        let windows: Vec<_> = {
            let registry = self.registry();
            registry
                .touch_branches
                .get(publication.branch())
                .into_iter()
                .flatten()
                .map(|id| &registry.registrations[id])
                .filter(|registration| {
                    let touch = registration
                        .touch
                        .as_ref()
                        .expect("native touch registration");
                    touch.replayed_through < Some(publication.position())
                        && publication.matches(touch.scope.native())
                })
                .map(|registration| Arc::clone(&registration.window))
                .collect()
        };
        for window in windows {
            window.publish(
                BridgeLiveDeliveryCause::ScopedRelational {
                    commit: publication.commit(),
                    position: publication.position(),
                },
                None,
            );
        }
    }
}

impl TouchRegistration {
    pub(super) fn branch(&self) -> &BranchId {
        &self.branch
    }
}
