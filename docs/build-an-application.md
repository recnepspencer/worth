# Build an application with WORTH

A program declares which rows, edits and questions exist. A home installs
the program on storage. A session acts as one principal on one branch.
Use the same typed question to read published state, a proposed change or
a pinned version. Publication is an explicit decision.

## Start with one dependency

In a workspace that provides WORTH, put `worth.workspace = true` under
`[dependencies]`. For a separate Cargo project, point the dependency at
the checkout and keep the dependency name `worth` for generated code.

```toml
[dependencies]
worth = { path = "../worth/crates/worth" }
```

Use `use worth::prelude::*;` in domain modules. Add `worth::open` at startup,
`worth::ops` in operator code and `worth::testing` in fixtures. Enable the
`http` feature for routes, `worker` for jobs and signed integrations (includes
HTTP), or `testing` for additional devtools. The RAM fixtures need no feature.

## Run a complete inventory program

Copy this block into `src/main.rs` and run `cargo run`. The two assertions
before publication are the important ones. They observe different quantities
for exactly the same item.

```rust
use std::sync::Arc;
use worth::prelude::*;
use worth::open::{CursorKey, HomeBuilder, HomeConfig};
use worth::testing::{ManualClock, RamDisk, RamMedia};

#[entity(name = "orders.item", key(number), edits(insert, set(quantity)))]
pub struct Item {
    pub number: u64,
    pub quantity: i64,
}

#[read(program = Orders, name = "orders.quantity")]
pub fn quantity(r: &Reads, item: EntityRef<Item>) -> Answer<i64> {
    r.at(item).quantity()
}

#[part(entities(Item), questions(Quantity))]
impl Inventory {}

#[role(name = "orders.clerk", main(Enter, Commit, Read, Write), Item(Read, Write))]
pub struct Clerk;

program! {
    pub struct Orders;
    name: "orders",
    parts: [Inventory],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let config = HomeConfig::new(HomeId::from_bytes([7; 16]), clock, CursorKey::new([9; 32]));
    let disk = RamDisk::new();
    let (home, _report) = HomeBuilder::<Orders>::new(RamMedia::new(&disk), config).open()?;
    let clerk = home.enroll("ada", Clerk)?;
    let s = home.session(clerk)?;
    let item = s.act(Item::insert(NewItem { number: 7, quantity: 2 }))?;
    let proposed = s.with(batch![Item::edit(item).quantity(4)])?;
    assert_eq!(proposed.read(Quantity { item })?, 4);
    assert_eq!(s.read(Quantity { item })?, 2);
    proposed.publish()?;
    assert_eq!(s.read(Quantity { item })?, 4);
    Ok(())
}
```

The fixed keys, manual clock and RAM disk make this a repeatable example.
For a persistent home, retain its home ID, cursor key and storage across
reopens. Provision identities through your authenticator. Enrollment is a
trusted setup operation. Keep the home out of request handlers that only
need a session. Both the branch grant and the row grant matter.

## Choose a declaration

| When you need | Write | What callers get |
|---|---|---|
| Stored state | `#[entity(name = "orders.item", key(number), edits(insert, set(quantity)))]` | `EntityRef<Item>`, `Item::at(7)?`, `NewItem`, field handles and the specified edits |
| An edge | `#[worth(fk(name = "orders.line_of", cross_context, handle = LineOf, inverse = lines))]` on `po: EntityRef<Order>` | A checked reference and the inverse traversal. Use `#[relation]` for a separate edge. |
| A command | `#[action(name = "orders.post", writes(Entry))]` on `fn post` | An input named `Post` and a transaction confined to its declared writes |
| One answer | `#[read(program = Orders, name = "orders.quantity")]` | A typed demand such as `Quantity { item }` with tracked dependencies |
| A collection | `#[listing(name = "orders.items", from = Item, ability = Read, order_by(number))] pub struct Items;` | A query for a disclosed page, usable live |
| A calculation | `#[worth(derived = "quantity * unit_price_cents")]` on a field, or a reduction across rows | A value maintained from declared inputs |
| A policy | `#[role]` for grants, `#[invariant]` for a candidate law, `#[gate]` for branch publication | Grants are assigned to people. Laws are checked on the candidate. |
| A reusable unit | `#[part(entities(Item), queries(Items), questions(Quantity))] impl Inventory {}` | A part installed by `program!` alongside other parts |

Use stable, unique declaration names. `program!` can instead list individual
declarations in `declare: [Item, Items, Quantity]`. Include each declaration
once. A read named `order_page` generates `OrderPage`. A function named
`draft_order` generates `DraftOrder`. The arguments after the read or draft
context become the input fields.

Use `Label<N>` or `BoundedString<N>` for bounded text, integer cents for money
and `Timestamp` for time. A key identifies a row. A list position does not.
For a compound key, declare `key(order_number, line)`. Deleting line 1 must
leave lines 2 and 9 addressable. Use `#[worth(sensitive)]` for protected
fields and `#[worth(written_by(Approve))]` to reserve a field for an action.
Omit derived and automatically initialized fields from generated insert inputs. A sensitive field alone still
needs a value on insert.

## Choose an operation

| Intent | Call on a session `s` |
|---|---|
| Commit immediately | `s.act(Item::edit(item).quantity(5))?` |
| Inspect a single action | `let (_, next) = s.with(Item::edit(item).quantity(5))?.settled()?;` |
| Inspect several edits atomically | `let next = s.with(batch![Item::edit(item).quantity(5)])?;` |
| Read the current answer | `s.read(Quantity { item })?` |
| Hold a coherent view across reads | `let pin = s.pin()?;` then `pin.row(item)?` or `pin.query(Items)?` |
| Keep an answer current | `let mut watch = s.watch(Quantity { item })?;` then `watch.frames()?.accept()?` |
| Inspect a commit or another branch | `s.at(pin.commit())?` or `s.branch("trial")?` |
| Request review | `let plan = s.plan(action)?;` then collect approvals before `s.execute(&plan, None)?` |

`next.read(Quantity { item })?` sees the settled proposal. Inspect
`next.written()` to get the staged result. Dropping the proposal discards
it. `next.publish()?` consumes it. If publication refuses because its basis or
authority changed, rebuild the proposal and show the new result before
publishing. A preview never reserves a successful commit.

When writing a custom action, take `&mut Draft<'_, Orders, Change>` and
return `Result<(), Error>` or an identity such as `EntityRef<Item>`. Use `d.read_field(item, Item::QUANTITY)?`,
`d.set(item, Item::QUANTITY, new_quantity)?` or `d.insert(row)?`.
A reusable part can take `&Tx<'_, Inventory, Change>` and use
`tx.row(item).get(Item::QUANTITY)?` and `.set(Item::QUANTITY, value)?`.
Name the field in `writes(Item::QUANTITY)`. Keep external work outside
the body because an attempt can be retried. Return a refusal to abandon
all writes in that attempt.

## Read exactly what this principal may see

For a field that may be hidden, return `Answer<Disclosed<i64>>` from a
read and use `r.at(item).cost().disclosed()`. Match `Present(value)`,
`Absent` and `Withheld` under `Disclosed`. Only `Absent` proves there is no
value. A missing row and an inaccessible row can have the same refusal.

A page contains disclosed rows. Summing the page answers “how much is on
this page?” A whole-group read answers “how much is in the order?” Match
`Whole::Known(value)` and `Whole::Undisclosed`. Never label a visible
subtotal as a whole. For a derived line price, keep the formula on the
line. Read the ordered rows, check a whole-group reduction's member count
against the rows, then sum the derived amounts with checked arithmetic.

For a watch, render `Live::Value(v)`. On `Live::Withdrawn`, clear the
previous value. Show `Live::Pending(_)` and `Live::Refused(_)` explicitly.
For a listing use `let mut page = s.live(Items, Pace::immediate())?;` and
`page.poll()?`. A pinned commit fixes the data version. It does not preserve
revoked access.

## Enforce a group floor in the transaction

This second program is independent of the inventory example. A posting
adds a signed amount. The action can inspect the total including its own
writes. The program enforces the floor for every candidate, including
edits through other actions and merges.

```rust
use worth::prelude::*;

#[entity(name = "ledger.account", edits(insert))]
pub struct Account { pub number: u64 }

#[derive(WorthEntity)]
#[worth(name = "ledger.entry", disclosed_with = Account, via = account)]
pub struct Entry {
    pub account: EntityRef<Account>,
    pub cents: i64,
}

#[derive(WorthReduction)]
#[worth(name = "ledger.balance", totals(Entry::CENTS by account), summary = ExactSum<i64>)]
pub struct Balance;

#[action(name = "ledger.post", writes(Entry))]
pub fn post(d: &mut Draft<'_, Ledger, Post>, account: EntityRef<Account>, cents: i64)
    -> Result<EntityRef<Entry>, Error>
{
    let entry = d.insert(Entry { account, cents })?;
    let staged = d.staged_total::<Balance>(account)?;
    if staged.sum() > 1_000_000 {
        return Err(Error::invariant_violation("ledger.limit", "credit limit exceeded"));
    }
    Ok(entry)
}

#[role(name = "ledger.teller", main(Enter, Commit, Read, Write),
       Account(Read, Write), Entry(Read, Write))]
pub struct Teller;

program! {
    pub struct Ledger;
    name: "ledger",
    declare: [Account, Entry, Balance, Post, nonnegative(Balance, "ledger.floor")],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::sync::Arc;
    use worth::open::{CursorKey, HomeBuilder, HomeConfig};
    use worth::testing::{ManualClock, RamDisk, RamMedia};

    let config = HomeConfig::new(HomeId::from_bytes([3; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(1))), CursorKey::new([4; 32]));
    let (home, _) = HomeBuilder::<Ledger>::new(RamMedia::new(&RamDisk::new()), config).open()?;
    let s = home.session(home.enroll("teller", Teller)?)?;
    let account = s.act(Account::insert(NewAccount { number: 7 }))?;
    s.act(Post { account, cents: 100 })?;
    assert!(s.act(Post { account, cents: 999_901 }).is_err());
    s.act(Post { account, cents: -100 })?;
    let zero = s.pin()?.commit();
    let err = s.act(Post { account, cents: -1 }).unwrap_err();
    assert!(err.invariant().is_some_and(|v| v.rule() == "ledger.floor"));
    assert_eq!(s.pin()?.commit(), zero);
    Ok(())
}
```

For `totals(Entry::CENTS by account)`, the account is both owner and key.
For a declared group with an additional pocket key, construct
`GroupRef::<Pockets>::new(account, (7,))` instead. Use an open, unordered,
signed sum of stored inputs. Inside a read use `r.total::<Balance>(account)?`.
A disclosed `ExactSum` has `.total()` returning an optional count and sum.
Inside the transaction `staged_total` exposes `.count()` and `.sum()`.
A separate read before the action can race with another writer. The credit
limit in this example is local to Post. The group floor protects every
write. Rows grouped by a reference across independent disclosure classes
can have a disclosed read total, but cannot use this transactional floor.

## Decide what undo means

| Scope | How to undo | What survives |
|---|---|---|
| Local sketch | Keep the draft inputs in the editor. Pop one input and restage the remaining batch from its basis. Drop a proposal to discard it. | No branch change or history entry |
| Gesture | `let sketch = s.begin_gesture()?;`, then `sketch.act(edit)?;` on each tick. Finish with `sketch.cancel()?` or `sketch.adopt(Some("Move bolt"))?`. | Adoption is one undo step. Dropping cancels. Keep labels public. |
| Named branch | `let trial = s.branches().create("trial")?;` then `s.branches().switch(trial)?;` before writing. | Independent committed history. Switching back leaves the trial intact. |
| Committed history | Undo from the head the user actually saw, or apply the inverse of a specific commit. | Undo moves through history. Revert lands another commit. |

For a history button, import `use worth::ops::OpsSessionExt;`. Capture
`let shown = s.durable_shown()?;`, render from `shown.pin()` and retain
`let seen = shown.head().position();`. Page through the disclosed log
separately with `s.history().commit_log(None, 20)?`. Call
`s.history().undo(seen)?` or `s.history().redo(seen)?`. Refresh the shown
head after a move. On `HistoryStep::ChoiceRequired(lines)`, show the
choices and call `s.history().redo_line(seen, line)?` with the chosen line.
On a stale head, refresh before trying again. For a shared history where
later edits must survive, use `s.branches().revert_commit(commit)?`.
Principal grants and effect records belong to the home and do not rewind.

Grant `Fork` to branch authors and `Merge` on the destination to landers.
Switch to the destination first, for example `s.branches().switch(MAIN)?`.
Inspect `s.branches().review(ReviewTarget::Merge(trial))?`. An unprotected
clean merge can use `s.branches().merge_branch(trial, None, None)?`.
Resolve conflicts or satisfy the branch's review policy before retrying
a refused merge. Compare disclosed versions with `after.diff(&before)?`
where both values are `World`s.

For a derived precedence dispute, distinguish target/source order from
the order of the two endpoints. A check that did not run cannot prove
clearance. The prelude provides all three types used here.

```rust
use worth::prelude::*;

let choice = DerivedChoice::from(Side::Source);
assert_eq!(choice, DerivedChoice::SourceBeforeTarget);
let check: Result<CheckVerdict, Unproduced> = Ok(CheckVerdict::NotRun);
assert!(!matches!(check, Ok(CheckVerdict::Pass)));
```

A producer can return `Unproduced::Refused(reason)` for a domain refusal
or `Unproduced::Stopped(stop)` when computation stopped.

## Handle producer reads and weak references

A direct read of a live row outside the subject's disclosure class stops
settlement with `OutsideClass`, even if the producer catches the error.
Use a declared projection to cross classes. Protect the consuming output
at least as strictly as its upstream inputs. Only `MissingRow` permits a
fallback. A scoped name outside the authorized scope has no match.
For a ranked predecessor, an absent input or an in-class input without a
direct edge gives an empty answer. A live input outside the class stops
settlement even when there is no edge.

A required producer may consume a `weak_ref` only as a scalar entity
reference, optionally wrapped in `Option`. Assembly rejects composite
inputs that hide targets. The checks include group keys and both
endpoints of component links. A branch target must be visible to the
writer or already created in the draft. Hidden and unborn targets both
return `HOST_NOT_FOUND` on write. A stored reference can outlive a deleted
branch target, producing a genuine miss on read. A Home target must exist
in shared storage and stays held while a branch references it.

## Inspect commit work as an operator

Subscribe with `worth::ops::OpsHome::new(&home).diagnostics().subscribe_transactions()?`
before editing. Use `session.observe_publication(...)` to capture the
receipt and match its commit ID to an event from `feed.poll()?`.
The event's optional `work` holds a `worth::ops::CommitWork` for the sealed
submission. Inspect `authored_writes`, `producers_run` by name, `executions()`,
`derived_rows_changed`, `rows_read`, `spatial_probes`, `pair_checks` and
`global_scans`. For a local edit, check `work.global_scans == 0`. A missing
event or report means the work is unknown. Keep this telemetry out of
session responses because it includes hidden rows and producers.

## Follow generated rows across a split or merge

Use an ordinary `EntityRef` for a stable row. Use `FollowRef` for a user's
selection of an emitted row, such as a dimension attached to a face.
These fragments assume an existing owner `Part`, its row emitter `rows`
and a `Dimension` with a `part: EntityRef<Part>` field.

```text
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
#[worth(name = "drawing.face_key", version = 1, life = owner)]
pub struct FaceKey(pub u64);

#[derive(WorthEntity)]
#[worth(name = "drawing.face", disclosed_with = Part, via = part, emitted, key(FaceKey))]
pub struct Face { pub part: EntityRef<Part>, pub depth: i64 }

// In Dimension
#[worth(follows, within = part)]
pub face: FollowRef<Face>,

// During one regeneration
rows.put(FaceKey(1), left)?.split_from(FaceKey(0))?;
rows.put(FaceKey(2), right)?.split_from(FaceKey(0))?;

// In a later regeneration
rows.put(FaceKey(3), joined)?.merged_from([FaceKey(1), FaceKey(2)])?;
```

Keep surviving keys stable. Use the `Slot` returned by `rows.put(...)?` to
describe how a name survives regeneration.

- `Slot::kept_from` moves one keeper's name to a new key.
- `Slot::merge_keeping` preserves the keeper's name and redirects only
  the departing keys you list.
- `Slot::renewable_birth` takes a stable occurrence key. Supply it at
  first birth and repeat it to restore an omitted root under a new key.
  A consumed root starts a new life.

Save `pin.follow(face_id)?` as the selection. Resolve it with
`pin.followed(dimension_id, Dimension::FACE)?`.

- `Followed::Live(id)` gives one usable successor.
- `Followed::Broken { candidates }` requires a choice. Show the disclosed
  candidates and call `d.repair(dimension_id, Dimension::FACE, candidate)?`
  in an action with that field in its write set. Never pick the first.
- `Followed::Retired` means no survivor. `Followed::Withheld` means the
  caller cannot see the answer.

List outstanding problems with `pin.broken(Dimension::FACE, part)?`.
In a release action, `draft.unbroken(Dimension::FACE, part)?` checks one
field. Use `draft.require_all_unbroken(owner)?` to check every registered
`#[worth(follows)]` field for its immediate disclosure owner, both now and
at publication. Pass `part` here. If a dimension belongs to a sheet inside
a drawing, pass the sheet. A table with no matching obligations returns
`HOST_UNSUPPORTED`.

The action requires an installed policy declaring `AllFollows`. Assembly
installs one automatically for followed fields if none declares it.
To enforce the gate on updates to a protected branch, including
fast-forwards, list `gates(AllFollows)` in that branch's `WorthPolicy`.
Creating a fork does not run this gate.

## Ask a worker and admit the reply

Enable `features = ["worker"]` and import `use worth::worker;`. A
`#[read]` answers locally. A worker-backed `#[question]` computes a
disclosed input, records its evidence and gives the worker one answer
to supply. Keep the input small. In this fragment `Shop` has an `Order`
with a `number: u64`. Define `OrderNumber` and `Ack` as named
`WorthBinaryValue` structs with a public `number: u64`. Define `Reject`
as a named `ProducerRefusal` enum with a `WrongOrder` variant carrying
`#[worth(say = "order mismatch")]`. `SYNC` is a purpose granted to the agent, for example `const SYNC: PurposeId = PurposeId::new(51);`.

```text
#[question(name = "shop.handoff", about = Order,
    answered_by = worker(row = Sync, name = "shop.sync", field = order,
        value = Ack, job = SendOrder, destination = 71, operation = 1, purpose = SYNC),
    lease = "60s", attempts = 3)]
pub fn handoff(r: &Reads<'_, Shop, Handoff>, id: &EntityRef<Order>)
    -> Result<OrderNumber, Demanded<Reject>>
{
    Ok(OrderNumber { number: r.at(*id).number().map_err(Error::from)? })
}

#[admit(for = Sync)]
pub fn admit_ack(asked: &OrderNumber, ack: &Ack, _: &UploadedParts<'_, Sync>, _: &Work)
    -> Result<(), AnswerRejection<Reject>>
{
    if asked.number != ack.number {
        return Err(AnswerRejection::refused(Reject::WrongOrder));
    }
    Ok(())
}
```

1. Include `Sync` in the part's `entities(...)` and `Handoff, AdmitAck` in
   `questions(...)`. In `program!`, include `resources: [worker::JobDispatcher<Shop>]`,
   `records: [worker::JobRun]` and `effects: [worker::JobDispatch<SendOrder>]`.
2. On the home builder call `.provide_from(worker::JobDispatcher::open)`
   before `.open()?`. Open `worker::JobHost::open(home.clone(), lease_key)?`
   for the trusted dispatcher. Both requester and purpose-bound agent
   need access to all inputs.
3. Include `Handoff` in the action's `writes(...)`. Call
   `let (answer, job) = d.ask::<Handoff>((order, authority))?;` with
   `worker::JobAuthority::Workload(agent)` for a workload principal. The edit and dispatch commit together.
4. Pass the leased frame to the external process on private stdin with
   the loopback custody address as its first argument. Its `main` returns
   `Result<(), Box<dyn std::error::Error>>`. For an echo worker the body is
   `worker::serve::<SendOrder>(|job| Ok(Ack { number: job.question().number }))`.
   For long work use `job.checkpoint()?` and report progress.
5. Validate the reply in the admission callback. A changed input or lost
   authority can invalidate the job. Read the current result in a read
   with `r.at(order).current::<Sync>()?`. For an action that relies on
   it, bind `let current_ack = d.read_answer(answer)?;` and check its fields
   in that transaction. A cached display value cannot authorize a write.

## Collect a quorum over a specific review

For a period close, define `#[read]` on `close_case_of(r, period)` returning
an `Answer<CloseCase>` with the state, run, quote and deadline reviewers
will see. Include the read in the program. Attach the rule to the action
with the same `period` subject.

```text
pub const TWO_OFFICERS: QuorumExpr = QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN.saturating_add(1),
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[action(name = "fund.close", subject = period, writes(AccountingPeriod::STATE),
         quorum(TWO_OFFICERS, reviewing = close_case_of))]
// fn close_accounting_period(d, period, signoff) ...

let plan = desk.plan(CloseAccountingPeriod { period, signoff })?;
let case_for_review = plan.review()?;
first.branches().approve(plan.proposal()?)?;
second.branches().approve(plan.proposal()?)?;
let readiness = desk.branches().approval_readiness(plan.proposal()?)?;
desk.execute(&plan, None)?;
```

Use different authorized reviewer sessions. Present the same case to both.
The action must check the signoff belongs to this period and still approves
it. Bind evidence explicitly, for example `let _current_run = d.read_answer(run)?;`
and `let deadline = d.read_field(quote, DealerQuote::EXPIRES_AT)?;`.
Require the deadline to exist and enforce time validity at landing if the
business rule requires it. Reading a timestamp alone proves no time condition.
Refresh a changed case and collect fresh votes. For an action declared
`basis = reviewed`, take `let reviewed_head = s.review_position()?;` when
reviewing the data and plan with `s.plan((&reviewed_head, idempotency_key, action))?`.

## Expose a small HTTP API

Enable `features = ["http"]`. Add the `Items` listing to the inventory part.
Append this block **inside** `program!` after the authorization comma.
Here `ChangeQuantity` is an installed action taking `item` and `quantity`.

```text
expose Api at "/v1" {
    read Items => "items",
    act ChangeQuantity => "items/{item}/quantity",
}
```

- Mount `Api::router()?` with
  `worth::http::WorthHttpServer::new(home.clone(), Api::router()?, auth, worth::http::HttpLimits::default())?`.
  Supply an authenticator that resolves the real principal. Only listed
  operations become routes. Read routes take a listing or a row-valued read.
- GET `/v1/items` for a page. Use `Accept: text/event-stream` on that
  path for SSE. The generated live endpoint supplies `ssePath` and
  `decode`. Pass each event's `data` to the decoder and handle withdrawals.
- POST `{"quantity":4}` to `/v1/items/{item}/quantity`. Encode the entity
  ID as unpadded base64url of its 16 little-endian bytes. Do not repeat
  path values in the body. For quorum actions append `/plan`, `/approve`
  and `/execute`. Show the returned review and send the original payload
  with its digest to approve and execute.
- Generate TypeScript with `let bundle = Api::typescript()?;` and
  `bundle.sync_dir("generated")?;`. In CI run `bundle.verify_dir("generated")?;`.
  The adapter supplies authentication and forwards generated headers.
  Preserve wide integers as `bigint`. Handle server problems separately
  from decode failures. `Api::openapi()?` and `Api::wire_contract()?` give
  the API description and a deterministic contract for compatibility checks.

## Keep supplier boundaries intact (S8)

Test two worlds that differ only in a supplier's hidden facts. For the
same other supplier, compare disclosed rows, refusal details, totals,
live frames and exported bytes. A hidden change must not create a visible
count, a diagnostic naming the hidden row or a notification revealing it.

- Assign separate scopes and issue grants to each supplier. Read and
  watch through each supplier's own session. Exercise revocation while a
  view is open. Use `Whole::Undisclosed` when the whole group is unavailable.
- For a clash between parts, use a `WorthSettledRow` with
  `key(left, right), witnessed_by(left, right)` and a `WorthPairProducer`
  over declared indexes. Both endpoints govern visibility. Read
  `pin.pairs::<FindNear>(PairQuery::Left(part))?` and call `.complete()`.
  On failure, `.into_parts()` returns decided rows and gaps. An empty
  result with gaps cannot certify clearance.
- A `#[worth(public_projection)]` releases a fact to readers of linked
  rows. They can learn the link, the projected value and its changes.
  Release only fields every such reader may know. Keep sensitive detail
  separate and operator diagnostics out of the supplier response.
- Test the same read on a proposal, after publication and after reopen.
  Include sparse keys, a hidden first or last member, a stale approval,
  a broken reference and a withdrawn worker answer. Check both the
  visible response and the absence of unintended writes.
