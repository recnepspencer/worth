# Ephemeral Observed Channels

Use observed channels for keyed samples such as heartbeats and queue depth. Declare a `WorthObservedChannel<Schema>` in `worth_query_decl::facade::application_schema::observed`. Its key field selects the entity protected by the channel's required ReBAC ability. Use a compact `Copy + Eq` payload and a positive TTL in whole milliseconds. `RejectNew` preserves existing entries when `MAX_ENTRIES` is reached, and `LatestPerKey` retains one sample per admitted key.

Register the channel with `setup.observed_channel::<Channel>()` in a feature's Home configuration. Publish through `session.observed().publish::<Channel>(ObservedPublication { key, value })`. Admission resolves the supplied key and the session principal on the selected branch. The same ability governs reads and watches. Capacity refusal is `ObservedDenial::ObservedCapacityExceeded`.

Use `read::<Channel>(key)` or lend `reader()` to planner and invariant diagnostics for advisory inspection outside the durable operation. `Fresh` carries the last sample and its observation time. `Stale` carries the last sample and its exact expiry time. `Absent` means the live branch has no sample for the key. Times are durations from the Home's monotonic origin. An equal sample renews TTL, and its changed timestamp affects readings that observe the full freshness state.

A `WorthQueryReading` can declare `OBSERVED_CHANNEL` with `ObservedReadingChannel::of::<Channel>()` and use `reader.observed_sample::<Channel>()` in its observation body. The channel's entity must match the reading's root, and the reading operation must require the channel's ability. This input is available on the live branch head. Signal readings that consume this input can reuse process-local results. Drive refreshes from the channel watch when an advisory view needs to update as soon as the sample changes.

Use `watch::<Channel>(key)` to subscribe to the full observation. Capture `watch.generation()` before `watch.read()` and await `watch.changed_since(generation)` for the next change. A controlled clock advance wakes a waiting watch at or after its exact deadline. A host that drives time through an external timer can use `next_wake::<Channel>(key)` and inspect the key when the timer fires.

The live Signal owner keeps samples in memory. Publishing bypasses commit and WAL publication, and a Directory Home starts each channel empty after reopening. Selecting a retained workspace basis also clears the selected branch cell?s live samples.
