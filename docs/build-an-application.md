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
Each expandable example below runs independently in `src/main.rs`. When
copying from Markdown, omit rustdoc harness lines beginning with `# `.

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
Use `key(order_number, line)` on a standalone row. A `disclosed_with`
child inherits its owner's disclosure and cannot add that standalone key.
Keep a sparse position field for ordering and retain the child's returned ID.
Use `#[worth(sensitive)]` for protected fields and
`#[worth(written_by(Approve))]` to reserve a field for an action.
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
| Check a reusable installed question without running a recipe | [`ReadHead::cached_answer`](memoization.md#asking-and-saving) returns an optional reply, including a declared refusal |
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

## Stage an upload after checking for a retry

Use `prepared = T` when an action needs work derived from its input and
the head it will change. The handler takes the draft, any `with` resources
in declaration order, a shared `&T`, then the ordinary input fields.
Only the ordinary fields go in the action struct. Include every caller
choice there, such as a content digest when the caller supplies the bytes.

```rust
# use worth::prelude::*;
# #[entity(name = "files.document")]
# pub struct Document { pub revision: u64, pub body: Option<BlobField<InlineBytes<256>>> }
# program! {
#     pub struct Files;
#     name: "files",
#     declare: [Document, Attach],
#     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
# }
#[action(name = "files.attach", writes(Document), prepared = StagedBlobId)]
pub fn attach(d: &mut Draft<'_, Files, Attach>, ticket: &StagedBlobId,
              doc: EntityRef<Document>) -> Result<(), Error> {
    d.attach_blob(doc, Document::BODY, *ticket)
}

fn save(s: &Session<Files>, doc: EntityRef<Document>, key: IdempotencyKey)
    -> Result<(), Error>
{
    let plan = s.plan(Attach { doc })?.keyed(key);
    s.execute_prepared(&plan, |shown| {
        let revision = shown.pin().view(doc)?.revision;
        let mut upload = s.upload_blob()?;
        upload.push(&revision.to_le_bytes())?;
        upload.commit()
    })
}
```

For a reviewed action use `s.plan((shown.head(), key, input))?`.
After checking authority, a matching receipt replays even if the branch
has moved. A conflict, a busy or retired key, or a stale review on a miss
skips preparation. On a miss the claim spans preparation and publication.
The callback runs outside the transaction. A fresh transaction sees the
new ticket and refuses a moved head, including for unkeyed plans.
Preparation can run again after failure. Keep it safe to retry and release
unused tickets with `worth::platform::host::BlobUpload::abort_staged` when appropriate.

For inspection use `s.with_prepared(&plan, prepare)?` or, for an ordinary
action, `s.with((&plan, None))?`. Both accept latest and reviewed plans.
An unkeyed review needs `s.plan((shown.head(), input))?.require_query(condition)`.
Match `proposal.inspect(|made, world| ...)?` on `Proposal::Settled(answer, next)`
or `Proposal::Answered(made)`. A replay skips preparation and inspection.
Drop `next` to free the key or call `next.publish()?` to land the inspected
settlement once. Even an undo back to the same commit invalidates it.

When confirmation comes later, use `let (made, delivery) = next.publish_observed()?;`.
For `Some(Delivery::Published(receipt))`, save `receipt.head()` as the exact
published position and `receipt.stamp()` as its WAL stamp. This works after
`observe_delivery` has returned. An unchanged action has no delivery.

To compose edits in one transaction, declare `writes_from(Child)` on the
parent. Call `draft.subaction(child)?` for an ordinary child or
`draft.subaction_prepared(child, &value)?` for a prepared child. Derive the
value during the parent's preparation. Each child checks its own authority.
Catching a child refusal still prevents the whole transaction from committing.

Quorum requires a latest action. Neither quorum nor fresh authentication
can authorize a prepared value, even through nested subactions.

## Read exactly what this principal may see

For a field that may be hidden, return `Answer<Disclosed<i64>>` from a
read and use `r.at(item).cost().disclosed()`. Match `Present(value)`,
`Absent` and `Withheld` under `Disclosed`. Only `Absent` proves there is no
value. A missing row and an inaccessible row can have the same refusal.

A page contains only disclosed rows. For an order total, reduce stored
line amounts. Compute each amount with checked multiplication on insert.
`r.total::<Total>(order)?` returns `Whole<ExactSum<i64>>`. Match
`Whole::Known(sum)` before calling `sum.total()`, which returns
`Some((count, cents))` with an `i128` sum, or `None` on count overflow.
`Whole::Undisclosed` must never display as zero.

### Give a vendor exactly one order

In `#[role]`, `order(Read)` names the role's `order: EntityRef<Order>`
field. `Order(Read)` would grant the entire placement scope. Enroll
`Vendor { order: a }` without any broader row grant. The vendor can total
A's lines but cannot read its sensitive margin or even tell that B is empty.

For a watch, `poll()?` accepts one turn. In this synchronous check the
hidden edit yields `Live::Pending(None)` (no new value or scheduled wake).
The visible edit proves the watch is still live. Run both worlds with
different hidden margins.

<details>
<summary>Run the scoped grant, 717-cent total and five-line watch check</summary>

```rust
use std::sync::Arc;
use worth::open::{CursorKey, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth::prelude::*;

#[entity(name = "po.order", key(number), edits(insert, set(version, margin)))]
pub struct Order {
    pub number: u64,
    pub version: u64,
    #[worth(sensitive)]
    pub margin: i64,
}

#[derive(WorthEntity)]
#[worth(name = "po.line", disclosed_with = Order, via = order)]
pub struct Line {
    pub order: EntityRef<Order>,
    pub position: u64,
    pub cents: i64,
}

#[derive(WorthReduction)]
#[worth(name = "po.total", totals(Line::CENTS by order), summary = ExactSum<i64>)]
pub struct Total;

#[action(name = "po.add", writes(Line))]
pub fn add(d: &mut Draft<'_, Shop, Add>, order: EntityRef<Order>, position: u64,
           quantity: i64, price: i64) -> Result<(), Error> {
    let cents = quantity.checked_mul(price)
        .ok_or_else(|| Error::invariant_violation("po.price", "price overflow"))?;
    d.insert(Line { order, position, cents })?;
    Ok(())
}

#[read(program = Shop, name = "po.bill")]
pub fn bill(r: &Reads, order: EntityRef<Order>) -> Answer<Whole<ExactSum<i64>>> {
    r.total::<Total>(order)
}

#[read(program = Shop, name = "po.margin")]
pub fn margin(r: &Reads, order: EntityRef<Order>) -> Answer<Disclosed<i64>> {
    r.at(order).margin().disclosed()
}

#[read(program = Shop, name = "po.revision")]
pub fn revision(r: &Reads, order: EntityRef<Order>) -> Answer<u64> {
    r.at(order).version()
}

program! {
    pub struct Shop;
    name: "po",
    declare: [Order, Line, Total, Add, Bill, Margin, Revision],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[role(name = "po.buyer", main(Enter, Commit, Read, Write), Order(Read, Write, ReadSensitive))]
pub struct Buyer;

#[role(name = "po.vendor", main(Enter, Read), order(Read))]
pub struct Vendor { pub order: EntityRef<Order> }

fn shop() -> Result<(Home<Shop>, Session<Shop>, EntityRef<Order>), Box<dyn std::error::Error>> {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let config = HomeConfig::new(HomeId::from_bytes([1; 16]), clock, CursorKey::new([7; 32]));
    let (home, _) = HomeBuilder::<Shop>::new(RamMedia::new(&RamDisk::new()), config).open()?;
    let buyer = home.session(home.enroll("buyer", Buyer)?)?;
    let order = buyer.act(Order::insert(NewOrder { number: 1, version: 1, margin: 0 }))?;
    Ok((home, buyer, order))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (home, buyer, a) = shop()?;
    let b = buyer.act(Order::insert(NewOrder { number: 2, version: 1, margin: 0 }))?;
    for (position, quantity, price) in [(10, 3, 101), (20, 2, 207)] {
        buyer.act(Add { order: a, position, quantity, price })?;
    }
    let vendor = home.session(home.enroll("vendor-a", Vendor { order: a })?)?;
    let Whole::Known(sum) = vendor.read(Bill { order: a })? else { return Err("hidden total".into()) };
    assert_eq!(sum.total(), Some((2, 717_i128)));
    assert_eq!(vendor.read(Margin { order: a })?, Disclosed::Withheld);
    assert_eq!(buyer.read(Bill { order: b })?, Whole::Known(ExactSum::empty()));
    assert_eq!(vendor.read(Bill { order: b })?, Whole::Undisclosed);
    assert!(vendor.read(Revision { order: b }).is_err());
    assert!(vendor.act(Order::edit(a).version(2)).is_err());

    for hidden in [432101, 876509] {
        let (home, buyer, order) = shop()?;
        let vendor = home.session(home.enroll("vendor-a", Vendor { order })?)?;
        let mut watch = vendor.watch(Revision { order })?;
        assert_eq!(watch.poll()?, Live::Value(1));
        buyer.act(Order::edit(order).margin(hidden))?;
        assert_eq!(watch.poll()?, Live::Pending(None));
        buyer.act(Order::edit(order).version(2))?;
        assert_eq!(watch.poll()?, Live::Value(2));
        assert_eq!(buyer.read(Margin { order })?, Disclosed::Present(hidden));
        assert_eq!(vendor.read(Margin { order })?, Disclosed::Withheld);
    }
    Ok(())
}
```

</details>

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
head after a move. On `HistoryStep::ChoiceRequired(offers)`, display each
offer's `line()` and `kind()`. Keep the chosen offer and pass it to
`s.history().redo_to(&offer)?`. A `RedoKind::NextGroup` replays one group.
`RedoKind::AlreadyAhead` switches to the offered head without writing.
To carry a durable choice across processes, send `offer.to_wire()?.to_string()`,
parse it as `worth::platform::host::RedoWire` and use `RedoOffer::from_wire`.
WORTH checks both heads and the caller's permissions on use.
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
Use `session.observe_delivery(...)` to distinguish a new publication from
a keyed replay carrying the original WAL stamp, issue time and effect IDs.
The event's optional `work` holds a `worth::ops::CommitWork` for the sealed
submission. Inspect `authored_writes`, `producers_run` by name, `executions()`,
`derived_rows_changed`, `rows_read`, `spatial_probes`, `pair_checks` and
`global_scans`. For a local edit, check `work.global_scans == 0`. A missing
event or report means the work is unknown. Keep this telemetry out of
session responses because it includes hidden rows and producers.

## Follow generated rows across a split or merge

Use `pin.follow(face_id)?` to capture a selection. Declare `emits(Face)` on
the producer. Pass only the payload in `NewFace`. Here `rows.put` supplies
the part owner and returns a `Slot<Face>`. This example advances one stage at a
time, moving a name, splitting it, then merging the pieces with a keeper.
For a renewable root, repeat its birth occurrence after omission. A
consumed root starts a new life.

`FacePick` belongs to the part. A dimension belongs to a sheet inside a
drawing. Its `within = part` uses a checked cross-context link to the face
owner. The public projection deliberately releases the face number.
`AllFollows` checks the dimension on its immediate owner, so release calls
`draft.require_all_unbroken(sheet)?`. Passing the drawing would give
`HOST_UNSUPPORTED` because it has no such obligations.

<details>
<summary>Run the face producer, nested sheet release and commit work check</summary>

```rust
use std::sync::Arc;
use worth::open::{CursorKey, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth::ops::{CommitWork, OpsHome};
use worth::prelude::*;

#[entity(name = "cad.part", edits(insert, set(stage)))]
pub struct Part { pub stage: u64 }

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
#[worth(name = "cad.face_key", version = 1, life = owner)]
pub struct FaceKey(pub u64);

#[derive(WorthEntity)]
#[worth(name = "cad.face", disclosed_with = Part, via = part, emitted, key(FaceKey))]
pub struct Face {
    pub part: EntityRef<Part>,
    #[worth(public_projection)]
    pub number: u64,
}

#[listing(name = "cad.faces", from = Face, ability = Read, order_by(number))]
pub struct Faces {}

#[settle(name = "cad.build", reads(Part::STAGE), emits(Face))]
pub fn build(r: &mut ProducerReads<'_, Build>, part: EntityRef<Part>, rows: &mut RowSet<Build>)
    -> Result<u64, Unproduced>
{
    let stage = r.read_field(part, Part::STAGE)?;
    let mut put = |number| rows.put(FaceKey(number), NewFace { number });
    match stage {
        0 => {
            let root: Slot<Face> = put(0)?;
            root.renewable_birth(&FaceKey(99))?;
        }
        1 => put(1)?.kept_from(FaceKey(0))?,
        2 => {
            put(2)?.split_from(FaceKey(1))?;
            put(3)?.split_from(FaceKey(1))?;
        }
        3 => put(4)?.merge_keeping(FaceKey(2), &[FaceKey(3)])?,
        _ => {}
    }
    Ok(stage)
}

#[entity(name = "cad.pick", disclosed_with = Part)]
pub struct FacePick {
    pub part: EntityRef<Part>,
    #[worth(follows)]
    pub face: FollowRef<Face>,
}

#[entity(name = "cad.drawing")]
pub struct Drawing { pub revision: u64 }

#[entity(name = "cad.sheet", disclosed_with = Drawing)]
pub struct Sheet { pub drawing: EntityRef<Drawing> }

#[derive(WorthEntity)]
#[worth(name = "cad.dimension", disclosed_with = Sheet, via = sheet)]
pub struct Dimension {
    pub sheet: EntityRef<Sheet>,
    #[worth(fk(name = "cad.measures", cross_context, on_delete = block, target_ability = Read))]
    pub part: EntityRef<Part>,
    #[worth(follows, within = part)]
    pub face: FollowRef<Face>,
}

#[action(name = "cad.measure", writes(FacePick, Drawing, Sheet, Dimension))]
pub fn measure(d: &mut Draft<'_, Design, Measure>, part: EntityRef<Part>, face: FollowRef<Face>)
    -> Result<(EntityRef<FacePick>, EntityRef<Sheet>, EntityRef<Dimension>), Error>
{
    let pick = d.insert(FacePick { part, face })?;
    let drawing = d.insert(Drawing { revision: 0 })?;
    let sheet = d.insert(Sheet { drawing })?;
    let dim = d.insert(Dimension { sheet, part, face })?;
    Ok((pick, sheet, dim))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "cad.waiver")]
pub enum Waiver { Split }

#[gate(name = "cad.no_split", on = Part, reasons("split"), bypassable_by = Waiver::Split)]
pub fn no_split(_: &Landing, rows: ScopeRows<'_, Part>) -> Result<(), Violation> {
    for row in rows.iter() {
        if row.exists() && row.get(Part::STAGE)? == 2 {
            return Err(Violation::with_subject("split", row.id()));
        }
    }
    Ok(())
}

#[derive(WorthPolicy)]
#[worth(name = "cad.clean", gates(AllFollows, NoSplit))]
pub struct Clean;

#[derive(WorthBranch)]
#[worth(name = "release", policy = Clean)]
pub struct ReleaseBranch;

#[action(name = "cad.release", writes(Drawing::REVISION))]
pub fn release(draft: &mut Draft<'_, Design, Release>, sheet: EntityRef<Sheet>) -> Result<(), Error> {
    draft.require_all_unbroken(sheet)?;
    let drawing = draft.read_field(sheet, Sheet::DRAWING)?
        .ok_or_else(|| Error::not_found_entity(sheet.id()))?;
    draft.set(drawing, Drawing::REVISION, 1)
}

program! {
    pub struct Design;
    name: "cad",
    declare: [Part, Face, Faces, Build, FacePick, Drawing, Sheet, Dimension, Measure, Waiver, Clean, ReleaseBranch, Release],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[role(name = "cad.designer", main(Enter, Commit, Read, Write), Part(Read, Write), Drawing(Read, Write))]
pub struct Designer;

fn only_face(pin: &ReadHead<Design>) -> Result<EntityRef<Face>, Box<dyn std::error::Error>> {
    let page = pin.query(Faces {})?;
    let [face] = page.rows() else { return Err("expected one face".into()) };
    Ok(face.id()?)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let config = HomeConfig::new(HomeId::from_bytes([1; 16]), clock, CursorKey::new([7; 32]));
    let (home, _) = HomeBuilder::<Design>::new(RamMedia::new(&RamDisk::new()), config).open()?;
    let s = home.session(home.enroll("designer", Designer)?)?;
    let part = s.act(Part::insert(NewPart { stage: 0 }))?;
    let pin = s.pin()?;
    let original = only_face(&pin)?;
    let (pick, sheet, dim) = s.act(Measure { part, face: pin.follow(original)? })?;
    s.act(Part::edit(part).stage(1))?;
    let kept = only_face(&s.pin()?)?;
    assert_eq!(s.pin()?.followed(pick, FacePick::FACE)?, Followed::Live(kept));
    let feed = OpsHome::new(&home).diagnostics().subscribe_transactions()?;
    let (_, receipt) = s.observe_publication(|s| s.act(Part::edit(part).stage(2)))?;
    let event = feed.poll()?.map_err(|_| "feed lagged")?.pop().ok_or("missing event")?;
    assert_eq!(event.commit, receipt.ok_or("missing receipt")?.commit());
    let work: &CommitWork = event.work.as_deref().ok_or("missing report")?;
    assert!(work.producers_run.get("cad.build").is_some_and(|n| *n > 0));
    assert_eq!(work.global_scans, 0);
    assert_eq!(s.pin()?.broken(Dimension::FACE, sheet)?, [dim]);
    let err = s.act(Release { sheet }).err().ok_or("released broken sheet")?;
    assert_eq!(err.spec().gate_reason, Some("broken_reference"));
    s.act(Part::edit(part).stage(3))?;
    let pin = s.pin()?;
    let joined = only_face(&pin)?;
    assert_eq!(pin.followed(pick, FacePick::FACE)?, Followed::Live(joined));
    assert_eq!(pin.followed(dim, Dimension::FACE)?, Followed::Live(joined));
    s.act(Release { sheet })?;
    Ok(())
}
```

</details>

Resolve a pick with `pin.followed(pick, FacePick::FACE)?`. For
`Followed::Broken { candidates }`, show the disclosed options and use
`draft.repair(pick, FacePick::FACE, chosen)?` in an action declaring
`writes(FacePick::FACE)`. Never select a candidate automatically.
`Retired` means there is no survivor. `Withheld` hides the answer.

For a selection the user can leave empty, declare `face: Option<FollowRef<Face>>`
with either `#[worth(follows)]` or `#[worth(follows, within = part)]`. This
also works in a structural class. Pins, generated cursor getters such as
`face_followed()`, and `reads.followed` return `Option<Followed<EntityRef<Face>>>`.
A disclosed empty selection returns `None`. A hidden answer returns
`Some(Followed::Withheld)`, with no candidates or count.

Use `draft.set(pick, FacePick::FACE, Some(selection))?` to assign a live
selection or replace a retired one. Use `draft.repair` only to choose a
current split candidate. Clearing with `draft.set(pick, FacePick::FACE, None)?`
removes the obligation, even after a split or retirement. Empty fields pass
the release checks and are omitted from `pin.broken`.

A settled producer reading a `within` pick must read it on its own subject.
Its scalar output and downstream scalar outputs require sight of the linked
owner. Row and link emissions cannot carry that additional disclosure check.

To check just one field, call `draft.unbroken(Dimension::FACE, sheet)?`.
The release action requires an installed policy declaring `AllFollows`. Assembly
installs one automatically for followed fields if none declares it.
To enforce the gate on updates to a protected branch, including
fast-forwards, list `gates(AllFollows)` in that branch's `WorthPolicy`.
Creating a fork does not run this gate.

On `release`, `bypassable_by = Waiver::Split` lets a principal holding that
domain ability on the branch waive `NoSplit`. The commit records the waiver.
`AllFollows` still blocks broken picks. Omit `bypassable_by` to require the
row gate for everyone.

For a hand-written `WorthGate`, import `PolicyGate` and `BranchGateDecl` from
`worth::platform`. Implement `PolicyGate` with
`const GATE: BranchGateDecl = BranchGateDecl::of::<Self>().bypassable_by(Waiver::Split.id());`.
List the concrete type directly, for example `gates(AllFollows, StageLimit<3>)`.
The policy uses each type’s `GATE` declaration.

## Ask a worker and admit the reply

Enable `features = ["worker"]`. A `#[question]` records the inputs a
worker may see. The action takes a `Principal` and builds
`JobAuthority::Workload(agent.into())` inside the draft. Dispatch is
external work, so omit `effect = pure`. Give the agent a branch grant and
bind its order grant to the job purpose. The trusted host signs the lease,
then verifies it before accepting the declared reply value. Here `Reply`
is the application's own binary record. Derive `Clone` and `Debug` on
the refusal along with `ProducerRefusal`.

<details>
<summary>Run one dispatch, admission and stale-on-edit check</summary>

```rust
# #[cfg(feature = "worker")] mod example {
use std::sync::{mpsc, Arc};
use worth::open::*;
use worth::prelude::*;
use worth::worker::{HomeWorkerBuilder, HybridSigningKey, JobAuthority, JobDispatch,
    JobDispatcher, JobHost, JobRun, MasterKey, SecretBinding};

const SYNC: PurposeId = PurposeId::new(51);

#[entity(name = "shop.order", edits(insert, set(number)))]
pub struct Order { pub number: u64 }

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "shop.number")]
pub struct OrderNumber { pub number: u64 }

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "shop.reply")]
pub struct Reply { pub number: u64 }

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "shop.reject")]
pub enum Reject {
    #[worth(say = "order mismatch")]
    WrongOrder,
}

#[question(name = "shop.handoff", about = Order,
    answered_by = worker(row = Sync, name = "shop.sync", field = order,
        value = Reply, job = SendOrder, destination = 71, operation = 1, purpose = SYNC),
    lease = "60s", attempts = 3)]
pub fn handoff(r: &Reads<'_, Shop, Handoff>, id: &EntityRef<Order>)
    -> Result<OrderNumber, Demanded<Reject>>
{
    Ok(OrderNumber { number: r.at(*id).number().map_err(Error::from)? })
}

#[admit(for = Sync)]
pub fn admit_ack(asked: &OrderNumber, ack: &Reply, _: &UploadedParts<'_, Sync>, _: &Work)
    -> Result<(), AnswerRejection<Reject>>
{
    if asked.number != ack.number {
        return Err(AnswerRejection::refused(Reject::WrongOrder));
    }
    Ok(())
}

#[action(name = "shop.send", subject = order, writes(Handoff))]
pub fn send(d: &mut Draft<'_, Shop, Send>, order: EntityRef<Order>, agent: Principal)
    -> Result<(), Error>
{
    d.ask::<Handoff>((order, JobAuthority::Workload(agent.into())))?;
    Ok(())
}

#[read(program = Shop, name = "shop.answer")]
pub fn received(r: &Reads, order: EntityRef<Order>) -> Answer<Option<Reply>> {
    r.at(order).current::<Sync>()
}

#[part(entities(Order, Sync), questions(Handoff, AdmitAck, Received), actions(Send))]
impl Orders {}

program! {
    pub struct Shop;
    name: "shop",
    resources: [JobDispatcher<Shop>],
    parts: [Orders],
    records: [JobRun],
    effects: [JobDispatch<SendOrder>],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[role(name = "shop.buyer", main(Enter, Commit, Read, Write), Order(Read, Write))]
pub struct Buyer;

#[role(name = "shop.agent", main(Enter, Commit, Read, Write))]
pub struct Agent;

pub fn main() -> Result<(), Box<dyn std::error::Error>> {
    let id = HomeId::from_bytes([1; 16]);
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let config = HomeConfig::new(id, clock, CursorKey::new([7; 32]));
    let (home, _) = HomeBuilder::<Shop>::new(RamMedia::new(&RamDisk::new()), config)
        .provide_from(JobDispatcher::open).open()?;
    let s = home.session(home.enroll("buyer", Buyer)?)?;
    let order = s.act(Order::insert(NewOrder { number: 7 }))?;
    let bot = home.enroll("sync", Agent)?;
    let grant = Grant::allow(grant_named(b"sync.order"), bot,
        Rights::of(&[Ability::Read, Ability::Write]), GrantTarget::Entity(order.id()));
    home.govern(|tx| tx.grant(&grant.for_purpose(SYNC)))?;
    let kms = LocalKmsProvider::from_master_key(MasterKey::hybrid([3; 32]));
    let (key, _sealed) = HybridSigningKey::create(&kms, SecretBinding {
        home: id, entity: bot, aspect: "shop.lease", field: "seeds", scope: &KmsScope::new("shop.jobs")?,
    })?;
    let jobs = JobHost::open(home.clone(), key)?;
    let (tx, rx) = mpsc::channel();
    let mut worker = jobs.serve::<SendOrder>(HomeWorkerBuilder::new(&home),
        move |frame| tx.send(frame).map_err(|_| worth::worker::Error::InvalidConfig))?.build()?;
    s.act(Send { order, agent: Principal::new(bot)? })?;
    assert_eq!(s.read(Received { order })?, None);
    worker.drain_due()?;
    let frame = rx.try_recv()?;
    assert_eq!(frame.question.number, 7);
    let token = jobs.verify(&frame.lease)?;
    jobs.complete::<SendOrder>(token, &Reply { number: frame.question.number })?;
    assert_eq!(s.read(Received { order })?, Some(Reply { number: 7 }));
    s.act(Order::edit(order).number(8))?;
    assert_eq!(s.read(Received { order })?, None);
    Ok(())
}
# }
# fn main() -> Result<(), Box<dyn std::error::Error>> {
#     #[cfg(feature = "worker")] example::main()?;
#     Ok(())
# }
```

</details>

The RAM example uses a fixed test master key. In a service, protect the
master key and retain the sealed envelope for `HybridSigningKey::open`.
Keep the signer in the host. For an external process, send the leased
frame on private stdin with the loopback custody address as its first
argument. Use `worth::worker::serve::<SendOrder>` and checkpoint long work.
An input change or lost authority can invalidate the job. In a dependent
write, check `d.read_answer(answer)?` inside that transaction.

### Ask about a row you just created

A question needs a committed version of its subject so the home can track
what the worker read. Asking about a row inserted in the same draft returns
`HOST_UNBORN_QUESTION_SUBJECT`. Use two commits. Let `create_request` return
the new row, then declare `send` with `subject = request` and pass that row
to it.

```text
let request = s.act(CreateRequest { number })?;
s.act(Send { request, agent, deadline })?;
```

Inside `send`, set `JobOptions::deadline` to `Some(deadline)` before dispatch.
For a question declared with `lands(staged = POLICY, direct = SendNow, operation = 2)`,
pass the options to `d.ask::<Handoff>((request, options, true))?`. The fixed
`lease` and `attempts` form above sets no deadline. Choose a future instant
on the home's clock. Queue time and retries count toward it, and an answer
recorded in time can still be reviewed afterward.

## Collect a quorum over a specific review

Enable `features = ["http"]`. A review is a row. `WorthEntity` with
`#[worth(binary, ...)]` supplies `WorthBinaryValue` too.
Bind the fresh issuer to the action with `action_issuer::<Close, _>`.
The HTTP authenticator identifies each caller. The step-up callback
separately verifies a fresh event for that principal, intent and coverage.

POST `{}` to `/plan` because the period is in the path. Show the returned
review to both officers. For each `/approve` and the author's `/execute`,
send `{"digest":"<returned digest>","payload":{}}`. A 401 with
`WWW-Authenticate: WorthStepUp` requests a credential in `Worth-Proof`.
The fixture checks the HTTP digest against the typed plan. Its fixed
tokens and confirmation simulate trusted test identities only. In a
service, verify real credentials and use the event's own nonce and time.

<details>
<summary>Run two approvals and single-use step-up through the HTTP reactor</summary>

```rust
# #[cfg(feature = "http")] mod example {
use std::sync::Arc;
use worth::http::{AuthenticatedCaller, HeaderMap, HttpAuthenticator, HttpLimits, WireOutput, WorthHttpServer};
use worth::open::*;
use worth::prelude::*;

#[entity(name = "fund.period", edits(insert))]
pub struct Period { pub revision: u32, pub closed: bool }

#[derive(Clone, Eq, PartialEq, WorthEntity)]
#[worth(name = "fund.case", binary)]
pub struct CloseCase { pub revision: u32 }

#[read(program = Fund, name = "fund.review")]
pub fn close_case_of(r: &Reads, period: EntityRef<Period>) -> Answer<CloseCase> {
    Ok(CloseCase { revision: r.at(period).revision()? })
}

const TWO: QuorumExpr = QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN.saturating_add(1),
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[action(name = "fund.close", subject = period, writes(Period::CLOSED),
    fresh_auth(max_age_secs = 300, single_use), quorum(TWO, reviewing = close_case_of))]
pub fn close(d: &mut Draft<'_, Fund, Close>, period: EntityRef<Period>) -> Result<(), Error> {
    d.set(period, Period::CLOSED, true)
}

program! {
    pub struct Fund;
    name: "fund",
    declare: [Period, CloseCaseOf, Close],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    expose Api at "/v1" { act Close => "periods/{period}/close", }
}

#[role(name = "fund.desk", main(Enter, Commit, Read, Write), Period(Read, Write))]
pub struct Desk;
#[role(name = "fund.officer", main(Enter, Read, Approve), Period(Read))]
pub struct Officer;

struct Tokens;
impl HttpAuthenticator for Tokens {
    fn authenticate(&self, headers: &HeaderMap, _: Timestamp) -> Option<AuthenticatedCaller> {
        let key = match headers.get("authorization")?.to_str().ok()? {
            "Bearer desk-token" => "desk",
            "Bearer first-token" => "first",
            "Bearer second-token" => "second",
            _ => return None,
        };
        Some(AuthenticatedCaller { principal_key: key.as_bytes().into(),
            purpose: None, session_id: None, expires_at: None, standing: None })
    }
}

struct Confirmation;
impl FreshAuthenticator for Confirmation {
    type Credential = (EntityId, IntentDigest, GrantTarget);
    fn authenticate(&self, r: FreshAuthRequest<'_>, c: &Self::Credential) -> Option<AuthenticatedEvent> {
        (r.principal == c.0 && r.intent == c.1 && r.coverage == [c.2])
            .then(|| AuthenticatedEvent::new(42, Timestamp::from_unix_micros(1)))
    }
}

pub fn main() -> Result<(), Box<dyn std::error::Error>> {
    let issuer = FreshAuthIssuer::new(Confirmation);
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let config = HomeConfig::new(HomeId::from_bytes([1; 16]), clock, CursorKey::new([7; 32]))
        .action_issuer::<Close, _>(&issuer);
    let (home, _) = HomeBuilder::<Fund>::new(RamMedia::new(&RamDisk::new()), config).open()?;
    let desk = home.enroll("desk", Desk)?;
    home.enroll("first", Officer)?;
    home.enroll("second", Officer)?;
    let s = home.session(desk)?;
    let period = s.act(Period::insert(NewPeriod { revision: 3, closed: false }))?;
    let plan = s.plan(Close { period })?;
    let event = (desk, plan.intent(), GrantTarget::Entity(period.id()));
    let mut routes = Api::router()?;
    routes.step_up(move |who, challenge, credential| {
        if credential != "confirmed" { return None; }
        issuer.issue(&event, who, challenge.intent(), challenge.coverage().iter().copied()).ok()
    });
    let server = WorthHttpServer::new(home, routes, Tokens, HttpLimits::default())?;
    let id = EntityRef::<Period>::ENCODE(&period)?;
    let path = format!("/v1/periods/{}/close", id.as_str().ok_or("id")?);
    let post = |who: &str, verb: &str, body: &str, proof: &str, status: u16|
        -> Result<String, Box<dyn std::error::Error>> {
        let request = format!("POST {path}/{verb} HTTP/1.1\r\nHost: fund\r\n\
            Authorization: Bearer {who}-token\r\n{proof}Content-Type: application/json\r\n\
            Content-Length: {}\r\n\r\n{body}", body.len());
        let mut reactor = server.reactor()?;
        let connection = reactor.connect(None)?;
        let mut bytes = Vec::new();
        reactor.step(connection, request.as_bytes(), &mut bytes)?;
        let response = String::from_utf8(bytes)?;
        assert!(response.starts_with(&format!("HTTP/1.1 {status} ")), "{response}");
        Ok(response)
    };
    let review = post("desk", "plan", "{}", "", 200)?;
    assert!(review.contains(r#""review":{"revision":3}"#));
    let digest = plan.digest();
    assert!(review.contains(&format!(r#""digest":"{digest}""#)));
    let body = format!(r#"{{"digest":"{digest}","payload":{{}}}}"#);
    let proof = "Worth-Proof: confirmed\r\n";
    post("first", "approve", &body, "", 200)?;
    post("desk", "execute", &body, proof, 404)?;
    post("second", "approve", &body, "", 200)?;
    assert!(post("desk", "execute", &body, "", 401)?.contains("WorthStepUp"));
    assert!(!s.pin()?.view(period)?.closed);
    post("desk", "execute", &body, proof, 200)?;
    assert!(s.pin()?.view(period)?.closed);
    assert!(post("desk", "execute", &body, proof, 401)?.contains("WorthStepUp"));
    Ok(())
}
# }
# fn main() -> Result<(), Box<dyn std::error::Error>> {
#     #[cfg(feature = "http")] example::main()?;
#     Ok(())
# }
```

</details>

A changed review needs fresh votes. Bind any required current answers
with `d.read_answer(answer)?` and enforce deadlines at landing. For
`basis = reviewed`, capture `let head = s.review_position()?;` when
showing the data and plan with `s.plan((&head, idempotency_key, action))?`.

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

- Use the per-order role above or grant each supplier a separate scope. Read and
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
