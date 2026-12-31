
A raw store record is not a disclosed page frame.

```compile_fail,E0308
use worth_devtools::LiveReport;
use worth_query_host::{Frame, QueryPage, RowDelta};
use worth_query_ops::LiveStats;
fn inspect<E>(
    frame: &Frame<QueryPage<E>, Vec<RowDelta<E>>>,
    raw: &worth_store::RecoveredRecord,
    stats: LiveStats,
) {
    let _ = LiveReport::from_frame(stats, stats, frame);
    let _ = LiveReport::from_frame::<E>(stats, stats, raw);
}
```
