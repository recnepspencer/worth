use crate::Error;
use std::{num::NonZeroUsize, time::Duration};

/// Per-peer queue ceilings and the daemon's bounded handoff to Home work.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct NetPolicy {
    pub blob_chunks: usize,
    pub credited_streams: usize,
    pub replica_retry: Duration,
    pub drain_timeout: Duration,
    pub background_threads: NonZeroUsize,
    /// Must accept one issued operation per HomeWork lane, even on one thread.
    pub outstanding_jobs: NonZeroUsize,
}

impl NetPolicy {
    const MAX_BLOBS: usize = 6;
    const MAX_STREAMS: usize = 16;
    const LANES: usize = 3;

    pub(crate) fn validate(self) -> Result<(), Error> {
        if !(1..=Self::MAX_BLOBS).contains(&self.blob_chunks)
            || !(1..=Self::MAX_STREAMS).contains(&self.credited_streams)
            || worth_query_host::TickSpan::from_whole_micros(self.replica_retry).is_none()
            || self.drain_timeout.is_zero()
            || self.background_threads.get() > Self::LANES
            || self.outstanding_jobs.get() < Self::LANES
        {
            return Err(Error::Configuration);
        }
        Ok(())
    }
}

impl Default for NetPolicy {
    fn default() -> Self {
        // A blocked provider must leave a thread for independent Home work.
        let threads = std::thread::available_parallelism()
            .map_or(2, usize::from)
            .clamp(2, Self::LANES);
        Self {
            blob_chunks: Self::MAX_BLOBS,
            credited_streams: Self::MAX_STREAMS,
            replica_retry: Duration::from_millis(250),
            drain_timeout: Duration::from_secs(5),
            background_threads: NonZeroUsize::new(threads).unwrap_or(NonZeroUsize::MIN),
            outstanding_jobs: NonZeroUsize::new(threads * 2).unwrap_or(NonZeroUsize::MIN),
        }
    }
}
