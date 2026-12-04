//! A checkpoint slot carries the same funded attempt without exposing its
//! Native and World captures through the Home's thread-safety contract.
use std::sync::Arc;

use super::HomeCheckpointAttempt;

pub(in crate::checkpoint) trait CheckpointAttemptBacking:
    Send + Sync
{
    fn as_attempt(&self) -> &HomeCheckpointAttempt;
    fn into_attempt(self: Arc<Self>) -> Arc<HomeCheckpointAttempt>;
}

impl CheckpointAttemptBacking for HomeCheckpointAttempt {
    fn as_attempt(&self) -> &HomeCheckpointAttempt {
        self
    }

    fn into_attempt(self: Arc<Self>) -> Arc<HomeCheckpointAttempt> {
        self
    }
}
