/// Why live-read controls could not be built from the given bounds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationLiveControlDenial {
    /// The delivery buffer or requested batch capacity was zero.
    ZeroBufferCapacity,
    /// The materialized record limit was zero.
    ZeroMaterializedRecordLimit,
}

worth_query_admission::query_denial_report!(
    WorthQueryApplicationLiveControlDenial, "query.live.controls", "Live subscription controls are invalid.",
    match {
        Self::ZeroBufferCapacity | Self::ZeroMaterializedRecordLimit => (InvalidInput),
    }
);
