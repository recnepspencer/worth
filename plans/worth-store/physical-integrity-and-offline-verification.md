# Physical integrity and offline verification

C.9 separates three questions: are these physical bytes intact, what may their
owner do with them, and what did an independent observer find? A checksum is
neither authenticity nor semantic health. An intact frame does not authorize
recovery selection, repair, readmission, or a mutation.

## Runtime admission and failure meaning

Ordinary clean loads pass through the family integrity validator before the
owner projects bytes into resident meaning. The owner binds that result to the
exact source, Store, frame generation, and lifecycle. Resident reuse carries
that binding; queries do not rehash an already-admitted frame. Recovery uses
the same integrity front door but retains its separate C.8 precedence, redo,
publication, and recovered-runtime handoff rules.

Ordinary record-store open follows the bootstrap catalog to the current and
retained previous root manifests, then admits current free-space metadata.
It does not select between the C.8 current/previous selector files. Record
reads and mutation planning subsequently admit the routing, membership, page,
extent, and allocation artifacts they actually consume. Scrub observations
cannot substitute for any of these owner admissions.

The current families include bootstrap catalogs, current/previous selectors,
root manifests, routing and membership nodes, free-space header/nodes, pages,
extent manifests/chunks, extent arena frames, WAL records, physical-work
obligations, and checkpoint header/dirty-basis/compaction/binding/footer
records, plus native blob session declarations, chunk frames, tree nodes, and
generation publications carried inside C.5 records. Unsupported format versions
are not damaged bytes. Version changes require a declaration and explicit
compatibility handling, not silently accepting a new layout.

The offline blob walk validates occurrence custody and tree edges as well as
frame checksums and content digests. A valid checksum and SHA do not excuse a
missing session/ordinal claim. A root-published declaration with claimed chunks
but no generation remains unfinished custody; incomplete bounded acquisition
does not turn that state into an invented orphan or a definite damage verdict.
The observer reads persisted artifacts without a serving-runtime API and cannot
grant resume, publication, or deletion authority.

`Intact` covers the exact inspected scope. `Damaged` includes the artifact,
range, failed relation/field, and defensible blast radius. `Unknown` means an
expected artifact or required parent context was unavailable. `Indeterminate`
means bounds, source change, or incomplete acquisition prevented a conclusion.
These outcomes remain distinct from the owner's authoritative-versus-derived
disposition: a derived artifact may be rebuildable, but integrity cannot decide
to rebuild it. A checksum mismatch cannot identify which covered byte was
originally wrong, so its localization may cover the whole canonical frame.

An observation's identity names its expected inspected scope even when the
bytes claim another generation. Runtime and offline localization can differ
legitimately: for example, the offline page walk may reject a short segment's
parent-declared length before inspecting an embedded page, while runtime
acquisition reports that page's incomplete range. Compare both reports;
agreement is not a prerequisite for an honest diagnosis.

## Bounded online scrub

`Home::storage().scrub_step(cursor, budget)` advances a diagnostic pass over
materialized record pages, extents and blob chunks, and the settled WAL. Start
with `None` and pass the returned cursor to the same Home. A Memory Home returns
`Ok(None)`. Each step reports typed findings, physical bytes read and verified
counters. The monotonic deadline is checked between synchronous reads. A budget
must fit one physical page, extent frame or manifest window. Large WAL frames
are checked incrementally over bounded windows.

Use `ScrubStepReport::write_ndjson_line` to stream a version 3
`store.physical.integrity-observation` line per step. A completed pass with
findings is a completed diagnostic run with damaged or unverified scope. For
an existing closed Store, `worth-devtools store scrub <DIR> --json` uses the same
walk through a read-only media capability and exits 1 if it observed findings.

Call `ServingPhysicalRuntime::start_physical_integrity_scrub` with explicit
typed targets and their expected scopes. The caller supplies addressing and
bounds, never bytes, a validator callback, a scheduler receipt, or repair
authority. This is a pull-based diagnostic session, not a maintenance policy
or automatic whole-Store discovery service.

```rust
use std::time::Duration;
use worth_store::physical_runtime::{
    ManagedPhysicalIntegrityScrubHandle, ManagedPhysicalIntegrityScrubRequest,
    PhysicalIntegrityScrubRequestDenial, PhysicalIntegrityScrubTarget,
    ServingPhysicalRuntime,
};

fn begin_inspection(
    store: &ServingPhysicalRuntime,
    targets: impl IntoIterator<Item = PhysicalIntegrityScrubTarget>,
) -> Result<ManagedPhysicalIntegrityScrubHandle, PhysicalIntegrityScrubRequestDenial> {
    let request = ManagedPhysicalIntegrityScrubRequest::new(
        store.store_identity(), targets,
        64 * 1024,          // largest single acquisition
        16 * 1024 * 1024,   // total declared acquisition bytes
        Duration::from_secs(30),
    )?;
    store.start_physical_integrity_scrub(request)
}
```

Requests reject empty, foreign, overlapping, or overflowing scopes. There are
at most 4,096 targets, 16 MiB per window, 16 active handles per runtime, and a
positive deadline of at most 24 hours. These are hard ceilings, not resource
reservations: C.6 or C.5 may still defer an otherwise valid request.

Each `next_window()` attempts at most one source acquisition. It holds the
actual C.6 `Scrub` allocation and C.5 background capacity through exact effect
settlement and inspection, then releases them before returning. Only one scrub
window runs at once per runtime. Background admission atomically preserves at
least half of each configured scheduler resource for ordinary work; it does
not borrow a foreground receipt and then pretend the capacity is idle.

`WindowInspected` contains the actual outcome, validation counts, acquisition
counts, bounded allocation high water, and optional quarantine observation.
`Deferred` retains the cursor and names allocation, concurrent-window, or typed
scheduler/dependency denial. There is no hidden result queue or retry loop.
`Completed` means all declared targets were visited, not that the whole Store
is intact; examine damaged counts and each outcome. Unavailable/unsupported/
indeterminate windows produce the terminal `Indeterminate` summary.

`pause()` returns an opaque continuation. Only the same handle, runtime
generation, and cursor may resume it. A cancellation token stops new windows;
cancellation after an actual effect preserves that window and its counters.
Terminal pulls are idempotent. Close/abort stops admissions and waits for the
single in-flight scrub window before media teardown. Retained handles then
report `Closed` and cannot reopen the old generation. A deadline cannot interrupt
an OS call: late reads are counted and reported indeterminate, not intact.

An `ExtentArenaFrame` validator inspects a frame at its absolute offset in the
arena file. The selected root supplies the manifest placement; only an
integrity-admitted manifest supplies chunk membership. Alignment padding is
part of the allocated range, not the frame checksum or decoded payload. The
offline observer independently compares each selected root's routed ranges
with its free-range membership and retained historical coverage. Overlapping
routes, a routed-and-free range, or genuinely unaccounted bytes with complete
parent evidence are damage. A gap needing unavailable historical evidence
remains `Unknown`, never invented as intact. An unrooted copy destination is
not promoted to a published route by a successful checksum.

Extent chunks require the matching previously inspected manifest. Checkpoint
aggregate validation requires an ordered, contiguous header-to-footer sequence.
Omitted or unrelated parent context is `Unknown`, not corruption. Checkpoint
windows retain one opaque OS source-version observation; publication between
windows invalidates their aggregate and yields source-change indeterminacy.
A stale expected checkpoint identity is unknown. No byte buffer or collection
of file handles is retained between windows.

Quarantine here is a descriptive `DamageObserved` observation. It cannot remove
reachability, revoke unrelated serving authority, alter bytes, release a
quarantine, or authorize repair. Repair/recovery selection/semantic readmission
require their own owner-controlled workflows.

For comparison input, import `write_observation_report` and
`PhysicalIntegrityRuntimeReportContext` from
`worth_store::physical_runtime::scrub_report`. Create the context with
`PhysicalIntegrityRuntimeReportContext::new(run, scenario)` and call
`write_observation_report(&mut handle, context, max_bytes, &mut sink)`. The
report module consumes bounded scrub observations and descriptive scope and
counter facts from the admitted handle.
This acquires the remaining targets and streams version-1 JSON to a caller-owned
`Write` sink; Store does not allocate a report-sized buffer. Process/executable
identity is sampled by the runtime. The sink must be outside the Store if it is
a file. Source allocations are released before writing each observation.
Sink failure or report-size exhaustion can leave a partial document: discard
it; the handle's actual completed cursor/counters remain available. Paused or
deferred scans emit an indeterminate partial-scope report without retries.
`report_bytes` is exact; source-window high water excludes caller-owned output.
Checksum-call counts are explicitly unavailable (`null`) rather than inferred
from frame counts. The comparator preserves an indeterminate `observed_range`
when the runtime observed only a prefix.

## Integrity during maintenance

Scrub runs as scheduled `BackgroundScrub` work in the one Store scheduler, beside
checkpoints and foreground work. It stays observation. A damaged window never
grants rewrite, retirement, deletion or repair authority, and a source that
changes during inspection is reported as indeterminate, not damaged.

A record-preserving rewrite reads its source through ordinary integrity
admission. A damaged source frame is refused before owner entry and the rewrite
ends with no effect, so maintenance cannot copy damaged bytes or treat damage as
deletable. The candidate is encoded from the admitted source and redo-described
before its data write. After the write settles, every candidate frame is read
back from media, bypassing residency, and compared with its WAL-bound bytes
before any root can name it. A short or differing read ends the dispatch as
indeterminate with `CandidateReadBackMismatch`; no root is published and reopen
fails closed on the unsettled redo. Media damage after publication is found by
integrity admission on the next read or scrub. Retirement deletes only a
displaced generation that the publication owner has claimed.

Rewrite and retirement WAL payloads have canonical golden vectors, and the
record journeys decode them with an independent test oracle. The offline
observer inventories and checksums maintenance artifacts like any other family
but does not interpret those payloads. Neither inspection grants repair or
reclaim authority.

## Independent offline observation

Close or isolate the Store first. The independent executable does not import
runtime parsers, validators, Store, recovery, or repair; only immutable format
declarations and portable report vocabulary cross that boundary. Its own
readers/checksums therefore provide a separate implementation to disagree with.

Build `worth-store-offline-integrity-observer` using the Store workspace manifest.
For an existing closed Store and an already-existing external report directory:

```text
physical_store_integrity_observer observe --store-root <closed-store> --report <external-report.json> --max-entries 10000 --max-bytes 67108864 --max-open-files 16 --max-depth 12 --max-symlinks 0 --max-elapsed-ms 30000 --max-report-bytes 16777216
physical_store_integrity_observer compare --runtime-observation <runtime-v1.json> --offline-observation <external-report.json> --report <external-comparison.json>
```

`observe` never writes into the Store. It rejects output beneath the canonical
Store, uses create-new external output, and can emit to stdout with `--report -`.
It bounds entries, bytes, descriptors, depth, symlinks, elapsed time, and report
bytes. Hostile paths, changing files, aliases, missing expected children, and
exhausted bounds remain explicit evidence. Traversal completeness is not a
universal integrity claim. See the
[observer contract](../../workspaces/worth-store/crates/worth-store-offline-integrity-observer/README.md)
for platform acquisition details and every wire field.

Observation protocol `store.physical.integrity-observation` uses version `1`,
compatibility `[1,1]`; the offline role remains `offline-root-observer` for wire
compatibility despite all-family coverage. Comparison checks schema, bounds,
Store/scenario identity, and distinct runtime/offline process/executable roles.
It retains both inputs and exact disagreements, including same-posture identity,
range, or localization differences. It never chooses a winner or reconciles
observations into authority. Its output must also stay outside the Store; the
comparator does not open the Store to enforce that operational fact.

C.11 selected-record comparison is a separate library API and protocol, not a
reinterpretation of the path-keyed version-1 command. The offline encoder uses
the admitted canonical current selector/root and independently selected C.5
record walk; Store scrub supplies protected selected RecordIds. Version-2
reports bind Store/scenario and exact root generation/reference, join canonical
RecordIds without physical paths, and report family, disposition, and outcome
differences separately. Physical paths remain offline observation evidence.
The comparison scope is the runtime-declared scrub targets; additional offline
selected records are explicitly `offline_unobserved`, never silently counted as
runtime agreements. Neither comparison protocol selects repair authority.
`physical_store_integrity_observer observe-selected` runs the same bounded
independent walk in a separate process and emits the version-2 selected report
to an external create-new destination; it does not change `observe` or make
the version-1 `compare` command accept version-2 inputs.

The Rust example above is included in the scrub module's documentation tests.
Real-media lifecycle tests exercise that facade; observer integration tests
exercise the command grammar, output exclusion, report version, and comparison.
