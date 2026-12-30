# Memoized readings

## Installed questions

Implement `WorthQuestion` on a binary value containing every variable
input to the recipe. Its encoded form may occupy at most 4,096 bytes.
`about()` may name a subject and grants no access. Implement `WorthRecipe`
on the reusable fresh producer to associate its question and rejection
types with its existing output. Bump the producer version whenever any
of those types or the meaning of the answer changes.

Install the implementation once when opening the Home. For example, a
summary that forwards its component's answer can use the following pattern
when both producers have the same output and rejection types.

```rust
let builder = builder.recipe::<Summary>(
    async |mut ctx, q| ctx.ask::<Mass>(q.component).await,
);
let (home, _) = builder.open()?;
let pin = home.session(reader)?.pin()?;
let answer = home.ask_persisted::<Summary>(&pin, question)?;
```

Use `pin.ask::<Summary>(question)?` for in-memory reuse. A preview uses
the same validator on its candidate. In a compute job use `job.ask` to
charge the job budget. Inside a recipe only `ctx.ask` may suspend. Read
the pin through `ctx.row_dynamic`, `ctx.project` or `ctx.pairs_of_right`.
Both `Answer::Answered` and `Answer::Declined` are reusable, with distinct
digest tags. A stopped child aborts the entire settlement and discards
staged answers.

The host records each ask in order, including duplicates. Each costs two
read units plus one per started 64 bytes of question. A crossed or evicted
child makes its ancestors suspect. The validator checks disclosure and
direct reads, then settles suspect children on the same pin until one
answer changes. At that point the parent runs and chooses its remaining
questions afresh. Equal answers still require the current children's
witnesses and deadlines at release. The explicit stack has no callback
depth limit. Repeating an active question refuses the cycle.

## Callback readings

A fresh producer names its inputs, declared tables and optional fields.
Choose the narrowest direct reading that covers the callback's own reads.
Include every other input that can change its answer in the recipe bytes.
Use the supplied `Confined` for all snapshot work.

`Reading::for_rows` seeds a presence and disclosure check at each named
identity. An `exists(id)?` check has the same scope. Changing an authored
value alone leaves these checks unchanged. A `memo(Item::SKU, ..)` list
sets the upper bound on authored fields the callback can read. Only the
fields it actually reads become dependencies. An unrestricted full row or
view observes all authored fields. Settled producer outputs are separate.
`Reading::whole_tables` without a field list explicitly observes the declared
tables and relations.

```rust
let owners = [assembly.id()];
let members = Reading::for_relation_owners(Member::RELATION, &owners);
let total = job.produce::<Summary>(Reading::for_rows(&assembly.id().to_le_bytes(), &[]), |parent, _| {
    parent.produce::<Mass>(members, |child, _| {
        let batch = child.neighbors_in_many::<Member, Weight>(&[assembly], 500)?;
        Ok(batch.unique_targets().iter()
            .filter_map(|&id| batch.target(id))
            .map(|row| row.weight)
            .sum::<u64>())
    })
})?;
```

Here the result covers up to 500 neighbors. Include the bound in the inputs
if it varies. Declare the relation and both endpoint types in `reads(..)`.
With `memo(Occurrence::WEIGHT)`, the projection may include only weight.
`neighbors` and `neighbors_in` return typed IDs without disclosing fields.
An empty incident range counts. Adding, removing or moving its first or last
edge changes the reading. Editing a neighbor's transform leaves it reusable.

For data-dependent traversal, start with
`Reading::for_rows(inputs, &[]).with_dynamic_reads()`. Declare the allowed
entities and relations in the producer's `reads(..)`, including both
endpoint types. Field-only memos cannot read full rows. Bind starting IDs,
keys, traversal limits and decoder options supplied by callers in `inputs`.

- `field(id, Item::SKU)?`, `project::<Code>(id)?` and
  `project_many::<Code>(&ids)?` work on seeded and discovered rows.
  The host records selected fields even for missing or withheld values.
  For example, after following a kit line and reading its component's SKU,
  a change to component weight alone leaves the answer reusable.
- `row_dynamic(id)?` returns an optional disclosed view. A missing or hidden
  row contributes the same dependency as a present row at that address.
- `neighbors_dynamic::<Link>(from, limit)?` and
  `neighbors_in_dynamic::<Link>(to, limit)?` track ordered ID prefixes.
  The host compares the same disclosed ranges at both commits, including
  empty ranges. Read a neighbor's fields separately to depend on them.
- `class_child_keyed::<Child>(owner, key)?` tracks the child address even
  when the occurrence is absent.
- `open_blob(id, Doc::BODY, max_bytes, decode)?` tracks the attachment field
  on a named or discovered row. The decoder borrows a reader only after admission, disclosure
  and the length check. An empty field returns `None`. A revoked observation
  fails release with `ReleaseUnavailable`. Warm and persisted hits skip
  the decoder and attachment open entirely.

For spatial probes and paged queries, declare the source entities in
`reads(..)`. Use `Reading::for_rows(inputs, &[]).with_queries()` when the
producer needs no direct rows. The same opt-in works alongside named rows
or relation owners. Whole-table readings already allow both operations.
Under a field list, include every filter, ordering and selected column of
a query. Use `probe_ids` to read a spatial region by identity alone and
include the index's membership columns. The full `probe` reads whole views.
An undeclared column returns `Error::OutsideFootprint` even on an empty result.

```rust
let hits = confined.probe::<Areas>(&IndexProbe::overlapping(bounds)?)?;
let count = confined.query_all(Parts { batch })?.len();
```

`query_all` discloses and sorts the matches once on one pin, in the same
order as concatenating all pages. It releases the collected rows together.
For a bounded list use `query` and `query_after`.
Bind any caller-supplied bounds, parameters and starting cursor in `inputs`.
All pages of the same query share one dependency, including matches beyond
the last page read. The host checks disclosed changes against each predicate
at both commits. A box entering an empty region, a departing
match or a change to a returned field can each invalidate the result.
A hit runs neither the probe nor the query.

Use `confined.produced::<Placed, _>(subject)?` to read a required producer's
settled output on a declared, admitted subject. This tracks the output aspect
even when its inputs fall outside the memo's declared fields. A subject
outside the footprint or a projection containing an undeclared field returns
`Error::OutsideFootprint`.

Every nested call runs on the same pin. The parent retains child footprints
through all levels, including a child's reads before a handled error.
Resident, shared and durable hits validate those dependencies even after
child eviction. A commit marks the nodes whose recorded reads it crosses.
A clean span answers immediately. Otherwise the host compares the crossed
reads against a previously validated commit in pages of disclosed changes
(4,096 by default). If the frontier overflows or branch history is no longer tracked,
the host compares all recorded reads. A missing basis costs a rerun.

| Resident graph limit | Default |
|---|---:|
| Entries per Home | 4,096 |
| Total read units per Home | 524,288 |
| Read units per reading | 65,536 |
| Validity spans per node | 16 |
| Variants per key | 8 |
| Crossings per frontier | 64 |
| Head positions per branch | 4,096 |
| Tracked branches | 256 |

Pass `MemoBudget` to `HomeConfig::memo_budget`. Set `resident_units` to
budget concurrent recordings, staged previews and resident readings together.
`reading_units` sets the admission threshold for one answer, including
witnesses and nested demands. It returns `None` above the representation
ceiling of 65,536. Lowering admission leaves previously stored rows readable.
`graph_retention(branches, positions)` controls the history kept for fast
comparisons. `diff_page` bounds the comparison buffer. `producer_depth`
applies to callback readings, counts the root call and accepts depths from 1 to 16 (default 16).
`previews` and `merge_rehearsals` retain up to 8 preview roots and the
latest settlements for up to 16 principals by default. Set either to zero
to disable that reuse.

When recording exceeds the representation bound, the largest category
that saves space widens to a table, relation, index or all coverage
partitions. A wider read can cause extra comparisons. Its column selection
is the union of the original observations. Whole authored rows stay whole
and each explicitly read output stays attached to its subject. If the
evidence still cannot fit, the host skips retention.

Stored layout 7 records the ordered child questions and distinguishes
direct witnesses and deadline rows from those inherited from children.
A durable parent is saved in the same batch as its children or later. Whole rows remain distinct from empty
field selections. On a display hit, the host checks the selected rows for
disclosed deadlines at the new sample. Earlier generations are skipped before
decoding. The first new persisted demand computes and saves the answer under
the current generation.

The Home release fence covers the full answer. Only answers disclosed through
one stable posture can be cached. A hit requires that exact posture again.

## Independent demands on many workers

A parent whose children do not depend on each other can demand them as one
batch, passing the `Work` its callback was handed:

```rust
let job = session.compute_job(budget, stop)?;
let (clashes, _) = job.run(|ctx| {
    Ok(ctx.produce::<Report>(Reading::for_rows(b"report", &[]), |parent, work| {
        let hits = parent.produce_ordered::<Clash, _>(
            work,
            &pairs,
            |pair| Reading::for_rows(&pair.key, &pair.rows),
            |child, _work, pair| clash(child, pair),
        )?;
        Ok(hits.into_iter().sum())
    })?)
})?;
```

The answers come back in the order of `pairs`. `HomeConfig::workers` decides
how many threads the job may use. With `ExecutionRequestPolicy::Serial` the
children run one after another on the caller's thread. Every other result is
the same either way: the first refusal in item order wins, and the parent
records the same dependencies, byte for byte, as a loop over
`Confined::produce`. Children after that refusal add nothing to it.

A child reads through its own `Confined`. It may run in any order and more
than once, so it must depend on nothing but its reading and its item. Equal
demands share one computation. A child can pass the `Work` it receives to a
batch of its own, which runs on the same worker. The depth limit counts both
levels.

Cancelling the job or passing its budget refuses the batch. A panicking child
stops it with `ExecutionStop::WorkerPanicked`. The budget admits the same batch
on any number of workers, and charges the same. When children share an answer
that costs something, the first of them in item order pays for it. If a later
one had computed it by then, both run again in their turn.

A budget, a storage failure, a missing attachment or a wait cycle can refuse
one request and not the next at the same commit. An answer
given over one is returned, if the callback handles it, but is never kept.
That covers `Work::nested`: a child whose `Work` was refused a charge is not
kept, whatever it made of it, nor is a parent that handles the refusal.
`open_blob` refuses with the storage failure even if the decoder hides it.
Its own `max_bytes` refuses alike every time, so an answer the same callback
gives over that is kept.

## Domain refusals and persistence

Every demand runs in a compute job, and its callback is handed that job's
`Work`. Get the job from `pin.compute_job(budget, stop)?`, or from
`preview.with_job(|job| ..)` for a head that is not published. A demand
without an answer returns `Demanded<W::Refusal>`:

- `Refused(refusal)`: the producer declared `refusal = R` and declined its
  question. The caller may answer around it. A refusal is never kept, so the
  producer runs again when asked again.
- `Stopped(stop)`: the job met its budget or was cancelled. This ends every
  demand around it, including one that caught it and answered anyway, and
  nothing around it is kept.
- `Host(error)`: the home refused, or a read did.

A producer that declares no refusal returns `Demanded<NoRefusal>`, which `?`
turns into the host's `Error`. In a callback that declares its own, pass such a
child's failure on with `.map_err(Demanded::widen)`.

A failed release, or a read that failed inside a callback whose producer
declares a refusal, returns `Host` even if the callback translated or caught
it. A producer without one can handle its own read errors. Only
failures escaping that child reach the parent. Nested work inside a
producer that may refuse contributes to the parent's evidence without
publishing independently.

`confined.with_work(|confined, work| ..)` lends the same `Work` to a helper
that was given only the reader. A stop inside it ends the demand whatever the
helper returns.

`MemoWriter::produce_persisted` propagates persistence to nested demands.
A plain pin, an isolated home and a preview never write durable entries, but
answer from one that is still valid for their reader. An isolated home's
`produce_persisted` keeps a miss in memory. A preview runs only the producers
its changes reach, and [what it computed](#landing-what-a-preview-computed)
is there for the landing. Change the producer version when
its computation changes and the program version when disclosure rules change.
Demanding an ancestor or closing a wait cycle returns
`Error::CyclicProducerDependency`. A seventeenth active demand stops with
`ExecutionStop::BudgetExceeded`, even when every key differs.

## Landing what a preview computed

Read on a preview exactly what you will read once it lands, with the same
producer, inputs and reading:

```rust
let review = branches.review(work)?;
let seen = review.with_candidate(|head| {
    head.with_job(|job| Ok(job.produce::<Mass>(reading, compute)?))
})?;
let outcome = branches.land(review, None)?;
// Saves the previewed answer without calling `compute` again.
let job = session.compute_job(budget, stop)?;
let (mass, _) = job.run(|job| Ok(home.produce_persisted::<Mass>(job, reading, compute)?))?;
```

There is nothing to pass from one to the other. The same holds for a reviewed
cherry-pick or revert, a prepared or repeated action, and a second preview
of the same plan.
An answer is reused only if every row, range and predicate it read is the same
on the head that asks, for the same principal, purpose and disclosure. The
host compares them; it trusts no digest, commit ID or log position. If another
commit landed in between, only the producers it reached run again.

Whatever an adopted answer demanded is adopted with it. `produce_persisted`
saves all of it, so a home that reopens runs none of it again either.

Until then the answers are in memory only. By default the home keeps up to eight
released previews, inside `MemoBudget` and in one order of use with resident
answers, and `home.storage().reclaim_pages()` lets go of them. A preview nobody
lands leaves nothing to retire. Reading again runs the producer when

- the preview was refused at its release, or the home reopened before landing;
- another principal or purpose asks, or a grant changed in between;
- the merge moves a placement or relation that decides who may see a row that
  was already there;
- an ancestor that declares a refusal refused, for everything below it.

`produce_persisted` saves nested answers the same way whenever it finds an
answer that was only in memory: one `JobContext::produce` left there, or one a
preview reused. An answer is saved only if everything it demanded is saved
already or with it. If a nested answer is gone from memory and disk, the
producer that demanded it runs again. On a new branch every producer that
demanded others runs again too, and the others only where their reads differ,
since each branch saves its own.

A producer that declares a refusal keeps what it demanded in memory until it
can no longer refuse. If `MemoBudget` has no room for that, or a refusal it handled dropped
an answer, it returns its output and saves nothing, so it runs again next time.

## Reopening a memo

A saved row starts with the slot binding, branch, commit and generation
digest. The digest binds the layout number, program, producer and output
schema. The reader checks it before fetching the value or decoding any
dependencies. A different generation is a miss. The next save can replace
the row, or maintenance can retire it without opening its blobs.

The value travels with the canonical recorded reads, disclosure witnesses
and transitive recipe stamps, including children that read no rows. A
changed recipe version, changed output schema or removed declaration causes
a miss. Published readings also save their output coordinate, audience
and direct causal inputs. The home row tree indexes each published memo
under its branch, disclosure, output and direct inputs. Publication,
replacement, replay and retirement update the postings in the same row
batch. Explanations follow output postings, then named child results.
Batched impact follows input postings once for the union of the seeds
and their reachable fields. A stored field read and a child result at
that coordinate have distinct postings. Inspection checks the same recorded reads and
witnesses without loading the cached result. A stored list over
65,536 read units is corrupt, even if merging duplicates would shrink it.

Marks, spans and frontiers live only in memory. On the first plain read
after reopen, the host checks the stamps and compares all recorded reads
once. A valid result enters the branch graph without running a producer
or writing to media.

## Retiring durable entries

A durable entry is derived state, so a home may forget any of them. The
worker's maintenance turn retires a bounded number:

- entries another version of the program or of a producer wrote, including
  those that depend on one;
- entries of a deleted branch, or computed at a commit their branch no longer
  holds because its work was undone and replaced;
- the entries saved longest ago, while the home holds more than
  `MemoBudget::durable_rows` (65,536 by default).

The blob of a retired output is reclaimed by the same turn once nothing else
holds it. To retire entries yourself, call

```rust
let step = home.storage()
    .retire_memos_within_budget(MemoSweepLimits::new(1024, 4096))?;
```

until `step.more_remaining` is false: the home is then within its budget. The
limits are the entries examined and the commits of history read in one step,
the commit each entry names included, so allow more commits than entries. An
entry whose commit the second limit leaves undecided is kept until its age
retires it. Unusable entries go before old ones, and old before newer, among
the entries of one step, so a small step can retire an entry a little newer
than one it has not reached. The worker's steps and yours may overlap.

Retirement changes no authored row, commit or branch. A reading whose entry
is gone runs again, on a pin or isolated home opened before the retirement
too, and `produce_persisted` saves it again.
