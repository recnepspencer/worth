# Directory Home footprint profiler

The Windows release profiler opens a fresh Directory Home, creates keyed
documents with 1–2.5 KB inline text in one mutation, and connects them to a
collection. It warms the Native trigram and BM25 posting indexes, runs
fork–edit–merge–delete cycles, closes the Home, and reopens it. The warm and
cold queries check the document's current body through both indexes.

```powershell
$env:WORTH_IMPLEMENTATION_BUILD_ID = '00000000-0000-4000-8000-000000000001'
$env:WORTH_PROFILE_DOCUMENTS = '1000'
$env:WORTH_PROFILE_EDIT_WIDTH = '1'
$env:WORTH_PROFILE_CYCLES = '20'
cargo run --release --locked --manifest-path workspaces/worth-query/Cargo.toml -p worth-query-testkit-host --bin worth_directory_footprint
```

Run each size in a fresh process so the OS peak starts at process entry.
Ingest is one mutation by default; `WORTH_PROFILE_INGEST_BATCH=N` splits it
into mutations of at most N documents, so no single journaled commit has to
be readmitted whole by a later checkpoint. Set
`WORTH_PROFILE_DIRECT_COMMITS=30` to run 30 ordinary commits on the main branch.
Set `WORTH_PROFILE_ARTIFACTS=1` to report
file counts and bytes by artifact family at each stage. The close and
allocation disposal timings are reported separately. Set
`WORTH_PROFILE_CYCLES=0` to measure ingest and cold reopen without branch
history. Set `WORTH_PROFILE_CENSUS=1` for the optional, separately reported
Native owner census. Set `WORTH_PROFILE_ALLOW_PENDING_RETIREMENT=1` to measure
after a typed owner-cleanup refusal when the retired branch name has already
disappeared. The run reports each pending cleanup. Each merged branch currently
leaves its Signal branch pending, so the default Home refuses the 21st
retirement with `CleanupCapacityExhausted`; the default of 20 cycles stays
below that bound. The profiler requires close to select a checkpoint and
verifies that cold reopen acknowledges its Native coverage. For the
large-ingest close and reopen check, set
`WORTH_PROFILE_DOCUMENTS=20000`, `WORTH_PROFILE_CYCLES=0`, and
`WORTH_PROFILE_CLOSE_CHECKPOINT_ONLY=1`. That mode defers automatic checkpoint
cadence and requires the close to cover the previously uncovered Native
journal tail. It keeps the default 256 MiB maintenance memory limit and uses
the Host's finite work ceiling for a capture that processes the entire ingest
in one close.

All measurements are bytes unless marked `ms`. Live and peak heap are
requested Rust allocation bytes, with peak reset at each stage. RSS and peak
RSS come from the Windows process working set. The OS peak is cumulative over
the process. Directory sizes are logical file lengths. The profiler reports
the first cycle's change under each file family and net growth over the run.
Asynchronous checkpoint and reclamation work can change file lengths during a
stage.
