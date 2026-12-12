
A raw store record is not a poll, and a report is made only by one.

```compile_fail,E0308
use worth_devtools::{LiveReport, SampledLive};
use worth_query_host::{Live, Unfolded, WorthQuery};
fn inspect<P, Q: WorthQuery>(live: Live<P, Q>, raw: worth_store::RecoveredRecord) {
    let mut live: SampledLive<P, Q, Unfolded> = SampledLive::new(live);
    let _report: Result<LiveReport, _> = live.poll().map(|(_, report)| report);
    let _ = SampledLive::<P, Q, Unfolded>::new(raw);
}
```
