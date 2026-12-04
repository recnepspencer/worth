//! A typed borrow of a prior always co-holds its state custody.
use super::retained::RetainedPartitions;
use crate::domain_computation::primary_graph::application_contribution::RetainedComputation;
use std::sync::Arc;

pub struct TypedPrior<Key, Item, Reduced> {
    typed: Arc<RetainedPartitions<Key, Item, Reduced>>,
    // Release the typed Arc before the custody that charges it.
    state: Arc<RetainedComputation>,
}

impl<Key, Item, Reduced> Clone for TypedPrior<Key, Item, Reduced> {
    fn clone(&self) -> Self {
        Self {
            typed: Arc::clone(&self.typed),
            state: Arc::clone(&self.state),
        }
    }
}

impl<Key, Item, Reduced> TypedPrior<Key, Item, Reduced> {
    pub fn typed(&self) -> &RetainedPartitions<Key, Item, Reduced> {
        &self.typed
    }

    pub fn into_state(self) -> Arc<RetainedComputation> {
        let Self { typed, state } = self;
        drop(typed);
        state
    }
    pub fn retain_state(&self) -> Arc<RetainedComputation> {
        Arc::clone(&self.state)
    }
}

impl<Key: Send + Sync + 'static, Item: Send + Sync + 'static, Reduced: Send + Sync + 'static>
    TypedPrior<Key, Item, Reduced>
{
    pub fn from_state(
        state: Arc<RetainedComputation>,
    ) -> Result<Self, super::WorthQueryPartitionedComputationFullCause> {
        let typed = Arc::clone(&state.typed)
            .downcast::<RetainedPartitions<Key, Item, Reduced>>()
            .map_err(|_| super::WorthQueryPartitionedComputationFullCause::IdentityCollision)?;
        Ok(Self { typed, state })
    }
}
