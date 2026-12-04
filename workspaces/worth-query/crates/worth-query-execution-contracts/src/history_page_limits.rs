use std::num::NonZeroUsize;

/// Each call visits one World parent OR a finite native chunk. New page/position
/// backing is bounded; shared captured subjects, canonical envelopes and prior
/// continuation owners are not recopied or charged as newly owned backing.
#[derive(Clone, Copy, Debug)]
pub struct WorthQueryApplicationHistoryPageLimits {
    pub maximum_entries: NonZeroUsize,
    pub maximum_source_visits: NonZeroUsize,
    pub maximum_owned_bytes: NonZeroUsize,
}
