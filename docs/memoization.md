# Memoized questions

## Installed questions

Attach `#[worth_query_host::question]` to the function or use `#[worth_query_decl::question]` for a manual binding and list it in `declare:`. Declare its typed question,
output and child questions. The host records the fields read on each path. A custom question derives
`WorthQuestion` and `WorthBinaryValue`. It includes every variable input in its binary
encoding (at most 4,096 bytes). With `#[worth(subject = item)]`, `about()` returns the id
of the `item: EntityRef<Item>` field. Without that attribute it returns `None`.
`EntityRef<Item>` already implements this contract for a single item. Naming
a subject grants no authority to read it.

```rust
use worth_query_ops::ReadHeadOpsExt;

#[worth_query_decl::question(name = "shop.price", question = EntityRef<Item>, output = u64)]
pub struct Price;

let (home, _) = builder.bind_recipe::<Price>(|c, item| {
    Ok(c.field(*item, Item::CENTS)?.present().ok_or_else(|| Error::not_found_entity(item.id()))?)
}).open()?;
let pin = home.session(reader)?.pin()?;
let price = pin.with_job(|job| job.ask::<Price>(&item))?;
```

Register exactly one implementation per declared question. Opening a home
with a missing or duplicate implementation returns `HOST_RECIPE_BINDING`.
Bump the producer version when the implementation, inputs or meaning changes.
The recipe must derive its answer from the question and the reads through
`Reads`. A clock, mutable capture or another snapshot would make reuse
unsound. Observational producers require a fresh occurrence.

## Asking and saving

A pin runs a managed job under the home's ceiling. For an explicit budget and
cancellation token, call `job.ask::<Price>(&item)?` inside a compute job.
To save the answer, give the job a writer from the same home.

```rust
use worth_query_ops::{OpsHome, ReadHeadOpsExt};

let writer = OpsHome::new(&home).memo_writer();
let job = pin.compute_job(budget, stop)?;
let (price, ledger) = job.run(|job| writer.persist_answer::<Price>(job, &item))?;
```

All three calls validate the same answers. A writer saves a complete set of
answers in one batch, without moving a branch head. It holds a weak reference
to the home. Read-only pins can use durable answers and keep new results in
memory. A plain read never saves a memo to disk.

For a reusable installed question, `pin.cached_answer::<Price>(&item)?`
returns `Some(reply)` only when the same pin can release that answer without
running any recipe. It checks dependencies in the same order as `ask` and
never joins a run in progress. If even one needed child would have to run,
the result is `None`, even if that child would return the same value.
If answers kept from different commits form a cycle, lookup also returns
`None`. Storage and release errors still propagate. A question requiring a fresh
occurrence is unsupported. Only `ReadHead` exposes this lookup, so recipes
cannot branch on cache state through `Reads`.

The result is specific to this reader and disclosure posture. Another
principal's saved answer cannot supply a hit, even with equal access.
`None` tells you nothing about whether a row exists or what it contains.
Keep cache state out of responses to other readers. A lookup can read
storage, update validation and eviction metadata, and affect diagnostic
counters. Hits count as reuse and can bring durable answers into memory.
A miss publishes no partial answers or hits and counts no recipe execution
or computation miss. Neither outcome writes a durable memo. Timing and
shared cache capacity are outside the disclosure guarantee.

The result distinguishes `Reply::Answered(output)` from
`Reply::Declined(refusal)`. A recipe returns a domain refusal with
`Err(Demanded::Refused(reason))`. Both alternatives have distinct digest
tags and can be reused. Host failures, cancellation and exhausted budgets
are errors. A stop encountered through `with_work` or a child ends the whole
request even if a recipe catches it and returns a value. Nothing staged by a
stopped request is published.

## Dependencies and ordered work

Declare `uses(Price)` before calling `c.ask::<Price>(&item)?` or
`c.ask_each::<Price>(&items)?`. Declare the fold before calling
`c.fold::<Mass>(root)?`. The confined view records the rows, fields,
incident edges, predicate windows and coverage it reads, including empty
results. Required outputs and stored answers retain their own evidence.
A published result uses the field declared by `publishes` and the question's
subject. Its causal inputs distinguish a direct field read from a child result.

Each invoked recipe charges work. Ordered batches group identical reusable
questions by first occurrence and run independent questions on the request's
workers. Every position still has a result and an ordered `Asked` edge.
Fresh occurrences stay distinct. A recursive demand for an active question
or a wait cycle is refused. Deep calls continue on fresh stacks under the
same work budget, cancellation state and worker admission.

Each parent records its direct observations and the ordered questions and
digests it received. Child observations stay on the child. After a change,
validation checks the parent's own observations and settles suspect children
in order. The first different answer sends the parent back to its recipe.
This lets it drop the rest of an obsolete route. An unchanged answer cuts off
recomputation but still carries current disclosure, method versions and
deadlines. Eviction costs validation or recomputation. It cannot certify a hit.
The release fence checks all observations before counting a hit or publishing.

A stored `WorthAnswer` has a stronger requirement. Its line must stand at
every intervening revision, including the history of each child. Changing a
child and then changing it back can retire an old answer even when a new ask
would return the same value. A draft's reliance is checked again at seal.

## Landing what a preview computed

```rust
use worth_query_ops::OpsPreviewExt;

let review = branches.review(ReviewTarget::Merge(work))?;
let shown = review.with_candidate(|head| {
    head.with_job(|job| job.ask::<Price>(&item))
})?;
review.commit(None, None)?;
```

Preview jobs use the settled candidate and cannot use a memo writer. The
home retains released preview answers in memory within `MemoBudget`. A
subsequent request, including one after landing, checks the actual observations
under the reader's current authority. A valid preview can replace a committed
answer invalidated by a child. A writer can then save it and its dependencies.
Reclaiming pages or reopening before landing can cost this reuse.

## Measuring work

From the operator's home, sample
`OpsHome::new(&home).diagnostics().question_stats::<Price>(&pin, Some(&item))?` before and
after a request. Use `None` for all questions under that disclosure posture
and relation epoch. Counting starts at the first sample. Use
`after.since(before)` to reject unrelated selections or resets. Inspect
`attempts` for preview executions, declines, stops and replays. Preview
work contributes no committed memo hits. For native paths and pairs use
`path_settlement` and `pair_settlement` on the same diagnostics handle.
These counters include work on hidden rows and belong only to the operator.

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
let step = OpsHome::new(&home)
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
too, and `MemoWriter::persist_answer` saves it again.
