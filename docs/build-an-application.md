# Build an application

This guide builds a small project planner on WORTH v2. It covers declaring a
program, opening a home, granting rights, writing declared actions,
reading through the one read door, keeping a view live, and branching and
merging. Every call shown here is exported by `worth-query-decl` or
`worth-query-host`, and the code blocks have been compiled against `master`.

For the design behind these calls, read [architecture.md](architecture.md).

## 1. Dependencies

An application depends on **two crates only**:

```toml
[dependencies]
worth-query-decl = { git = "https://github.com/recnepspencer/worth" }
worth-query-host = { git = "https://github.com/recnepspencer/worth" }
```

`worth-query-decl` holds declarations: derives, field types, the program
macro. `worth-query-host` holds the running home: `Home`, `Session`, reads,
writes, live views, branches, effects. Both re-export the identity, value and
authorization types you need, so you never import a core crate directly.
For application digests, use `worth_query_ops::Derivation::application(label)`.

An application that meets the outside world adds the public edge facades,
and still no core crate: `worth-http` (HTTP and TLS front doors),
`worth-net` (the binary PQ-mTLS edge), `worth-sso` (passkeys, step-up and
PQ-hybrid tokens), `worth-jobs` (jobs, webhooks and plugins) and, for
tests, `worth-devtools`. `packages/worth-workshop` is a complete purchase
desk built this way; section 11 walks through it.

## 2. Declare the schema

Import the derives, field types, and declaration handles from the root of `worth_query_decl`.
Use a flat `name = "domain.item"` for each persisted declaration.
List each type once in `worth_program!` or its owning `worth_part!`.
Include every part the program needs in `parts:`, including dependencies
named by another part's `uses:`.

```rust
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, Counter, EntityRef, FollowPath, RebacPolicy,
    ScopeRows, Violation, WorthAction, WorthBinaryValue, WorthBoundInvariant, WorthBranch,
    WorthEntity, WorthProducer, WorthProgram, WorthQuestion,
    WorthRelation,
};

#[derive(WorthEntity)]
#[worth(name = "pm.project")]
pub struct Project {
    pub name: BoundedString<64>,
}

#[derive(WorthEntity)]
#[worth(name = "pm.task", owned_by = Project, key = number)]
pub struct Task {
    pub number: u32,
    pub title: BoundedString<128>,
    pub done: bool,
    #[worth(sensitive)]
    pub cost: i64,
    pub edits: Counter,
}
```

- **Entities and their names.** `#[worth(name = "..")]` declares an entity
  table. Its persisted name determines its `TableId`, so renaming the Rust
  type is safe. Use `Project::NAME` to refer to the `name` field (platform
  tooling reads `Project::ROW_NAME` via `worth_query_decl::lowering::WorthRow`).
- **Ownership.** `owned_by = Project, key = number` makes `Task` owned. Its
  key is unique under its parent, deleting the parent deletes it, and it
  moves with `draft.reparent`. An ownership cycle between entity types does
  not compile.
- **Bounded field types.** Fields use bounded, canonical types:
  `Label<N>` for human-readable prose, `#[derive(WorthScalar)]` for
  validated domain strings or byte tokens over `BoundedString<N>` /
  `InlineBytes<N>`, integers, `Counter`, `Decimal`, `CivilDate`,
  `Timestamp`, `CanonicalF64`, `EntityRef<E>`, `BlobField<T>`,
  `SpatialBox<D>`, `BTreeSet<..>` and `Option<..>`. Raw `f64`, `String`,
  `Arc<str>` and `Vec<u8>` fields are refused at compile time (including
  behind type aliases). `WorthScalar` keeps its inner field private,
  generates a validated fallible `new(...)` constructor and read-only
  `as_str()` / `as_bytes()` accessor, runs `check` on both construction
  and wire/slot decode, carries a distinct type fingerprint per wrapper,
  and implements `KeyDomain` so it can key ordered indexes:

  ```rust,ignore
  fn sku_rule(s: &str) -> bool {
      !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
  }

  #[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthScalar)]
  #[worth(name = "workshop.sku", max = 32, check = sku_rule)]
  pub struct Sku(BoundedString<32>);
  ```

  Raw `BoundedString<N>`, `InlineBytes<N>`, and `Label<N>` do not
  implement `KeyDomain` and are rejected as ordered, interval, or
  spatial-partition index keys; wrap domain keys in `WorthScalar` instead.
  Do not derive both `WorthEntity` and `WorthBinaryValue` on the same
  struct (compile error `E0119`).
- **Derived outputs vs. explicit snapshots.** Authored `WorthEntity`
  fields and `WorthAction` inputs cannot store a registered
  producer or question's `#[derive(WorthBinaryValue)]`
  output struct unless the field declares `#[worth(snapshot = "reason")]`
  with a non-empty reason (answer rows, packed parts, emitted rows,
  primitives, platform types, and enums are exempt).
- **Merge laws.** Every field is stored as its own aspect, so edits of
  different fields of one row on two branches both land. `Counter` fields
  merge by summing concurrent increments (`MergeLaw::DeltaSum`). A field may
  declare `#[worth(merge = "lww")]` (the later logical write wins),
  `merge = "additive_set"` on a `BTreeSet` (concurrent adds and one-sided
  removals both stay) or `merge = "prefer_richer"` on an `Option` (a value
  beats a clear, which beats never set). `manual` and
  `manual_when = "theirs < ours"` hold a field for an explicit resolution.
  Every other field merges three-way. Passing `None` to `draft.set` stores an
  explicit clear, which a merge keeps apart from a field the other side never touched.

### Field policies

| Declaration | Reader sees in `<Entity>View` | Who may see it |
|---|---|---|
| plain field | `T` | anyone who may read the row |
| `#[worth(sensitive)]` | `Disclosed<T>` | holders of `Ability::ReadSensitive` |
| `#[worth(capability = MyAbility::Variant)]` | `Disclosed<T>` | holders of that domain ability on the row; `ReadSensitive` alone does not reveal it |
| `SecretField<T>` / `Option<SecretField<T>>` | `Sealed<T>` | sealed in an envelope; revealed only through key custody (`session.reveal`) |

Domain abilities are a plain fieldless `#[derive(WorthAbilities)]` enum
listed in the program's `declare: [..]`:

```rust,ignore
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "acme.abilities")]
pub enum AcmeAbility {
    Publish,
    SeeSalary,
}

const EDITOR: Rights = Rights::NONE.with(AcmeAbility::Publish.ability());
```

A variant has no number. Its identity is a digest of the namespace and its
snake-case name (`AbilityId::named("acme.abilities", "see_salary")`). That
digest is what grants persist, so reordering or adding variants never moves
a grant across reopen, fork or backup and restore. A `#[repr(..)]`, a
`= <n>` discriminant, a variant with data or two variants with the same
persisted name do not compile. Neither do two sets in one program with the
same namespace. A program holds up to 256 domain abilities. Abilities from
several enums, or from several crates, compose without colliding: an
identity collision is refused when the program is assembled.

`#[worth(name = "pm.task", view = "TaskRow")]` names the view `TaskRow`
instead, leaving `TaskView` free for a type of your own. The name must be a
Rust type name other than the entity's; two views of one name in one
module do not compile.

### Other declarations

The declarations below all come from the crate test suites.

| Derive / trait | Declares | Example attribute |
|---|---|---|
| `WorthRelation` (relation) | a typed edge with graph laws | `#[worth(name = "x.attached", from = A, to = A, acyclic, no_self_edge)]` |
| `WorthRecord` | an aspect of an entity, or a keyed global record | `#[worth(name = "x.released", aspect_of = Part)]`, `#[worth(name = "x.unit", key(code))]`; add `access = "owned"` to a keyed record only an action naming it in `writes(..)` may read |
| `WorthEntity` / `WorthRecord` scope | home rows (never rewind) or volatile rows (process lifetime) | `scope = home`, `scope = volatile` |
| `#[listing]` | a disclosed, keyset-paged query | `#[worth_query_decl::listing(name = "x.q", from = E, ability = Read, order_by(f), select(f, g), limit = 50)]`, or `public` |
| `#[listing]` parameter | a field compared with a value given at each run | `#[worth(on = f, cmp = "==")]`; also `in` for a collection of values, `!=`, `<`, `<=`, `>`, `>=` and, on text, `starts_with`. An ordered index on `f` serves a bound on either side, a pair of bounds, or a prefix |
| `WorthIndex` | ordered, interval, spatial, per-element, postings and BM25 indexes (or inline `#[worth(index(...))]` on entity fields) | `ordered(x)`, `interval(start, end)`, `spatial(area)`, `spatial(floor; area)`, `each(tags)`, `bm25(notes)` |
| `#[worth_query_host::read]` | a function over `&Reads` returning `Answer<T>` | `#[read(name = "x.page")]` |
| `#[worth_query_host::question]` | an installed demand calculation with recorded dependencies | `#[worth_query_host::question(name = "x.quote")]` |
| Native review | An action names a read whose disclosed output reviewers see | `quorum(TWO, reviewing = release_case_of)` |
| `WorthProducer` / `#[worth_query_host::settle]` | commit settlement (fn-attached pure producers auto-install on `HomeBuilder::open()`) | `#[worth_query_host::settle(name = "x.count", reads(E::VALUE))]` |
| `WorthBranch` | protection for branches by prefix | `#[worth(prefix = "release/", forbid_direct_writes, forbid_delete)]` |
| `WorthFold` | a summary folded up an acyclic relation (single-field folds auto-generate `FoldLaw`) | `#[worth(name = "x.mass", along = Line, node(Item::GRAMS), summary = ExactSum<i64>)]` |
| `#[worth_query_decl::invariant]` / `#[rule]` / `#[gate]` / `WorthPolicy` / `WorthBoundRule` | declarative invariants, changed-row rules, branch gates and policies | `#[worth_query_decl::invariant(name = "x.pos", on = Item, scope = changed)]` |
| `WorthAbilities` | domain abilities | `#[worth(name = "x.abilities")]` on a plain fieldless enum |
| `WorthRelation` linking relation | linking, unlinking and merging a link need `Write` on the source and `Read` plus the named ability on the target | `#[worth(name = "x.uses", from = Order, to = Part, on_delete = detach, target_ability = Shop::Link)]`; any built-in or `WorthAbilities` ability. Not with `symmetric`, `on_delete = cascade`, an owning or `identifiable` relation, a co-disclosure class at either end, or a policy inheriting through it |
| `WorthRelation` (identifiable relation) | an edge with a `RelationId`, rewired and edited in place | `#[worth(name = "x.guarantees", from = C, to = A, identifiable)]` on a struct with payload fields |
| `WorthEntity` partition isolation | entity references stay in the row's own disclosure scope | `partition_isolated` on the entity; `#[worth(cross_partition)]` on a field that may leave it |
| `#[view]` | a typed subset of one entity's fields, read by their aspects alone | `#[worth_query_decl::view(of = Account)]`; each field names the entity's field and uses its type `T` or `Disclosed<T>` |
| `WorthEntity` principal entity | the program's principals are rows of this table: `GovernanceTx::set_principal` mints each principal's id in it, and `OpsDraftAdvancedExt::place_principal(principal, row)` places a registered principal on a branch under that id, so relations and path rules reach the principal itself (`Draft::insert` of it refuses) | `#[worth(name = "x.employee", principal)]`; at most one per program, a branch row neither owned nor in a co-disclosure class |
| `WorthEntity` frozen class | A branch root names an open authored enum field. Commit the state change separately when entering or leaving the frozen state. | `#[worth(name = "catalog.item", frozen_when(STATE = ItemState::Released))]` with `WorthBinaryValue` on the enum. Inspect `ProgramDecl::of::<Catalog>()?.frozen_members::<Item>()?` for all descendants, outgoing relations and writable incoming links. |
| `WorthEntity` co-disclosure | rows seen by exactly those who see their owner row, placed in its cluster; no grant names them and their owner never changes | `#[worth(name = "x.sub_account", disclosed_with = Account)]` with one `EntityRef<Account>` field (or `via = field`) |
| derived field | a field the commit computes from the row's fields and its owner's (`parent.rate`), never written | `#[worth(derived = "quantize(principal * parent.rate, 2, Rounding::NearestEven)")]` |
| `FormulaField<T>` | a user-authored formula stored as text, evaluated in the commit | `pub fee: FormulaField<Decimal>`; write with `draft.set(id, field, FormulaField::new(source))`, read with `pin.formula_value` |

**Derived and formula fields.** A derived field's expression and a
formula's source read required scalar fields of the row by name and, for
a row `disclosed_with` an owner, the owner's fields through the field
naming it (`parent.rate`). Assembly refuses an unknown or mistyped name,
a read of the owner whole, a field disclosed more widely than one it
reads, a cycle, a derived field reading a formula field, and a derived field
that is a counter or keys a uniqueness constraint, the owned key or an
interval, spatial or multi-field BM25 index. The commit
settles each in one pass, reading exactly the fields it names: an edit of
any other field evaluates nothing (`Receipt::derived()` reports what it
evaluated and what came out unchanged), and a `quantize` that rounds an
edit away stops it at the field. `Draft::set` of a derived field does not
compile; reading one in the draft evaluates it over the attempt's own
writes. Writing a formula that does not admit refuses the write with
`Error::formula()` (returning `Option<&FormulaFault>` with entity, field, byte span, and reason), the byte span counted in
the source as written, as does one reading a formula field withheld from
its writer, whatever that field holds. A formula's value is absent until
its commit settles it, and settles absent when it fails to evaluate
(dividing by zero, say), so the commit lands whatever the values it read.
For a cross-class producer input, declare the exact `linked(Relation, Target::FIELD)`
and use `reads.linked_field` on the subject. To read a row pointing back at
that target, such as a summary emitted for it, declare
`linked(Relation, Back, Source::FIELD)` and use `reads.linked_through`.
For one named child of the linked owner, declare
`linked_keyed(Source, Parameter::EXPRESSION)` and call
`reads.linked_keyed::<Source, _, _, _>(subject, &key, Parameter::EXPRESSION)?`.
Pass the same typed `WorthKey` value as `draft.insert_child(workspace, &key, row)?`.
The workspace is the subject's sole `Source` target and the parameter's
`disclosed_with` owner. A missing link, a workspace outside the subject's
scope or an absent key returns `None`. Follow references by repeating the
lookup with the next name. Only the keys actually consulted are tracked.
Review the release before exposing a
`public_projection`. The [reference rules](primitives.md#stored-references-and-linked-inputs)
also describe `link`, `weak_ref` and exhaustive relation coverage.

Derive `WorthProducer` with `subject = E` for commit settlement.
Use `#[worth_query_host::question]` for demand evaluation. Questions record dependencies as they run. The following static input rules apply to settlement.
Declare the scalar `output` explicitly. A row producer with `emits(...)`
defaults to a unit result. A check supplies its verdict type through
`check(pass = P, fail = R)`. List the fields that feed the output, for example
`reads(Account::{AVAILABLE_CREDIT, CREDIT_LIMIT})`. An unrelated secret field
on the same row stays outside the disclosure calculation. A secret input
refuses assembly, and a row writer requires open inputs. Assembly follows
used outputs through cycles of earlier ranks until their policies stabilize.

For shared inputs, declare a unit struct with
`#[worth_query_decl::settle_inputs(reads(Account::AVAILABLE_CREDIT))]`, then use `includes(Credit)`
on each producer that needs the set named `Credit`. Use `evaluates(E::RULE)`
for a formula, `probes(I)` for an index, and `names(S)` for a naming scheme.

The callback of producer `W` receives `ProducerReads<'_, W>`. Each method
compiles only if the declaration of `W` names that input, so a missing word
is a compile error that says which one to add.

| Declaration | Read |
|---|---|
| `reads(E::FIELD)` | `reads.read_field(id, E::FIELD)` in all callbacks. Only ordinary producers may also call `reads.exists(id)`. Path, pair and pair-detail callbacks read fields of witnesses selected by the host. |
| `evaluates(E::RULE)` | `reads.formula_value(id, E::RULE)` |
| `outgoing(R)`, `incoming(R)` | `reads.outgoing::<R>(id)`, `reads.incoming::<R>(id)` |
| `uses(P)` | `reads.output::<P>(id)` |
| `probes(I)` | `reads.probe::<I>(owner, &probe)`, `reads.probe_first::<I>(..)` |
| `names(S)` | `reads.name_of::<S>(id)`, `reads.resolve_name::<S>(..)`, `reads.resolve_side::<S, _>(..)` |
| `linked(..)`, `linked_keyed(..)` | `reads.linked_field::<R, _, _>(..)`, `linked_through`, `linked_keyed` |
| `reads_earlier`, `uses_earlier`, `probes_earlier` | `reads.earlier().read_field(..)`, `.output::<P>(..)`, `.probe::<I>(..)` |
| `departing(E::FIELD)` | `reads.departing::<E>()`, then `row.field(E::FIELD)` |
| `predecessor(R)` | with `reads(E::FIELD)`, `reads.predecessor_named::<R, E>(..)`; with `probes(I)`, `reads.predecessor::<R, I>(..)` |
| `disputes(R)`, `reaches(Q)` | `reads.dispute_precedence::<R>(a, b)`, `reads.reaches::<Q>(a, b)` |
| `rank`, `owner` | `reads.rank()`, `reads.earlier().subjects()` |
| `includes(Set)` | `reads.scoped::<Set>()` |

For a group or component output, pass its address by reference to
`reads.output::<P>(&address)` or `reads.earlier().output::<P>(&address)`.
A recipe can resolve `reads.component_of::<Bundle>(member)?` and pass
the disclosed address to `reads.output::<P>(&address)` or
`reads.check::<P>(&address)`. The recipe tracks membership changes even
when no output exists yet. Declare `uses(P)` for the output.

A recipe can combine `memo(E::FIELD)` with `reductions(R)`. The reduction
tracks its own key, order and leaf columns. The field list still limits
direct reads. For an open, unordered signed sum, `draft.staged_total::<R>(&group)` (via `worth_query_ops::OpsDraftAdvancedExt`)
returns a `SignedTotal` with `count()` and `sum()` after staged edits. It accepts the group's full one- to four-column key.

A helper takes a named set, so it compiles once and cannot read more when
its caller declares more. The caller includes the set and lends its reads.

```rust,ignore
#[worth_query_decl::settle_inputs(reads(Account::{REGION, AVAILABLE_CREDIT}))]
pub struct Standing;

fn in_good_standing(
    reads: &mut ProducerReads<'_, Standing>,
    account: EntityRef<Account>,
) -> Result<bool, ProducerStop> {
    Ok(reads.read_field(account, Account::AVAILABLE_CREDIT)? >= 0)
}

// In a producer that declares `includes(Standing)`.
let open = in_good_standing(&mut reads.scoped(), account)?;
```

A name follows its row. Beside earlier reads alone, `names(S)` sees the rows
of strictly earlier ranks. With any current read of that row, it waits for
the settled rows.

Charge arithmetic to the commit's own `Work`, which `with_work` lends for the
length of one closure. A read or a charge that stops inside it stops the
commit, even if the closure catches the error and returns `Ok`.

```rust,ignore
let total = reads.with_work(|reads, work| {
    let mut total = 0;
    for line in reads.outgoing::<Lines>(order)?.iter() {
        work.charge(1, ChargedBytes::ZERO)?;
        total += reads.read_field(*line, Line::AMOUNT)?;
    }
    Ok(total)
})?;
```

WORTH also checks every read against the installed declaration. A refused
read refuses the commit even if the callback catches the error.

A required producer may read fields of rows disclosed with its subject's
owner. Adjacency reads give the direct endpoints of a relation without
independent edge rows, and an empty set is tracked. For example, a message
with `uses(Body)` can sum the lengths of linked bodies by calling
`reads.output::<Body>(target)?` on each target. This reads the settled
output of the target in the same commit. Propagate pending reads with `?`.
A direct read of an existing row outside the subject's co-disclosure
class stops settlement with `OutsideClass`. Use a declared projection to
read across classes. Scoped name resolution only searches its authorized
scope, so a name outside that scope still has no match. The consuming
output must protect all fields the upstream output protects.

A required `WorthProducer` can consume a `weak_ref` only as a scalar
entity reference, including an optional one. This also applies to group
keys. Assembly rejects composite inputs whose codec hides the targets.
When writing a branch target, name a row the writer can see or has
already created in this draft. Hidden and unborn targets both return
`HOST_NOT_FOUND`. A stored reference can outlive its branch target and
then reads as a genuine miss. A Home target must exist in the shared
record store and remains held while a branch references it.

Required outputs whose encoded columns exceed one store page materialize
as blobs. Both producer and snapshot reads return the declared output type.

Declare a domain refusal with `refusal = HoldRefusal` on `WorthProducer`.
Omitting it sets `WorthProducer::Refusal` to the uninhabited `NoRefusal`.
Derive `Clone, Debug, ProducerRefusal` on the refusal enum, give it a
`#[worth(name = "bank.hold")]`, and give each variant a message such
as `#[worth(say = "the hold exceeds the limit by {cents} cents")]` on
`AboveLimit { cents: u64 }`. The codec stores bounded, reference-free
evidence. Messages are for display. Implicit tags are zero-based in
declaration order, so keep that order stable or declare explicit tags.
Return it as `Err(HoldRefusal::AboveLimit { cents }.into())`.

A callback returns `Result<Output, Unproduced<HoldRefusal>>`. Its refusal is
one half of `Unproduced`. The other is `ProducerStop`, which every read
returns when the platform has no answer: the request was cancelled or over
budget, storage failed, or the callback read what it did not declare. Pass
it on with `?`. A callback cannot make one, and catching one changes
nothing, because the commit still ends with the first stop it met. Only
`MissingRow` permits a fallback, including when a scoped name has no
match. A callback cannot recover from `OutsideClass`.

The caller matches on the error:

```rust,ignore
match session.act(PlaceHold { account }).map_err(Error::from) {
    Err(error) if error.producer_refusal_meta().is_some() => {
        if let Some(reason) = error.producer_refusal::<Hold>() {
            show(reason); // HoldRefusal, not text
        } else if let Some((producer, subject)) = error.producer_refusal_meta() {
            show_other(producer, subject);
        }
    }
    Err(error) if error.interruption().is_some() => retry_later(),
    answered => finish(answered?),
}
```

`Error::producer_defect()` names a broken declaration or codec and
`Error::derived_field()` a formula that could not be evaluated. A refusal keeps
its author. A producer that reads the output of a refusing one fails under
that producer's name, even if it catches the error and refuses for itself.
An actor that may not see the author's output receives `HOST_RELEASE_UNAVAILABLE`
(`Error::code() == "HOST_RELEASE_UNAVAILABLE"`) and nothing else, also when that
output stopped because storage could not be read or broke a key or reference law. The output
of a pair or a path is seen by a reader of every row that witnesses it, and a
failed `Detailed` answer by one that may read that field as well.

Declare a check with `check(pass = P, fail = R)` in place of `output` and
`refusal`. It returns a `Verdict<P, R>`:

```rust,ignore
#[derive(WorthProducer)]
#[worth(
    name = "stock.check_count", subject = Room,
    check(pass = i64, fail = CountReason), reads(Room::{EXPECTED, COUNTED})
)]
pub struct CheckCount;

// In the callback: a failing verdict is stored, so the commit lands.
Ok(Verdict::Refuted(CountReason::Short { by }))

let verdict: CheckVerdict = session.pin()?.check::<CheckCount>(room)?;
let lot = session.pin()?.check::<CheckLot>(&worth_query_host::GroupRef::<ByLot>::new(room, (7,)))?;
```

`Verdict::Refuted` and `Verdict::Undecided` save the design beside their
evidence, which `pin.output::<CheckCount>(room)?` returns. Return
`Err(reason.into())` only to refuse the commit. `pin.check` takes the check's
own entity, group or component subject. Other subjects fail to compile. A verdict
the reader may not see is `NotRun`. Combine several with
`CheckVerdict::worst_of`, which answers `NotRun` for no checks at all. Only
disclosed `Proved` evidence can supply a pass.

Bump a required producer's `version` (default `1`) when its computation
changes. Home binds that version to the stored declarations because recovery
reuses settled outputs, emitted rows and index postings without running the
producer. Opening with a different version fails with the schema error
`incompatible index or derived declarations`.

For an entity with derived fields, `WorthEntity` generates a `New<Entity>`
input with just the authored fields, including any formula sources. For
example, insert a line without writing an amount.

```rust
#[derive(WorthEntity)]
#[worth(name = "orders.line")]
pub struct Line {
    pub quantity: i64,
    pub unit_price_cents: i64,
    #[worth(derived = "quantity * unit_price_cents")]
    pub amount_cents: i64,
}

let id = draft.insert(NewLine { quantity: 3, unit_price_cents: 25 })?;
```

Insertion fills each derived slot with a placeholder before settlement.
By default it decodes zero or `false` through the field type and propagates
any refusal. A custom type can supply its own placeholder. No `Default`
implementation is required. Read the row after commit to see
`amount_cents` equal to 75. The generated placeholder represents absence.
A literal that supplies another value for a derived slot fails with
`HOST_DERIVED_WRITE` even if the supplied amount is correct.

If your application already defines `NewOrder`, declare
`#[worth(name = "orders.order", new = "OrderInit")]` on `Order` to
name its generated input `OrderInit`. The `new` attribute applies only to
entities with derived fields.

### Keep references visible in a disclosure class

Declare `structural` once. A child inherits the profile through
`disclosed_with`, even if another crate declares the child.

```rust
#[derive(WorthEntity)]
#[worth(name = "stock.pick_list", structural)]
pub struct PickList {
    pub title: Label<80>,
    pub due: Timestamp,
}

#[derive(WorthEntity)]
#[worth(name = "stock.pick_line", disclosed_with = PickList, via = list,
        unique(list, title))]
pub struct PickLine {
    pub list: EntityRef<PickList>,
    #[worth(index(ordered))]
    pub title: Label<16>,
    pub quantity: u32,
    pub note: Option<Label<200>>,
}
```

`Label::<16>::new("Blue crate")?` checks the UTF-8 byte length.
`unique(list, title)` rejects a second “Blue crate” on the same list.
Another list may use it. Read text with `as_str()`, order by the field,
or project it into a BM25 index. Use a separate typed key for addressing.

To point at a bin, add `#[worth(link = PicksFrom)] bin: EntityRef<Bin>`.
Register the directed relation with `max_out = 1, on_delete = block`.
A linked producer can read only a field released by its owner with
`#[worth(public_projection)]`. A producer reading the title declares
`labels(PickLine::TITLE)` alongside `reads(PickLine::TITLE)`. It cannot declare
targets or emit an `emitted_key` row.

For nested data, derive `WorthBinaryValue` with
`#[worth(name = "stock.weights", structural)]`. Use bounded
collections such as `BoundedVec<Option<[CanonicalF64; 2]>, 3>`.
Decoding checks the bound before allocation and charges the shared
depth and item budgets. Use finite `CanonicalF64` inside records.
Ordinary strings, raw identifiers, byte buffers, opaque payloads and
handwritten codecs fail structural admission through aliases as well.

### Structural admission

Put `structural` on the directory root, such as `Fund`. Its `Desk` children
inherit the profile. The derive checks field types there, so a job mandate
holding a `BlobField` cannot be a structural member. At Home open the
[program check](../crates/worth-query-decl/src/program/structural.rs)
follows the installed graph. A check on a structural account needs both a
structural verdict payload and a structural refusal. Even after fixing both,
`Account → Signoff → Period → run` can reach a weak reference through the
recipe's reads. Follow the reported path to the field that failed.

Keep an ordinary `DeskAccount` as a separate disclosure root with a unique,
blocking link to `Desk`. Declare both `Trade` and its emitted `PositionLot`
directly under `DeskAccount`. If the writer instead belongs to
`Fund → Desk → Trade`, its root is `Fund`. A lot requiring `Desk` as
its immediate owner fails even with a single producer.

### Native writes and reusable parts

Use `worth_query_decl as worth` for declaration attributes. A row opts into
individual operations. The key determines its address, and the named scope
determines who can see it.

```rust
use worth_query_decl as worth;

#[worth::entity(name = "sales.line", key(number), placed_in = "sales",
                edits(insert, delete, set(quantity, price)))]
pub struct Line {
    pub number: u64,
    pub quantity: i64,
    pub price: i64,
    #[worth(derived = "quantity * price")]
    pub amount: i64,
}

#[worth::part(entities(Line))]
impl Sales {}

#[worth::role(name = "sales.buyer", main(Enter, Commit), Line(Read, Write))]
pub struct Buyer;
```

Include `parts: [Sales]` in the program. One `home.enroll(subject, Buyer)?`
registers the principal and both grants together. A row name in a role
refers to its entire placement scope. Use a role field of type
`EntityRef<Line>` for a grant on a single instance or a `ScopeKey` field for a scope chosen
at enrollment. Import the `batch!` macro from
`worth-query-host` to submit several actions together.

```rust
let line = Line::at(42)?;
let created = session.batch(batch![
    Line::insert(NewLine { number: 42, quantity: 2, price: 3 }),
    Line::edit(line).quantity(4).price(5),
])?;
```

A batch shares one transaction and one commit. The returned IDs follow
birth order. An item refusal exposes its zero-based index and original
cause through `error.batch_item()`. Settlement checks the final transaction
as a whole. Submit quorum, fresh-auth and reviewed actions individually.
Relations can opt into `edits(link, unlink)`. For rows co-disclosed with an
owner, declare `in_class(Owner via owner)`.

Inside a part, put `#[action(name = "...", writes(Line::PRICE))]` on a
function taking `&worth_query_host::Tx<'_, Sales, ChangePrice>` for a
function named `change_price`. A copied `tx.row(line)` cursor observes the
latest writes on each access. Query pages are materialized before iteration.
Use `#[worth(written_by(Transfer), initial = actor)]` on a `Principal`
field to stamp the author on creation and limit later changes to `Transfer`.
Derived and initialized fields are omitted from the input literal.

## 3. Declare invariants, actions, queries and the program

```rust
/// The tasks of one project cost at most 1_000 in total.
#[worth_query_decl::invariant(
    name = "pm.project_budget",
    on = Task,
    scope = children_of_parent,
    as = ProjectBudget,
)]
pub fn project_budget(rows: ScopeRows<'_, Task>) -> Result<(), Violation> {
    let mut total = 0;
    for row in rows.iter() {
        total += row.get(Task::COST)?;
    }
    match total <= 1_000 {
        true => Ok(()),
        false => Err(Violation::new(format!("tasks cost {total} in total"))),
    }
}

#[derive(WorthAction)]
#[worth(name = "pm.plan", writes(Project, Task, BlockedBy))]
pub struct Plan;

#[worth_query_decl::listing(name = "pm.tasks", from = Task, ability = ReadSensitive, order_by(number), select(number))]
pub struct Tasks;

#[derive(Clone, WorthBinaryValue, WorthQuestion)]
#[worth(name = "pm.task_selection")]
#[repr(u8)]
pub enum TaskSelection {
    AllVisible = 1,
}

#[worth_query_decl::question(name = "pm.task_count", question = TaskSelection,
        output = u64)]
pub struct TaskCount;

#[derive(WorthBranch)]
#[worth(prefix = "release/", forbid_direct_writes, forbid_delete)]
pub struct Release;

worth_program! {
    pub struct Planner;
    name: "pm.planner",
    version: 1,
    declare: [
        Project, Task, BlockedBy, ProjectBudget, TaskIntegrity, Plan, Tasks, TaskCount, Release,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn count_tasks(
    reads: &worth_query_host::Reads<'_, Planner, TaskCount>,
    selection: &TaskSelection,
) -> Result<u64, worth_query_host::Demanded> {
    match selection {
        TaskSelection::AllVisible => Ok(reads.query_all(Tasks)?.rows().len() as u64),
    }
}
```

Install `count_tasks` once on each builder that opens `Planner`. With
`worth_query_ops::ReadHeadOpsExt` in scope, a reader can then call
`pin.with_job(|job| job.ask::<TaskCount>(&TaskSelection::AllVisible))?`.

**Programs across crates.** Give each domain a part, an installer and a
small read handle. In the [three-crate example](../courts/composed-program-court/tests/suite.rs),
the application depends on both domains. The assembly crate depends on the
model crate. Neither domain needs to import the application.

The [model crate](../courts/composed-program-court/tests/suite/model/lib.rs)
owns `Body`, its index and rule, and a required producer that computes
diameter from radius. Declare the index once. It needs no runtime binding.

```rust
worth_part! {
    pub struct ModelPart;
    declare: [Body, ByRadius, PositiveRadius, Diameter],
}

pub fn install_model(builder: PartBuilder<ModelPart>) -> PartBuilder<ModelPart> {
    builder.bind_producer::<Diameter>(diameter)
}
```

The [assembly crate](../courts/composed-program-court/tests/suite/assembly/lib.rs)
lists `ModelPart` in `uses` to bring the model's declarations into scope.
Separately, `uses(Diameter)` tells WORTH that `Clearance` depends on that
output. WORTH infers settlement order, so the app can bind assembly first.
The callback reads `reads.output::<Diameter>(body)?` and subtracts
the diameter from the seat's bore. Both producers return scalars. For
keyed output rows, use [typed keys and pending rows](#give-produced-rows-stable-keys)
with `PartBuilder::bind_row_producer`. The same builder can register host-bound
rules, footprint projections and schedule handlers. `Quote` runs on demand
through the pin.

```rust
#[derive(WorthProducer)]
#[worth(name = "cad.clearance", subject = Seat, output = i64,
        reads(Seat::{BODY, BORE}), uses(Diameter))]
pub struct Clearance;

worth_part! {
    pub struct AssemblyPart;
    uses: [ModelPart],
    declare: [Seat, Clearance, Quote],
}

pub fn install_assembly(builder: PartBuilder<AssemblyPart>) -> PartBuilder<AssemblyPart> {
    builder.bind_producer::<Clearance>(clearance)
}

pub struct AssemblyRead {
    at: ReadHead<AssemblyPart>,
}

impl AssemblyRead {
    pub fn new(at: ReadHead<AssemblyPart>) -> Self {
        Self { at }
    }

    pub fn model(&self) -> ModelRead {
        ModelRead::new(self.at.program_part::<ModelPart>())
    }

    pub fn clearance(&self, seat: EntityRef<Seat>) -> Result<Option<i64>, Error> {
        self.at.output::<Clearance>(seat)
    }
}
```

The app owns the name, version, branch authorization and any actions that
span domains. List every part explicitly, including dependencies. Each
declaration list follows part order, then direct items. Keep parts as
visible as their declarations and omit imported items from the direct lists.

```rust
worth_program! {
    pub struct ComposedCadApp;
    name: "cad.app",
    parts: [ModelPart, AssemblyPart],
    declare: [Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

let (home, _) = HomeBuilder::<ComposedCadApp>::new(media, config)
    .bind_part::<AssemblyPart>(install_assembly)
    .bind_part::<ModelPart>(install_model)
    .open()?;
let session = home.session(actor)?;
let assembly = AssemblyRead::new(session.pin()?.program_part::<AssemblyPart>());
let gap = assembly.clearance(seat)?;
let diameter = assembly.model().diameter(body)?;
```

Both reads use the same commit, principal and purpose. Narrow once at the
app boundary. The handle's inherent methods need no `Ext` trait imports or
generic program bounds. Their concrete receiver gives Rust one domain
implementation to compile, avoiding a new monomorphization of each method
for every application that installs the part.

Inside an `Edit` action, `draft.part::<ModelPart>().set(body, Body::RADIUS, 6)?`
and `draft.part::<AssemblyPart>().set(seat, Seat::BORE, 20)?` reborrow the
same transaction with the action's write permissions. The parent draft is
usable after each borrow ends. Narrowing also works on homes, memo writers,
confined reads and borrowed previews. A narrowed session starts on the same
branch with the same principal and purpose. Later branch switches affect
only the session switched. Keep approval, lease changes, branch publication
and program-wide names and nonce spaces in the app.

**Invariants.**

- `scope = ...` chooses the rows the rule reads (`own_row`,
  `children_of_parent`, `changed`, `table`, or a scope selector function
  returning `Scope::row`, `Scope::children_of`, `Scope::partition`, or
  `Scope::table`). Scope selection sees only keys and cannot read rows; the
  compiler refuses that.
- The annotated check function judges those rows. The spine runs it on every
  head movement: writes, merges, cherry-picks, reverts and gesture adoption.
- A move or merge that breaks the rule is refused as a whole, with
  `HOST_INVARIANT` (`err.invariant()`).
- A rule may read along relations. Declare `follows(...)` on `#[invariant]`,
  `#[gate]`, or `#[derive(WorthBoundInvariant)]` using `R` (forward),
  `sources(R)` (reverse), `path(R1, sources(R2))` (multi-hop), or
  `path = PATH` (a `const FollowPath`). Inside the check, read a row's
  neighbours through `row.reached(FollowPath::targets::<R>())` (rows of `R::To`,
  for `R::From = Entity`) or `row.reached(FollowPath::sources::<R>())` (rows of
  `R::From`, for `R::To = Entity`).
  Following a relation the wrong way, or reading a neighbour as another
  entity, does not compile; reading a relation the rule does not list is
  refused at run time.
- A rule may read along a path of up to four relations (`MAX_FOLLOW_HOPS`).
  Build it with `FollowPath::targets::<R>()` or `sources::<R>()`, extend it
  with `.then_targets::<S>()` or `.then_sources::<S>()`, each hop leaving
  the entity the last one reached, list `follows(path = PATH)` on the rule, and
  read the rows at its end with `row.reached(PATH)?`. A hop that does not
  join does not compile; a longer path is refused when the program
  assembles. A path entering more than `worth_query_open::MAX_FOLLOW_NODES` (256) rows
  refuses the commit with `FollowBudget`; it is never cut short.
- The spine decides such a row again when the row changes, when an edge on
  any hop of its path is added or removed, and when a row it reaches
  changes. Commits that touch nothing the rule follows do not run it.
- A refusal's message reaches the writer whatever they may read. Name the
  rule's condition, never a neighbour's field values.
- Rows reach `check` decoded through `decode_admitted(bytes,
  DecodeBudget::STORED)`: at most the inline byte bound, 64 levels of
  nesting and 2^20 items of variable-length collections (a fixed-width
  array's elements and a `BigInt`'s limbs are bounded by bytes alone). A
  typed write past that depth or those items is refused with
  `OverBudget` as it is encoded, so it never reaches the head; bytes laid
  out past the budget some other way refuse the commit with
  `HOST_INVARIANT` (`err.invariant()`). Decode your own stored bytes the same way, with a
  tighter `DecodeBudget::new(bytes, depth, items)` where you can.

```rust
#[derive(WorthRelation)]
#[worth(name = "pm.blocked_by", from = Task, to = Task)]
pub struct BlockedBy;

/// No done task waits on a task that is not done.
#[worth_query_decl::invariant(
    name = "pm.task_integrity",
    on = Task,
    scope = own_row,
    follows(BlockedBy),
    as = TaskIntegrity,
)]
pub fn task_integrity(tasks: ScopeRows<'_, Task>) -> Result<(), Violation> {
    for task in tasks.iter() {
        let blockers = task.reached(FollowPath::targets::<BlockedBy>())?;
        if task.get(Task::DONE)? && blockers.any(|b| Ok(!b.get(Task::DONE)?))? {
            return Err(Violation::new("a done task has an open blocker"));
        }
    }
    Ok(())
}
```

Reopening a blocker while a task it blocks is done is refused by the same
rule, on a commit, a same-branch rebase or a merge whose sides each kept
it.

```rust
/// From a task to its milestone's project, two hops.
const TO_PROJECT: FollowPath<Task, Project> =
    FollowPath::targets::<PartOf>().then_targets::<InProject>();

// In a rule over tasks (`#[worth_query_decl::invariant(..., follows(path = TO_PROJECT))]`):
//     task.reached(TO_PROJECT)?.any(|p| p.get(Project::ARCHIVED))?
```

**Host-bound rules.** A rule that depends on a home's configuration (a tenant's
budget, a plant's allowed materials) declares everything except its check.
`#[derive(WorthBoundInvariant)]` declares `name`, `on`, `scope`, and optional
`follows(..)` just like `#[worth_query_decl::invariant]`.
`#[derive(WorthBoundRule)]` declares `name`, `watch(..)`, and optional
`reads(..)` just like `#[worth_query_decl::rule]`. The program lists the rule
in `declare: [..]`, and each home binds its own closure when it opens:

```rust
#[derive(WorthBoundInvariant)]
#[worth(name = "pm.project_cap", on = Task, scope = children_of_parent)]
pub struct ProjectCap;
// A host-bound changed-row rule uses `#[derive(WorthBoundRule)]` instead.

let cap = Arc::new(tenant.task_cap);
let (home, _) = HomeBuilder::<Planner>::new(media, config)
    .bind_recipe::<TaskCount>(count_tasks)
    .bind_invariant::<ProjectCap>(move |_, tasks| match tasks.iter().count() > *cap {
        true => Err(Violation::new("project over its task cap")),
        false => Ok(()),
    })
    .open()?;
```

`bind_invariant` and `bind_changes` compile only for a bound rule of the
right kind that the program lists in `declare: [..]`. A refusal is `HOST_INVARIANT` (`err.invariant()`), the
same as for a declared rule, and rows are checked against the declaration
before the closure sees them. Every door lowers the program the same way:
`open`, `open_replica`, `restore_isolated`, `restore_through`,
`open_isolated` and `installed_release`. Each refuses with
`HOST_DECLARATION` (`err.code() == "HOST_DECLARATION"`) before touching the media if a declared bound rule has
no closure, if a rule is bound twice, or if a closure was made for any type
but the one whose declaration the program lists (even a same-named twin
over the same rows). Every rule, bound or declared, must name its entity,
and each entity it follows into, exactly as the program declares it: the
same table with fields in another order or under other names refuses with
`HOST_DECLARATION`. A refusal's message reaches the writer as written:
name the rule's condition, never a neighbour's field values. Two homes of one program in one process keep separate closures.
A reopened home decides each new commit, three-way merge, cherry-pick and
revert by the closures it binds now. A fast-forward, undo and redo land
commits that were already decided, and existing rows are not checked again
until a write touches them. The program's rule-set digest covers what each
rule declares, not the closure or function that decides it.

**Actions.**

- `writes_from(Edit, Connect)` composes the declared targets at compile time.
  Inside an installed action, call `draft.subaction(Edit { .. })?` to run
  `Edit`'s installed handler with its own subject, `requires`, and `written_by`
  authority while keeping one transaction.
  The outer action owns admission, approvals and effects. The program checks
  the combined targets, including fields, and refuses composing quorum,
  `fresh_auth`, or `basis = reviewed` subactions from a `basis = latest` action.
- `writes(..)` declares the action's direct targets. The derive implements
  `Writes<E>` for exactly those tables, so a draft cannot write anything
  else. `writes(Account::LABEL, Account::NOTE)` declares single fields
  instead: the action may `set` (including `None` to clear an optional field)
  or `add` exactly those
  (`WritesField<E, F>`), and a write of any other field does not compile.
  `ActionDecl::written()` records each `ActionWrite::Row` or
  `ActionWrite::Field` separately. The host checks ordinary and ordered
  writes against that declaration even for handwritten trait implementations.
  Only a whole-row declaration allows insertion, replacement or deletion.
- A rule's `Violation::new(..).witness(Account::CREDIT_LIMIT)` names the
  fields that witness it, and the refusal reports them.
- `effect = external` allows `draft.send(&msg)` for declared `WorthEffect` types.
- `fresh_auth(max_age_secs = 60, single_use)` requires a step-up proof.
- `requires = Shop::ApprovePo` (any built-in or `WorthAbilities` ability)
  runs the action only for a holder of that ability on its subject row,
  which it must see. It is decided before a keyed run replays its receipt
  and again inside the commit, so a revocation stops both. A step-up then
  asks for that ability instead of `Write`. Pass the subject row's ID to
  `act`. Writes inside the action still need their own grants.
  No schedule may fire it.

**Volatile observations.** Derive `WorthObservedChannel` on a binary payload,
add `#[worth(name = "cell.health", max_entries = 16384, max_bytes = 64,
stale_after_micros = 15000000)]`, and list `Health` in `declare: [..]`
in `worth_program!`. The byte limit includes the eight-byte column tag.
A worker with branch entry calls `session.report(sequence, health)?` (via `worth_query_ops::OpsSessionExt`) for
itself. Start at a positive sequence and increase it for each new report.
A duplicate cannot renew freshness. Each branch has its own entry limit per
channel. Stale reports retain their sequence and count toward the limit.
Deactivating a worker frees its capacity, and reactivation starts empty.

Place the worker's principal on the branch and grant readers `Read` on
that row. Use `session.observed::<Health>(worker)?` (via `worth_query_ops::OpsSessionExt`) for status and
`draft.require_fresh::<Health>(worker)?` (via `worth_query_ops::OpsDraftAdvancedExt`) for a decision. Publication refuses
a changed or expired input with `HOST_OBSERVATION_UNAVAILABLE` (`err.code() == "HOST_OBSERVATION_UNAVAILABLE"`). Only the
action's durable result survives recovery. Reopening, forking and rewinding
start with no reports on the new or rewound branch. Fast-forward merges
preserve the target branch's reports and sequence floors.

**Authorization.** `RebacPolicy::new().inherit_through::<Rel>()`
makes grants flow along a relation. For example, a grant on a folder covers
the documents filed in it.

**Assembly.** `ProgramDecl::of::<Planner>()?` assembles and validates the
program. A home will not open on a program that does not assemble.

Listing a type is the only way to declare it. A bound such as
`P: Declares<Rule, CreditLimit>` therefore proves that `P` installs that rule,
and implementing `Declares` by hand does not compile. The list names each type
and is as public as the program, so every listed type is too. Making a type `pub`
in a private module does not hide it: another crate can take the type out of
the list. To keep a type to your crate, declare the program privately and
publish a face of it that lists what others may use:

```rust
worth_program! {
    pub(crate) struct Whole;
    name: "acme.store",
    declare: [Notice, Secret, Record],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}
worth_program! {
    pub struct Store;
    face_of: Whole,
    declare: [Notice],
}
```

`Store` is the same program, with the same name, version, authorization and
stored rows. Applications open and hold `Home<Store>`. Your crate calls
`home.behind::<Whole>()?` for the same open home with the private types. No
other crate can name `Whole` or say that `Store` fronts another program.

## 4. Open a home and grant rights

Opening and configuring a home lives in `worth-query-open` (`HomeBuilder`,
`HomeConfig`, `CursorKey`, media and clock adapters), while runtime sessions
and reads live in `worth-query-host`, and operator maintenance/governance
helpers live in `worth-query-ops` (`OpsHome`).

```rust
use std::sync::Arc;
use worth_query_decl::{Ability, Rights, ScopeKey, Timestamp};
use worth_query_host::{grant_named, Grant, GrantTarget, HomeId, MAIN};
use worth_query_open::{CursorKey, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::OpsHome;

let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
let config = HomeConfig::new(HomeId::from_bytes([7; 16]), clock, CursorKey::new([7; 32]));
let (home, _report) = HomeBuilder::<Planner>::new(RamMedia::new(&RamDisk::new()), config)
    .bind_recipe::<TaskCount>(count_tasks)
    .open()?;

let (ada, _) = home.govern(|tx| tx.set_principal(b"ada", true))?;
// Rights on rows: granted on a disclosure scope (or a single entity).
let data = Rights::of(&[Ability::Read, Ability::ReadSensitive, Ability::Write]);
home.govern(|tx| tx.grant(&Grant::allow(grant_named(b"ada"), ada, data,
    GrantTarget::Scope(ScopeKey::DEFAULT))))?;
// Rights on the branch: the data abilities again, plus lifecycle rights.
let branch = Rights::of(&[Ability::Read, Ability::ReadSensitive, Ability::Write,
    Ability::Enter, Ability::Commit, Ability::Fork, Ability::Merge]);
home.govern(|tx| tx.grant(&Grant::allow(grant_named(b"ada@main"), ada, branch,
    GrantTarget::Branch(MAIN))))?;

let session = home.session(ada)?;
```

`OpsHome::new(&home).governance().find_principal(b"ada")` returns the principal a key names and
its `PrincipalStatus` (`Active`, `Suspended` or `Unknown`) without
registering or reactivating it. Only the home's owner can enumerate grants.
Use `home.govern_read` to inspect several facts on one snapshot, without a
commit or WAL write. The closure runs once and has no write methods.

```rust
use worth_query_ops::OpsGovernanceTxExt;

let (groups, grants) = home.govern_read(|g| {
    Ok::<_, Error>((g.principal_groups(ada)?, g.grants_reaching(ada)?))
})?;
```

Inside either `govern_read` or `govern`, `g.list_grants(target)` lists
installed grants on a target. `g.grants_held_by(ada)` lists direct grants
across all targets, including inherited branch grants. `grants_reaching`
also includes grants held by transitive groups. These lists include expired
grants and reflect the opening root, even after the attempt stages changes.
For a write that depends on any of these answers, read and write inside
the same `home.govern` closure. A change to a range it read, even an empty
one, makes the commit retry the closure.

**Placed principals.** In a program with a principal entity, a principal's
standing (registered, active, suspended) stays a home row that never
rewinds, while its row on a branch is ordinary branch state: an action
places it with `draft.place_principal(ada, Employee { .. })` (via `worth_query_ops::OpsDraftAdvancedExt`), relates it
(`w.relate::<Manages>(ada, bob)`), and may delete it or undo the
placement, which removes only that branch's row and edges. Placing one
already placed where the writer cannot see it refuses as `NotFound`,
exactly as an unregistered one does. A path rule
following such edges (`Hop::out::<SubmittedBy>()`, then
`Hop::back::<Manages>()`) decides on each branch by that
branch's edges alone, and an edge added or removed wakes the live reads it
moves. A home refuses to open on a path rule whose hop predicate compares
a field that is not open to every reader, whatever table the hop reaches.

**Durable leases.** Only actions on `MAIN` can change leases. Reading a lease
from any branch requires entry to `MAIN` and visibility of the subject at
its head. A holder may be unplaced, but a holder placed on `MAIN` must be
visible to the caller acquiring the lease. With write access to the subject,
call `draft.acquire_lease(subject, holder, prior, ttl)` alongside assignment
writes. Use `None` only for the first grant. After release or expiry, pass
`Some(generation)` from `session.pin()?.lease(subject)?` (via `worth_query_ops::ReadHeadOpsExt`). The holder with read access
or a controller with write access can call `draft.renew_lease` to extend the
deadline or `draft.release_lease` to retire the grant. Use a positive TTL in
whole microseconds. A branch undo leaves the Home lease intact. After commit,
check the current holder, generation, term and release flag and compare
`home.clock()?` with `expires_at` before use. Equality means expired.
`OpsHome::new(&home).next_lease_expiry()?` supplies the next wake for the Home owner.

**Self-service governance.** Through `worth_query_ops::OpsSessionExt`, `Session` changes grants and
memberships on the session principal's own authority, each change one
home transaction requiring a session on `MAIN`, judged as it
begins and again as it commits. Grants and memberships reach every branch,
so a row's `Protect` counts only as `MAIN`'s head holds it, for a
principal that may enter `MAIN`; a fork's own edges or placements never
confer it:

- `grant(&child)` installs a grant `delegated_from` a live, `delegable`
  allow the principal holds as its subject, on the same target, which the
  child only narrows (rights, window, purpose, ceiling; at most
  `MAX_DELEGATION_DEPTH` deep). A fork's copy of a grant delegates only
  what its `ForkGrantCeiling` left. Denies, emergency grants and replacing
  a grant the principal did not delegate itself refuse.
- `revoke(target, id)` needs `Protect` on the target (a row as `MAIN`
  holds it, a scope or a branch), or the principal to have delegated that
  allow. Every grant delegated below it grants nothing from
  then on, and the live views it disclosed to move at once.
- `add_member(member, group)` and `remove_member` need `Protect` on the
  group's row as `MAIN` holds it. A principal, or any row of the principal
  entity, is never such a group: its members would hold its every grant.

Every refusal has `err.kind() == RefusalKind::Authz` naming a missing `Protect` on the target
the call named, whether what it named exists or not, so a refused caller
learns nothing about grants or groups it may not see.

**Media.**

- `RamMedia` keeps the home in memory, for tests and previews.
- `FsMedia::open(path)?` keeps it in a crash-safe directory. Its storage
  refusals convert into `Error` with `?`. On Windows, use a local NTFS
  volume with a volume GUID, an unambiguous drive-letter path, a writable
  directory and a device that honors flushes. Network shares, GUID-only
  volumes and other filesystems are unsupported. WORTH checks the opened
  root and refuses reparse points (including links and junctions) beneath
  it when resolving storage names. Both file sync
  strengths and namespace sync use [FlushFileBuffers](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-flushfilebuffers)
  on writable handles. Only NTFS implements the
  [directory persistence guarantee](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-fsa/0de7dc40-9627-437e-a4df-c4696cdc3d02)
  in [Windows behavior note 80](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-fsa/4e3695bd-7574-4f24-a223-b4679c065b63).
- The `OpenReport` says whether this open `created` the home: the media held
  neither a checkpoint nor a journal.
- Both run the same engine above the `Media` seam.
- `HomeBuilder::new(media, config)` additionally registers producer
  functions (`.bind_producer::<W>(..)`), schedule handlers
  (`.bind_schedule::<A>(..)`) and host-bound rule closures
  (`.bind_invariant::<I>(..)`, `.bind_changes::<R>(..)`) before `.open()`.

For separate **New** and **Open** commands, pass the path directly to
the builder. A drive application can enroll its owner on creation and look
up that same principal on reopen.

```rust
use worth_query_decl::{Ability, Rights, ScopeKey};
use worth_query_host::{GrantTarget, PrincipalStatus, MAIN};
use worth_query_open::{DirectoryMode, HomeBuilder};
use worth_query_ops::OpsHome;

let grants = [
    (GrantTarget::Scope(ScopeKey::DEFAULT), Rights::of(&[Ability::Read, Ability::Write])),
    (GrantTarget::Branch(MAIN), Rights::of(&[Ability::Enter, Ability::Commit, Ability::Fork])),
];
let (drive, _) = HomeBuilder::<Drive>::directory(&path, DirectoryMode::CreateOnly, config.clone())
    .initial_owner(b"owner", grants)
    .open()?;
let (owner, _) = OpsHome::new(&drive).governance().find_principal(b"owner")?;
drop(drive);

let (drive, _) = HomeBuilder::<Drive>::directory(&path, DirectoryMode::ExistingOnly, config).open()?;
let (found, status) = OpsHome::new(&drive).governance().find_principal(b"owner")?;
assert_eq!((found, status), (owner, PrincipalStatus::Active));
```

`CreateOnly` accepts a missing or empty directory. A competing creator
cannot reopen the winner's home, even after it closes. `ExistingOnly`
requires an existing lock file, a matching `HomeId` and a checkpoint
root or journal record. It leaves missing paths and empty media untouched.
Both use the ordinary writer lock and accept the same producer, schedule
and rule registrations. Under that lock, recovery loads the checkpoint manifest
and replays the journal suffix before changing any stored bytes. A foreign
Home or incompatible image refused during admission keeps its epoch and
all its artifacts. A successful reopen runs normal recovery and advances
the epoch.

For inspection alongside a writer, use
`HomeBuilder::<Drive>::directory(&path, DirectoryMode::ExistingOnly, config).open_read_only()?.inspect(owner)?`.
Register producers and rules on the builder before calling `open_read_only()`.
The returned `IsolatedHome` exposes governed snapshots without sessions,
actions, checkpointing or a memo writer. It creates and writes no file.
Use `snapshot.can(principal, branch, ability, target)?` to check a permission
without opening a session. Branch targets select their own branch.
Its pins answer from a durable [memo](memoization.md) still
valid for the reader and keep a miss in memory.
It selects the last published durable prefix, excluding pending writes and
incomplete journal tails. Reopen to select a newer commit. A later durable
revocation can still withhold a read. Checkpoints and collections by a
writer in any process keep everything an open snapshot can read. The
space returns at a later checkpoint or collection, once the snapshot is
dropped or its process ends, so do not hold one longer than needed. The
file system must support shared file locks.

A trusted local tool that knows the key used at creation can call
`let pin = snapshot.inspect_named(owner_key)?;` and get the principal with
`pin.principal()`. Supply only a key authenticated by the application.
A key alone proves no identity. This checks ordinary MAIN access and
does not enumerate principals or report their standing. For an external
caller, use the authenticated principal for every operation.
`snapshot.list_branches(principal, prefix)?` returns readable names and IDs
in name order. `snapshot.lookup_branch(principal, name)?` treats a hidden
name as absent. Use the ID with `inspect_branch`.

If the creation key was discarded, trusted host code can read an application
record with `snapshot.govern_read(|g| g.record::<WorkspaceCreator>(&key))?`.
Here `key` contains the record's key fields. This is owner access to the
selected governance snapshot. Keep it private to the host. A stored
principal ID does not authenticate a caller. The reader cannot register
principals, grant rights or publish changes.

Use the authenticated principal and explicit branch IDs for inspection.
None of these calls requires MAIN access when reading named branches.

- `snapshot.history(principal, branch, None, 50)?` returns the newest
  first-parent log page. Pass `page.next()` as the third argument while
  it is `Some`. A cursor outside the branch history ends the log.
- `snapshot.branch_divergence(principal, branch, other)?` returns merge
  bases and ahead/behind counts. The caller must be able to enter both.
- `snapshot.inspect_saved_review(principal, target, source, &intent)?` returns the
  caller's disclosed merge review, including its digest and remaining
  conflicts. It requires entry on both branches and merge or approval
  authority on the target. Missing or withheld choices give `None`.
  Pass the same `BranchIntent` used to preview and save the choices, or
  `&BranchIntent::default()` for an ordinary review. A different intent or
  a changed head returns `MergePlanChanged`, even for a source-pinned review.

These reads and `inspect_branch` return `HOST_RELEASE_UNAVAILABLE` (`err.code() == "HOST_RELEASE_UNAVAILABLE"`) for
inaccessible and nonexistent branches alike, including a hidden branch
deleted after the snapshot opened.

`initial_owner` is optional. It registers an active principal and exactly the
requested grants in the first durable journal record. It adds no administrative
rights. Use it once with `CreateOnly`, a nonempty key and at least one distinct
target with nonempty rights. Invalid configurations fail before touching the
path. A crash before that record may leave a reserved directory. Preserve it
for explicit operator inspection. After that record, reopen with
`ExistingOnly` and check the current standing and grants. Opening never
elects another owner, restores revoked rights or reactivates a suspended
principal. Write application data separately through an authorized action.

Alongside `HomeId`, recovery requires the same declared program name,
index definitions, physical slots and retained derived output ordinals.
A release may append keyed producers in output ID order when their subjects,
emitted tables and emitted relations are all new. Inserting an output before
a retained slot would redirect stored targets and is refused. Assembly
orders implicit probes by entity and key fields, then explicit and field
indexes by declared name. It installs relations in name order and assigns
formula and uniqueness outputs in entity name order. Moving these declarations
between crates or reordering their lists preserves the layout. The order
of fields within a composite key still matters. Renaming an index changes
the layout, even when it shares a tree with another index. A different
program name returns
`REL_SCHEMA` with `incompatible program name`, even with identical layouts.
A direct relational schema without a name is a distinct installation.
Every relation the Home was written under must still join the same entities,
or the open returns `incompatible relation declarations`, because rights
inherit along stored edges. A release may add relations, not drop or redirect
one. Compatible releases may change the program version. Memo reuse and rule
rollout still apply their own checks. Deployment remains responsible for
the code behind extractors and producers.

**Durability and restart.** A durable receipt requires a synced journal
and a durably published manifest covering its position. Pending writes can
survive as a prefix. If a write loses its reply or returns
an uncertain outcome, reopen and reconcile using the original operation
key. Retrying under a new key can apply the operation twice.

**Interrupted recovery.** Use a filesystem with exclusive writer locks,
power-loss durable file and directory sync, atomic same-directory replacement
and durable truncation and removal. A process exit can leave a renamed file
visible even though its name would disappear on power loss. Recovery flushes
the retained WAL and its directory before publishing the cut. It reserves
a fresh epoch before trimming tails, retiring files and flushing the names
of adopted blob segments and upload logs. A custom medium must honor the
same guarantees. A shared mount or a synchronized folder is suitable only
if it provides all of them.

After another interruption, reopen with `ExistingOnly`. Each attempt scans
the current checkpoint and retained journal under the lock. There is no
saved repair cursor. A reserved epoch can be spent even when open fails.
This can expire a staged upload. Committed blobs remain governed by their
retained references. In-process snapshot pins end with the process.

Each open publishes one incarnation before returning. A lost reply can leave
that record durable. After 128 consecutive incarnation records, the next
open checkpoints the recovered state before adding another. Allow space for
that checkpoint. An interrupted checkpoint can be retried without adding
another incarnation. Continue to checkpoint ordinary application writes.

On `STORE_MEDIA`, stop automatic retries, restore free space or correct
the I/O fault, then open a fresh handle. A damaged or missing required
journal prefix returns `STORE_CORRUPT` before repair. Preserve that image
and use an independently verified recovery source. Checksums cannot identify
a complete rollback, recover lost media or compensate for false flushes.
All homes require `WRSTMAN3`. Store refuses `WRSTMAN2` and older media
without modifying them. Recreate disposable homes or use a separately
qualified migration. Standalone opens refuse cluster voter media. Preserve
the original voter media and identity together. A backup cannot replace
lost vote state.

**Configuration.** Start with `HomeConfig::new(identity, clock, cursor_key)`.
Supply a clock explicitly. The desktop execution profile leaves queries and
live evaluations at the caller's allowance. The server profile caps each at
the default job budget. Both use the
parallelism available to the process, falling back to one worker if the host
cannot report it. Override the policy with `.workers(ExecutionRequestPolicy::Automatic(n))`
or use `.workers(ExecutionRequestPolicy::Serial)` for single-threaded replay.
Use `HomeConfig::execution` with an `ExecutionProfile` to set independent
allowances for managed jobs, merge reviews, queries and live evaluations.
`HomeConfig::delivery` takes a `DeliveryPolicy` for live and internal queues,
change bytes, redo retention and live retries. Use `DeliveryPolicy::server()`
as the starting point to retain the server's larger live window.
`HomeConfig::schedule` takes a `SchedulePolicy` for per-schedule catch-up
and Home work retries. `HomeConfig::maintenance` takes a `MaintenancePolicy`
for cadence, continuation delay, sweep limits and wall-clock upload custody.
`HomeConfig::replica_routing` takes a `ReplicaRoutingPolicy` for concurrent
row requests, grant lifetime and response wait. Configure replication
checkpoint cadence separately with `StoragePolicy::replica`.

```rust
let config = HomeConfig::new(identity, clock, cursor_key)
    .execution(ExecutionProfile { managed_jobs: budget, ..ExecutionProfile::server() })
    .storage(StoragePolicy { cache: StorageCache::Shared(pool), ..StoragePolicy::default() })
    .delivery(DeliveryPolicy::server());
```

`StoragePolicy` sets segment sizes, blob batching, compaction and staging
leases. Select `StorageCache::Private(envelope)` for a private budget or
`StorageCache::Shared(pool)` to share a pool and its envelope across homes.
Set `batching` with `BatchingPolicy::with_admission` for
publication and `with_cohort` for WAL group commit. To replicate a large
checkpoint, set `ReplicaConfig::with_recovery_limits` on both peers.
The arguments bound inventory entries, physical bytes and logical bytes.

Use [`MemoBudget`](memoization.md) for resident and durable readings,
preview retention and producer nesting. `HomeConfig::query_policy` takes
a `QueryPolicy`. Live routing keeps up to 64 point ranges by default, then
uses their inclusive envelope and still checks every predicate. Ordered
listing starts with the requested page plus one row and doubles batches
up to `batch_growth_limit` (1,024 by default). `default_page_size` (100)
applies only when the query omits a limit. Changing it invalidates durable
memo generations because a producer or its children can return a query page.

`HomeConfig::relational_limits` takes `RelationalLimits`. The defaults allow
4,194,304 ancestry visits, 1,024 commits of entity author evidence including
replay, and 512 children per class move. A depleted history walk refuses
the operation. Exceeding the author budget gives `HistoryBoundExceeded`
and cannot satisfy a quorum. A class move over budget returns
`REL_CLASS_MOVE_LIMIT` before moving any member.

**Lifecycle rights.** `Enter`, `Commit`, `Fork`, `Merge`, `Approve`,
`Protect` and `Delete` are granted on a branch. Deleting a branch needs
`Delete` on it, and no merge or protect right.

**Branch and data rights are separate.** A branch grant never stands in for
rights on rows, and a row grant never lets a principal into a branch. To act
on a branch, a principal needs both. Deny grants (`Grant::deny`) always win
over allow grants. Groups are managed with `add_member` and `remove_member` (via `worth_query_ops::OpsSessionExt`).

## 5. Write through `Session::act` (installed actions, latest and reviewed runs)

Every write enters through an installed action declared with
`#[worth_query_host::action(...)]` and listed in `worth_program!`. Callers pass
only a typed input struct — never a closure receiving `&mut Draft`.

```rust
use worth_query_host::{Draft, Error};

#[worth_query_host::action(name = "planner.seed", writes(Project, Task))]
pub fn seed_plan(
    draft: &mut Draft<'_, Planner, SeedPlan>,
) -> Result<(EntityRef<Project>, EntityRef<Project>, EntityRef<Task>), Error> {
    let alpha = draft.insert(Project { name: BoundedString::new("alpha")? })?;
    let beta = draft.insert(Project { name: BoundedString::new("beta")? })?;
    let task = draft.insert_owned(alpha, Task {
        number: 1,
        title: BoundedString::new("write docs")?,
        done: false,
        cost: 300,
        edits: Counter::new(0),
    })?;
    Ok((alpha, beta, task))
}

#[worth_query_host::action(name = "planner.move_task", subject = task, writes(Project, Task))]
pub fn move_task(
    draft: &mut Draft<'_, Planner, MoveTask>,
    task: EntityRef<Task>,
    to: EntityRef<Project>,
) -> Result<(), Error> {
    draft.reparent(task, to)
}

let (alpha, beta, task) = session.act(SeedPlan {})?;

// Move the task under another project: authorized on the task and both
// parents, checked against `ProjectBudget` under `beta`, in one commit.
session.act(MoveTask { task, to: beta })?;
```

**Action input and retries.** Call `session.act(input)` for an installed
action. It returns `Result<A::Made, A::Refusal>`. Return `()`, an entity
reference, a key, or identities combined with `Option`, tuples of up to
four members, or `BoundedVec`. Read current values through a new pin.
Use `once_per = field` on the action to derive a key automatically.
Submit it with `session.act(input)`. A batch, subaction, or signed merge
cannot give that action its own receipt. When another principal executes a
plan, their identity scopes the key. An implicit actor subject must still
match the subject bound into the plan.
A declared key takes precedence over an explicit key. For a webhook or HTTP
request without a declared key, call `session.act_keyed(key, input)`.
Choose `IdempotencyKey::uuid_v7`, `windowed` or `unbounded` according to
the retention policy. The host binds the program, action name and version,
subject, canonical input, and any reviewed head and reads into one plan.
A matching retry returns the original identities. A different request
returns `Refused::IdempotencyConflict { .. }`. A retired key returns
`Refused::IdempotencyExpired`. Neither refusal runs the action again.

**Inline actions.** A `#[worth_query_decl::part(...)]` collects its action
methods and their `with = Resource` declarations. A handler accepting a part
draft can run in every program containing that part and its resources.
A handler accepting the whole program draft stays specific to that program.
For scheduled actions use `schedule` with no input or provide named inputs
such as `schedule(increment = 1)`. An optional `&Occurrence` comes before
the inputs. With `edits(insert)`, pass the new row directly to `session.act`.
Pass a `StagedBlobId` directly to an action accepting a staged upload.

**Inspect a plan.** Use `branch()`, `reviewed_head()` and `retry_policy()`
before execution. Repeating the same key is harmless. Two different keys
make the plan unusable. Check `error.stale_plan_reason()` to distinguish
a different branch, a changed head, an expired review and changed evidence.
`error.moved_heads()` gives the expected and current positions when a head
comparison supplied both. For a refused write, `error.write_violation()`
borrows its action, entity, field, verb and reason. An authorized step-up
refusal supplies its intent and target through `error.step_up_challenge()`.

**Write what the reader reviewed.** Actions default to `basis = latest`.
For an edit that requires the exact revision a reader saw, declare
`basis = reviewed` on `#[worth_query_host::action(...)]` and register the
action in the program or part.

```rust
use worth_query_ops::OpsSessionExt;

#[worth_query_host::action(
    name = "planner.approve_cost",
    subject = task,
    writes(Task::COST),
    basis = reviewed
)]
pub fn approve_cost(
    draft: &mut Draft<'_, Planner, ApproveCost>,
    task: EntityRef<Task>,
    cost: i64,
) -> Result<(), Error> {
    draft.set(task, Task::COST, cost)
}

let shown = session.durable_shown()?;
show_cost(shown.pin().view(task)?.cost)?;
let key = IdempotencyKey::unbounded(operation_id);
let plan = session.plan((shown.head(), key, ApproveCost { task, cost }))?;
let result = session.execute(&plan, None)?;
```

You can also keep the head of the `Shown` offered by a live display.
`act` and `plan` accept latest actions. `plan` takes a reviewed
action and the head that the reader saw. A proof must cover `plan.intent()`.

**Retry after a restart.** Before submitting the write, save
`let token = shown.review_token()?` with the original idempotency key and action input.
Use a stable, secret `CursorKey` across opens. A new key
invalidates outstanding tokens. On reconnect, select the same durable
branch as the same principal and purpose, then recover the original review.

```rust
use worth_query_ops::OpsSessionExt;

let reviewed = session.decode_reviewed_head(&token)?;
let key = IdempotencyKey::unbounded(operation_id);
let plan = session.plan((&reviewed, key, ApproveCost { task, cost }))?;
let retry = session.execute(&plan, None)?;
```

The token authenticates the revision originally shown. Sampling a newer
revision changes the request and can lead to `Refused::IdempotencyConflict { .. }`. A matching
receipt replays even after the original write moved the head. WORTH checks
current permissions again before releasing the receipt. An altered token,
a different reader or purpose, or a token from another branch or Home
returns `REL_FOREIGN_VIEW` (`err.code() == "REL_FOREIGN_VIEW"`). An action requiring a single-use step-up
needs a fresh proof on retry if the original was spent.

**Pre-execution approvals.** Declare the quorum and the case producer on
the action. Include the action, subject entity and ability set in the
program. Here two principals with the `Role::Qa` branch ability must approve
the same projected revision and input.
Each also needs `Read` on that row. Repeating an approval replaces that
principal's earlier one for the same action, branch and subject.

```rust
const TWO: QuorumExpr = QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::new(2).unwrap(),
    ability: Role::Qa.ability(),
    distinct_from_authors: true,
};

#[derive(WorthEntity)]
#[worth(binary, name = "qms.release_basis")]
pub struct ReleaseBasis {
    pub revision: i64,
}

#[worth_query_host::read(program=Qms,name="qms.release_case")]
pub fn release_case_of(reads:&Reads,eco:EntityRef<Eco>)->Answer<ReleaseBasis> {
    let revision = reads.field(eco, Eco::REVISION)?
        .present().ok_or_else(|| Error::not_found_entity(eco.id()))?;
    Ok(ReleaseBasis { revision })
}

#[worth_query_host::action(
    name = "qms.release",
    version = 2,
    subject = eco,
    writes(Eco),
    quorum(TWO, reviewing = release_case_of)
)]
pub fn release_eco(
    draft: &mut Draft<'_, Qms, ReleaseEco>,
    eco: EntityRef<Eco>,
    revision: i64,
) -> Result<(), Error> {
    draft.set(eco, Eco::RELEASED, revision)
}

let (home, _) = HomeBuilder::<Qms>::new(media, config)
    .open()?;

let session = home.session(author)?;
let plan: Plan<ReleaseEco> = session.plan(ReleaseEco { eco, revision: 7 })?;
for reviewer in [&qa_one, &qa_two] {
    match reviewer.branches().approve(plan.proposal()?)?.outcome() {
        ApprovalOutcome::Recorded => unreachable!("branch vote"),
        ApprovalOutcome::Counted => show_counted(),
        ApprovalOutcome::AlreadyCounted => show_duplicate(),
        ApprovalOutcome::Discarded(why) => show_discard(why),
    }
}
let readiness = session.branches().approval_readiness(plan.proposal()?)?;
// Use `worth_query_ops::OpsReadinessExt::details(&readiness)` to inspect per-clause counts.
if readiness.is_ready() {
    session.execute(&plan, None)?;
}
```

The three `show_*` calls represent your UI. Only `Counted` adds a vote for
this plan. A repeat leaves one vote. A subject author can record a vote
that returns `Discarded(ApprovalDiscard::AuthorCannotApprove)`. The receipt
describes that write, and current grants and authorship decide later tallies.

Group quorums count only members of a group principal who also hold
`Approve` on the target. `QuorumExpr::Group { count, group, .. }` and
`ApprovalClause::group` name a group whose id is fixed when the program is
built. For groups created at runtime, such as SCIM or org groups, use
`QuorumExpr::BranchGroups`. It reads the thresholds that governance installs
on each branch. A branch without thresholds stays unmet. `QuorumExpr::All`
lets one approver satisfy every clause they qualify for.
`QuorumExpr::AllDistinct` and `distinct_signers` need a different signer
for each counted slot. The tally finds an exact assignment of signers to
slots, so the order of votes never matters:

```rust
const RELEASE: QuorumExpr = QuorumExpr::AllDistinct(&[
    ApprovalClause::ability(NonZeroU8::new(2).unwrap(), Role::Qa.ability(), true),
    ApprovalClause::ability(NonZeroU8::MIN, Role::Lead.ability(), true),
]);
const TEAMS: QuorumExpr = QuorumExpr::BranchGroups { distinct_signers: true, distinct_from_authors: true };

let one = NonZeroU8::MIN;
home.govern(|tx| tx.set_approval_group(MAIN, quality, Some(one)))?;   // no groups: unmet
home.govern(|tx| tx.set_approval_group(MAIN, structural, Some(one)))?;
assert_eq!(home.govern_read(|g| g.approval_groups(MAIN))?.len(), 2);
home.govern(|tx| tx.set_approval_group(MAIN, structural, None))?;
```

Each edit reads the installed groups in its own commit and changes only the
one it names, so two stewards adding different groups at once keep both.
Leaving a group discards that principal's vote with `LacksAbility`.

A steward acting on its own authority checks that authority in the same
commit as the change. Inside `home.govern`, `require_branch_right(steward,
branch, Ability::Protect)` reads the steward's grants through the
transaction, so a revocation that lands first makes the whole change fail
and one that lands meanwhile runs it again, refused:

```rust
use worth_query_ops::OpsGovernanceWriteExt;

home.govern(|g| {
    g.require_branch_right(steward, MAIN, Ability::Protect)?;
    g.set_approval_group(MAIN, quality, Some(one))?;
    g.link_principals(old, new) // same commit, same check
})?;
```

`g.protected_branches(steward)` (via `worth_query_ops::OpsGovernanceTxExt`) lists every branch whose protection is not
`BranchProtection::open()`, with its name, protection and approval groups,
whatever the steward may enter. It refuses a steward without `Protect` on
`MAIN`, checked in the same attempt. `session.branches().list` shows only
the branches its reader may enter, so it is no governance summary.

One person can author under an old identity and vote under a new one.
`home.govern(|tx| tx.link_principals(old, new))` (via `worth_query_ops::OpsGovernanceWriteExt`) records that both identities are
the same author. Links are transitive and permanent. They only affect author
separation, and no grants or standing move. Once linked, a vote by any
linked identity on a subject that another linked identity authored returns
`AuthorCannotApprove`. This holds for single-commit and multi-commit
merges. `g.linked_principals(p)` (via `worth_query_ops::OpsGovernanceTxExt`) lists the links for audit. Authorship that
cannot be read fails closed with `AuthorsUnknown`.

Pass the same handle throughout. Inspect it with `plan.subject()`,
`plan.input()?` and `plan.digest()`. Execution uses the frozen input.
A different input needs its own preview and approvals. On a fresh attempt
or an unused key, a changed case returns `RefusalKind::StalePlan` before
asking for or spending step-up authentication. Issue the proof for
`plan.intent()`. A fresh attempt cannot spend the plan twice,
even after undo.

If you lose a committed reply, retry with the same plan, key and request.
A spent proof returns `HOST_STEP_UP_REQUIRED` (`err.step_up_subject()`) even if the write changed
the case. Supply a fresh proof for the same intent to receive
the original identities. The write runs only once.

Preview requires complete subject disclosure. Readiness is advisory.
Check `readiness.reason` when the verdict is `Unknown`. An absent or
partially disclosed subject gives `SubjectUnavailable`. A reader without
access to branch account identities gets `AccountIdentitiesHidden` even
when no one voted. That reader can still see the outcome of their own
vote. Reporting whether other votes reached quorum would reveal them.
When accounts are visible, an unmet author-separation rule can report
`Fail` with `HistoryBoundExceeded` or `AuthorsUnknown`. Execution checks
the complete quorum and current rights again. To allow an audited bypass,
add `bypassable_by = Role::Override` to the declaration. Every execution
of a quorum action goes through `session.execute(&plan, None)`.

**Reviewing an action.** Declare the read and the action together in the program. The read returns a binary record with the fields reviewers may see.
The host evaluates it anew for each preview, vote, readiness check and
execution attempt. A change to the action, input, subject, producer name
or version, canonical output or ordered answer identities changes the
digest. Unrelated edits and reads that project to the same output keep
the votes. `CaseChanged(field)` names an open difference. A hidden or
unavailable difference gives `Unknown`.

For a human, computed or job answer, put an `AnswerRef<Finding>` or
`Option<AnswerRef<Finding>>` field in the case row. Declare the subject
field in the producer's `reads(Finding::PART, ...)`. Pass the answer's
`EntityRef<Finding>` in the action input or read it from the subject.
Set the field with `reads.answer_ref(input.finding)?`. Each evaluation
resolves the citation on its own pin, including after a cold reopen.
The host binds the answer identity and supplied value into the digest
and checks standing again at seal. A retired or undisclosed answer
cannot authorize the action, even when the input returns to its old value.
`plan.deadline()` includes the earliest case or answer validity limit.
Use `branch_quorum = TEAM` for an action reviewed against a branch
contribution through `session.branches().review_action(source, input)` or a signed merge. A case
quorum cannot authorize publication of a branch.

**`Draft` methods.**

- rows (branch and home rows alike): `insert`, `insert_keyed`, `insert_child`, `insert_owned`, `reparent`, `move_scope`, `set` (pass `None` to clear an optional field), `add`
  (for `Counter`), `delete`;
- per-field write authority: annotate entity or identifiable-relation fields with `#[worth(written_by(ClosePeriod), initial = PeriodState::Open)]` so only the listed actions may mutate the field and `New{Entity}` populates the initial value; `written_by` also guards deletes and cascade deletes (direct `delete`, `unrelate_identified`, owned descendants, `on_delete = cascade` sources, and identified edges removed with a deleted endpoint), refusing unlisted actions once a guarded field has moved off `initial` (or whenever a closure member is undisclosed to the principal);
- `draft.get_row(id)?` returns an optional full row (seeing the attempt's own
  writes). A withheld field refuses the read with `HOST_WITHHELD`
  (`err.withheld_field()`). Use `draft.read_field(id, field)?` to read just one
  field.
- relations: `relate`, `unrelate`; for an identifiable relation (via `worth_query_ops::OpsDraftAdvancedExt`), whose
  edges follow their rows (`relate` and `unrelate` refuse it),
  `relate_identified` (returns its `RelationId`), `rewire`, `set_payload`,
  `unrelate_identified` and `edge`;
- aspects and records: `put_record` (permanent records) and `delete_record` (plus `set_aspect`, `write_expiring_record` for records declared `#[worth(name = "..", expiring)]`, and `scan_records` via `worth_query_ops::OpsDraftAdvancedExt`);
- preconditions: `draft.require(Precondition::{Stamp, Before, GrantStands, PrincipalActive, PrincipalKeyActive, Unbroken})` and `OpsDraftAdvancedExt::expect_field` (the whole field: every
  member of a set);
- secrets: `seal`, `rotate`;
- effects and time: `draft.send(&msg)` for declared `WorthEffect` types; `schedule`, `unschedule` (via `worth_query_ops::OpsDraftExt`);
- commit metadata: `summary(..)`, `in_scope(..)`.

**Rows shared by several owners.** Declare a branch entity with
`#[worth(name = "design.chunk", witnessed)]` and include it in the action's
`writes`. Run the action on the case row. For a chunk with an optional blob,
publish the fields and attachment in that action.

```rust
use worth_query_ops::OpsDraftAdvancedExt;

let id = draft.insert_witnessed(key, chunk, &[supplier.id()])?;
draft.attach_blob(id, Chunk::DATA, ticket)?;
```

The case is always included. The key, subject and sorted, distinct witnesses
identify one row. The actor needs write access to the case and read access to
every contributor, including the case. Use existing, independently placed
rows as witnesses. Readers need all those reads for queries and `open_blob`.
An action on the same case can retire an old chunk with `draft.delete(old)?`
while publishing its replacement. Removing any witness silently removes the
chunk too. Witnessed tables admit no class, relation or unique key. A producer
owns its output tables exclusively. Job admissions use the agent as subject,
so place the agent's principal row before admitting witnessed output.

**Keyed rows.** Declare `#[worth(name = "...", keyed = MyKey)]` where `MyKey: WorthKey`.
`draft.insert_keyed(&key, row)?` inserts a branch row under
the id its table, the draft's scope and `key` derive, the same on every
branch. Readers and later writers reach it with
`EntityRef::<Part>::keyed(scope, &key)?` without a lookup. The writer needs
`Write` on the scope itself, checked before the key is: a right reaching
rows only through a relation or path rule does not admit a keyed insert.
A key already taken refuses with the uniqueness law and never overwrites;
a key taken out of the writer's sight refuses with `RefusalKind::NotFound` (`err.not_found()`) for
that id. Two writers racing for a key land one row. Two branches that
insert a key alike merge into one row carrying both branches' children
and relations. Plain fields they set unalike, and counters they open at
unequal counts, conflict as `BothModified` (`ConflictReview::resolve` resolves
them); other fields merge by their declared law. Owned rows, principals,
co-disclosed children and home rows take no scope key. The key names
the row, not one lifetime: after a delete it inserts again under the same
id, and a row moved with `move_scope` keeps the id of its first scope, so
the key there stays taken.

**Choosing a scope.** Drafts start in `ScopeKey::DEFAULT`. Use
`ScopeKey::named("commercial")` for a stable partition or
`ScopeKey::derived("vendor", id)` for a partition keyed by domain bytes.
Use the same constructor when granting access and when calling
`draft.in_scope(scope)`. Names and namespaces must be nonempty. The
three families are disjoint. Within a family, distinct inputs can collide
in the 62-bit hash. Account for that risk when designing access boundaries.

**Keyed children.** For a row disclosed with an owner and declared
`#[worth(keyed = ParamKey)]`, use
`draft.insert_child(owner, &ParamKey::new("w"), row)?`. Its reference
field must point to that owner. The owner ID takes the place of a scope in
the key, so a scope move preserves the handle and a replacement owner gets
distinct children.

**Moving a row.** Declare `#[worth(writes(Task))]` on the action and call
`draft.move_scope(task, destination)?` with an `EntityRef<Task>` and a
`ScopeKey`. The reference stays valid. The writer must see the row and
hold `Write` in both scopes. A hidden row gives the same result as a
missing row. Move a co-disclosure owner to move all its children (up to
512). A direct child move fails the graph law. Move related rows together
in the same action when their relation requires a shared scope. A grant,
relation or uniqueness failure leaves the branch unchanged.

**Concurrency.** Concurrent writers on one branch are rebased by the spine.
An action can retry when a competing commit changes a row it read or the
scope of an invariant it touched. A grant window opening or closing before
seal can also invalidate the disclosure of an input field.

**Ordered edits.** Inside one `act`, pass authored inputs
in order. For example, this action sets each account's label from another
account, including a label assigned earlier in the same batch.

```rust
draft.edit_ordered(
    &copies,
    |view, &(from, to)| {
        let label = view.read_field(from, Account::LABEL)?.ok_or_else(|| Error::not_found_entity(from.id()))?;
        Ok((to, label))
    },
    |stage, (to, label)| stage.set(to, Account::LABEL, label),
)?;
```

**Keep a worker with its screen.** Any registered question (or
`#[worth_query_host::question]`) with `question = EntityRef<E>` works directly
with `DisplayQuestion<Program, Q, Answer>` (where `Answer` defaults to
`Q::Output`). Keep one `DisplayQuestion` for each independent question on
the screen.

```rust
let mut question = DisplayQuestion::<Planner, ScreenCost, Cost>::new();
// On every offer, before accepting it
let delivery = match question.want(offer.shown(), task, |ticket, input, stop| {
    workers.start(ticket, input, stop)
}) {
    Ok(()) => display.accept(offer)?,
    Err(error) => display.refuse(offer, error)?,
};
// When the worker replies
question.finish(ticket, JobEnd::Answered(cost))?;
if let Some(shown) = display.shown() {
    if let Some(JobStanding::Answered(cost)) = question.standing(shown)? {
        show_cost(*cost)?;
    }
}
```

WORTH carries the running worker or finished answer across unrelated edits.
Changing a field the producer read, adding the first match to an empty
query, or reaching a selected deadline starts a new attempt. The old token
is cancelled. Late replies cannot replace the new result. A ticket is
single-use and specific to its producer. A different pin of the same type
has no standing until you call `want` on it. Call `withdraw()` on display
withdrawal, or before explicitly retrying a failed launch.

With `worth_query_ops::ReadHeadOpsExt` in scope, use
`shown.pin().compute_job(budget, stop)?` for bounded work on a held pin, or
`session.pin()?.compute_job(budget, stop)?` for the current head.
Run `job.run(|ctx| ..)`, mapping with `ctx.work().map_ordered(..)`. The home
narrows the budget to `ExecutionProfile::managed_jobs`, and a run that passed
its budget or was cancelled refuses even if the callback carried on.
Set `ExecutionProfile::merge_reviews` to bound each merge preview, review
and readiness check.
For work with no snapshot use `detached_compute(policy, budget, stop, run)`.
Only the foreign meter adapter uses `Work::lend` to settle arithmetic.
Applications never build a root `Work`, a never-cancelled token or a
worker pool of their own.

The home worker policy bounds the batch. Use `view.work()` for nested
calculations. Pure kernel libraries can take `&worth_exec::Work` directly.
The host re-exports this type as `Work`. Pass the callback's child to
`map_ordered` so nested maps can borrow idle workers and share the
request's budget, cancellation token and worker lease. Simultaneous outer
maps share the Home's worker limit, including their calling threads. Idle
requests hold no slots.

Call `draft.limit_settlement(budget, stop)` (via `worth_query_ops::OpsDraftAdvancedExt`) inside an action to bound
producer and invariant work and allow cancellation until publication
admits the WAL cut. Repeated calls tighten the ceilings and keep every
stop token. A stopped attempt publishes nothing. Once admitted, the
operation completes under the usual durability and recovery rules.
Actions without an explicit limit keep the platform defaults.
Evaluations must be deterministic and may repeat. Read through the supplied
view under the action's opening authority. Keep both callbacks free of
external effects. Only the serial stage can write. It supports `set`,
`insert`, `insert_keyed`, `insert_owned`, `relate`, `unrelate` and `delete` within the
action's declared writes. Attachments and effects stay outside the batch.

When coordinates repeat across floors, declare
`#[worth(name = "map.rooms", on = Room, spatial(floor; area))]` on a
`WorthIndex` (or inline `#[worth(index(spatial, partition = floor, name = "map.rooms", handle = Rooms))]`
on `Room::area`). For a `u64` floor and a `SpatialBox<3>` region, use
`pin.probe::<Rooms>(Rooms::overlapping_in(2_u64, region))?`.
The partition field must support equality and WORTH's ordered key encoding.
The box can have one, two or three axes. Both fields must be present and
disclosed to match. Boxes touching at the boundary match.

Register the query in the program's `declare: [..]` list to follow one window.

```rust
#[worth_query_decl::listing(name = "map.rooms_in_view", from = Room, public)]
pub struct RoomsInView {
    #[worth(on = Room::FLOOR, cmp = Eq)]
    pub floor: u64,
    #[worth(on = Room::AREA, overlaps, within = Room::FLOOR)]
    pub window: SpatialBox<3>,
}

let mut page = session.live(RoomsInView { floor: 2, window: region }, Pace::immediate())?;
let frame = page.poll()?;
```

The matching `spatial(floor; area)` index serves the first page. For
`spatial(area)`, omit `within` and the floor parameter. Opening a program
without the matching index returns `HOST_DECLARATION` (`err.code() == "HOST_DECLARATION"`) naming the query.
The floor equality fixes a partition. Without an equality the window can
still filter rows across partitions. Apply deltas on movement inside,
into and out of the window. Replace the whole page on a reset.

The same probe works with `probe_owned` and `probe_earlier` inside the
specified owner, and inside an installed recipe for persisted reads.
A miss tracks that floor and region. Moving a room between floors updates
both grids. A change confined to a third floor leaves both subscriptions
alone. Changes to authorization independently fence memo reuse.

For example, a book owns entries with a spatial index on their areas. A
reader can discover just the entries affected by moving a record. Supply
the old and new regions, deduplicate their hits and pass that list to
another ordered edit in the same action.

```rust
let mut affected = Vec::new();
draft.edit_ordered(
    &[old_area, new_area],
    |view, area| view.probe_owned::<ByArea>(book, *area),
    |_, hits| {
        for hit in hits {
            let id = hit.id()?;
            if !affected.contains(&id) {
                affected.push(id);
            }
        }
        Ok(())
    },
)?;
```

Use `probe` for the whole index, or `probe_owned` for one parent.
Each `WorthIndex` generates its own typed `Probe` and constructors:
postings/set indexes accept `MyIndex::exact(k)`, `any(ks)`, `all(ks)`, and
`range(lo, hi)`; intervals accept the point `T` directly (or `MyIndex::stab(t)`);
spatial indexes accept `SpatialBox<D>` directly (or `(partition, area)` /
`MyIndex::overlapping_in(partition, area)`); ordered indexes accept
`MyIndex::exact(k)`, `pred(k)`, and `succ(k)` (with `.inclusive()`,
`.bounded_below(...)`, and `.bounded_above(...)`) — all checked
at compile time with zero raw `Value` or runtime type mismatches.

For an index declared with `ordered(group, position, sequence)`, pass the
typed tuple `(i64, i64, i64)` directly. For example,
`MyIndex::pred((1, 20, 0))` finds the greatest visible key strictly below
that tuple; `MyIndex::succ((1, 20, 0))` searches strictly above it. To stay
within group 1, chain `.bounded_above((1, i64::MAX, i64::MAX))` (or
`.bounded_below(...)` on `pred`, and `.inclusive()` to admit the query key
itself). All visible ties at
the nearest key return in entity order. An edit tracks through that key,
or through the endpoint when empty. A change beyond it leaves the read valid.
Use `neighbors::<Link>(id, limit)` for outgoing edges or `neighbors_in`
for incoming edges. Inspect `truncated()` even at limit zero. The
`neighbors_before` and `neighbors_in_before` variants use the opening
head, so they can recover links lost by a deletion.

An accepted change can invalidate a speculative answer, including an empty
probe, an omitted neighbor or a refusal. The executor reevaluates it on the
accepted prefix. A failed batch rolls back its writes. Even when the action
handles the failure, deciding reads still fence publication. The action
commits once and may itself retry.

**Probing during settlement.** Give each support its own disclosure owner,
for example a `Track` unique on `(calendar, support)`. Declare the emitted
`Span` and its reader `Marker` with `disclosed_with = Track`, and include
both tables in the reader's `reads`. One marker per track and time can
resolve its adjacent starts and the spans covering that time without
scanning the track. For `ordered(start, label)` and `interval(start, end)`
the callback can use the following reads.

```rust,ignore
let track = reads.read_field(id, Marker::TRACK)?;
let time = reads.read_field(id, Marker::TIME)?;
let left = Starts::pred((time, 0_u64));
let right = Starts::succ((time, u64::MAX));
let before = reads.probe::<Starts>(track, left)?;
let after = reads.probe::<Starts>(track, right)?;
let covering = reads.probe::<Windows>(track, time)?;
```

Each accepted stage updates private indexes before later callbacks run.
A ranked reader sees emitted spans through its rank from earlier stages.
From its own stage it sees only strictly lower ranks, so the first rank
sees none. A probe of a later stage refuses even when empty, and catching
the refusal does not save the commit. A final unranked reduction sees all
accepted ranks. Stabs include both endpoints and return hits in rank order. Neighbor subscriptions stop at the nearest
key, including ties. When only one row is needed, use
`reads.probe_first::<Starts>(track, &left)?`. For either predecessor
or successor it returns an optional reference to the lowest visible entity
ID at the nearest key. Higher-ID ties at that key neither fill a result
vector nor wake the reader. Other probe kinds are refused. Box subscriptions
use the original coordinates. Empty answers also fence publication. Read
fields of the returned rows separately when the output depends on their
values as well as their identities.

Declare `probes_earlier(Windows)` and use
`reads.earlier().probe::<Windows>(track, &probe)` when a ranked producer
needs the completed outputs of earlier ranks, including their later stages.
This excludes the current rank at every stage and tracks empty answers in
the same disclosure partition as `probe`.

**Reading one input.** Suppose two earlier edits both emit spans covering
position 5 in a document. Declare an acyclic relation `DependsOn` from edit
to edit, a ranked producer with `reads(Edit::POSITION, Span::START)`,
`predecessor(DependsOn)` and `probes(Windows)`, and the interval index
`Windows` on its emitted spans. Select an input edit and pass it
directly to the producer read.

```rust
let spans = reads.predecessor::<DependsOn, Windows>(input, 5_i64)?;
let holder = reads.predecessor_named::<DependsOn, Span>(input, name)?;
```

The disclosure owner remains the document. Only emissions rooted at
`input` qualify, including its later stages. An existing input outside the
document's class stops settlement with `OutsideClass`, even without a
direct edge. A missing input or an in-class input without a direct edge
yields an empty answer. A dependency must lead strictly down in rank.
For a producer on an emitted row the edge starts at its authored root.
Keep these dependencies in the root footprint when declaring stage
footprints.

Use `Exact` or closed `Range` on a multikey index, `Stab` on intervals,
`overlapping` on spatial boxes, or a predecessor or successor seek on
ordered keys. Empty answers track the same predicate. The name lookup
tracks the exact live holder. Use `resolve_name` for lineage traversal.

**Maintaining a causal order.** When a ranked producer's authored
`u64` position follows precedence edges, annotate the rank field directly
with `#[worth(rank(group = Member, along(Before, Precedes)))]`:

```rust,ignore
#[derive(WorthEntity)]
#[worth(name = "pm.task", disclosed_with = Project)]
pub struct Task {
    pub project: EntityRef<Project>,
    #[worth(rank(group = Member, along(Before, Precedes)))]
    pub position: u64,
}
```

Link each participating task through `Member` to its disclosure owner.
An edge in either listed relation puts its source before its target
within that owner. Both the membership relation and every ordering edge
must be plain relations. An identifiable relation can be hidden independently
of the positions it changes. A cycle in the union of the ordering edges
refuses the commit and appears as a law conflict in merge
review. Adding a topological rule changes the home's layout binding.
Rank edits merge provisionally by last writer. Deleting a task wins over
a rank change alone. Edits to its other fields still conflict with deletion.

Before producers run, WORTH keeps complete, distinct positions that satisfy
every edge. To repair a crossing, it assigns the existing positions in
ascending order, choosing the ready task with the lowest current position,
then entity ID. A missing position sorts at `u64::MAX`. Only missing or
duplicate positions cause the whole scope to be numbered from zero. Only
changed positions are written. The
[executable example](../crates/worth-query-open/tests/suite/topological_ranks.rs)
shows branch edits, preview, landing and reopen.

**Asking whether one task precedes another.** Import `WorthReach` from
`worth_query_decl`. Give each question a name, its row type and a finite
budget. For example, a stockroom can follow both kinds of precedence.

```rust,ignore
#[derive(WorthReach)]
#[worth(name = "stock.pick_order", over = PickTask,
        along(AuthoredBefore, AisleBefore), rows = 4096, edges = 16384)]
pub struct PickOrder;

// `PickTask::rank` carries `#[worth(rank(group = Member, along(AuthoredBefore, AisleBefore)))]`
// and `worth_program!` lists `declare: [..., PickTask, PickOrder, ...]`.
```

Opening the program checks that every relation belongs to one rank rule
on `PickTask`. Call `reads.reaches::<PickOrder>(from, to)?` to ask the
question. A required producer declares `reaches(PickOrder)`.

The same rank rule governs `ReadHead`, `Reads` and `Draft`.
A confined memo declares the table and the relations and enables
dynamic reads. Probing an empty adjacency records a dependency too, so
inserting the first edge can change a cached answer.

A visible, admitted task reaches itself. Other paths stay inside one
membership owner. Only disclosed edges and rows spend fuel. The root
counts as one row, at depth zero. Optional `depth` defaults to `rows`.
A settled rank can exclude a branch at or above the target, but only a
path proves a positive answer. Drafts follow provisional edges without
using ranks. If the walk cannot decide within its budget, propagate
`Error::reach_incomplete()` (returning `Option<(&'static str, TraversalLimit)>`). The limit is
`TraversalLimit::Depth`, `Rows` or `Edges`. Only a completed negative
search returns `Ok(false)`. See the
[stockroom tests](../crates/worth-query-open/tests/suite/stockroom/pick_order.rs).

**Deriving stages.** Schema assembly always assigns each ranked producer
to its earliest layer. Manual stage numbers are rejected. For example, suppose a
producer called `Cells` emits `Span`. The following reader can probe the
spatial index on the emitted rows, including its own rank.

```rust,ignore
#[derive(WorthProducer)]
#[worth(name = "drawing.mesh", subject = Booking, output = u64,
        reads(Booking::{AREA, TRACK}), probes(Areas),
        rank = Booking::POSITION, owner = Booking::TRACK)]
pub struct Mesh;
```

A second reader of those same cells can run alongside `Mesh`. Declare
`uses(Mesh, MassProperties)` on the consumer and call `reads.output` for
those scalar outputs. Use `uses_earlier(P)` or `reads_earlier(Span::START)` for
strictly earlier ranks on the same root. A ranked producer that reads
its own emitted table sees only earlier ranks.

WORTH infers order from the subject, fields, links, indexes, names and
footprint inputs. Register the producers in any order. A recursive group
must share a rank root and every cycle must cross a strict rank decrease.
Editable formula groups check the active expression on each edit. For an
illegal cycle, `Error::producer_order()` gives the problem and a stable path
from each reader to its supplier.

**Declaring footprints.** Every ranked producer needs a scheduling
contract. `HomeBuilder::open` returns a refusal whose
`Error::missing_ranked_footprint()` names `(producer, root)`
when a binding is missing. An authored root projection is inherited by
all stages without an override. A producer naming a source must also
register its own `bind_stage_footprint`, even when the root has a projection.
A sibling's override cannot satisfy a missing declaration.

Bind a cheap, deterministic projection of one
open authored field on the ranked root. For a stored `SpatialBox<3>` the
binding can be as small as this.

```rust,ignore
use worth_query_open::Footprint;

let builder = builder.bind_footprint(Feature::BOUNDS, 1, |bounds| {
    Footprint::SpatialBox3D { scope: None, min: bounds.min(), max: bounds.max() }
});
```

For efficient scheduling, project the item's expected reads and writes,
including emitted children. Boxes and `Footprint::Interval { low, high }`
include their endpoints. For a sensor covering separate zones, return
`Footprint::SpatialBoxes3D { scope: None, boxes: vec![([-10.; 3], [-9.; 3]), ([9.; 3], [10.; 3])] }`.
An earlier reading in either zone overlaps. A reading in the gap does not.
Boxes must be finite and ordered. Beyond `Footprint::MAX_SPATIAL_BOXES`
(64), the nearest boxes merge into hulls until 64 remain, so a wide
pattern keeps its empty interior. An empty list covers no spatial readings.
When the item reads a partitioned index such as `spatial(floor; area)`,
set `scope: Some(floor)` with the floor mapped to a `u64`. Items on
different floors never order each other, even at the same coordinates.
`scope: None` overlaps every floor.
`Footprint::Keys(vec![key])` groups operations
using a shared discrete key. These are separate coordinate spaces.
Use `Footprint::All` when an operation can touch any earlier item.
For a nonlocal dependency, return
`extent.referencing([source.id()])` from the projection. A reference
names an earlier authored root, or an emitted row such as a named stud.
An emitted row schedules the reader on whichever earlier root in the
reader's own disclosure partition publishes it now. When the publisher
moves to another member, the edge moves with it, and it survives
adoption, merge and reopen. A row that is missing, foreign, unranked,
or published at or after the reader's rank resolves to no publisher.
The reader then waits behind every earlier root, any of which may
claim it. For example, a projection over an optional reference can
return `Footprint::Keys(vec![]).referencing(parent.map(|r| r.id()))`.

The closure receives the current field value. WORTH automatically takes
the union of old and new postings for an edit, including when a box
moves away from another item or shrinks. A reachable clean item can
delay a later dirty root without running its producer until it wakes.
A change to the projection field updates the index
even when no producer reads that field. Inverted bounds and nonfinite
coordinates refuse the edit before the checkpoint can retain them.

The checkpoint shares paged postings across forks. When changing the
projection field, WORTH rebuilds missing or
incompatible postings from the branch's committed rows on first use.
If the closure changes for the same field, call
`builder.bind_footprint(Feature::BOUNDS, 2, project)` and increment
the explicit version with each change (starting at `1`).

**Projecting a settled prerequisite.** When a local field cannot predict
overlap, compute an open, inline producer output on the same authored
root. For example, `ResolveOffset` can read a shared origin and a local
offset, then return the resolved coordinate as an `i64`.

```rust,ignore
#[derive(WorthProducer)]
#[worth(name = "schedule.occupy", subject = Booking, output = u64,
        uses(ResolveOffset), reads(Booking::AREA), rank = Booking::POSITION,
        owner = Booking::TRACK, footprint = ResolveOffset)]
pub struct Occupy;

let builder = builder
    .bind_footprint(Booking::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
    .bind_stage_footprint::<Occupy>(1, |x| {
        Footprint::Interval { low: x, high: x + 1 }.into()
    });
```

The version argument versions the projection. Register both producers as
usual. The callback receives the declared source's output type. The
source must be an open ranked output on this root, small enough to
materialize inline. The source edge participates in cycle detection
and longest-path inference.

For an independently authored child use `rank = Booking::POSITION`,
`owner = Task::BOOKING` and `reads(Task::BOOKING, Booking::START)`. A projection on
`Booking` covers the child. To refine it, add `footprint = ComputeBounds`
where `ComputeBounds` produces one value per ranked booking. Register
`bind_stage_footprint::<Charge>(1, project)` for the child producer `Charge`.
WORTH tracks the parent's output and reprojects when it changes. A
per-child output cannot supply a unique image for the whole root.

**Ordering a whole partition.** For a stage that must inspect every
rank, declare `footprint = global("must inspect whole partition")` in
its producer attribute. This serializes the stage across ranks. An
empty or whitespace-only reason fails compilation. A conditional
`Footprint::All` is useful for a particular item with global impact.
The source guard rejects an unconditional `Footprint::All`
projection unless the preceding line gives a reason in a
`// v2-guard: global-footprint <reason>` comment.

**Using an earlier rank's finished output.** An edit at stage zero
can need a span projected at stage one of an earlier revision. Give
the authored roots a footprint that predicts this dependency to avoid
a speculative read. For a shared base at rank zero, use

```rust,ignore
let builder = builder.bind_footprint(Revision::POSITION, 1, |rank| {
    if rank == 0 { Footprint::All } else { Footprint::Keys(vec![rank]) }
});
```

Use `referencing` to name individual prerequisites. A point read or
an earlier probe can consume their later-stage outputs and postings.
A reference orders the reader but does not filter an index probe by
publisher. The probe still covers the visible strict prefix of its
partition. Declare `reads(Edit::POSITION), reads_earlier(Span::START)` when an edit reads
a downstream writer's spans only at strictly earlier ranks. This keeps
the disclosure check and avoids a false same-item cycle. Use
`reads(Edit::POSITION, Span::START)` for same-item dependencies.

WORTH finishes every stage in the ready prefix of each partition before
advancing past a blocked rank. Within that prefix it settles lower stages
first, then projects each dependent stage from its tracked source. In the
example, the base finishes first. Independent edits can run together.
A global barrier on the first stage orders every chain in its partition.

A single-stage partition runs one dependency graph. Two independent
chains of 16 roots each take 16 waves, even if their ranks are grouped
by chain. In a multi-stage partition, an earlier blocked edit can
still change its downstream extent. Even a clean edit can wake when
the base publishes. WORTH therefore holds later ranks behind that edit
until its predecessor finishes. It reuses the authored graph as the
pending set shrinks and rebuilds reachability when new roots enter.
A chain of universal prerequisites can require one pass per rank and stage.

One projection per root table and stage covers the siblings and their
emissions at that level. The declared prerequisite creates a tracked
read. An upstream edit can therefore wake a consumer without editing
that consumer's own row. During an edit, the planner checks both the prior
and newly resolved extents of each dirty root. An earlier producer's old
index entries remain visible until it publishes. A later probe of a
vacated region must wait for that retraction, even when the dependency
runs through an initially clean intermediate root. This can serialize
newly disjoint roots for the edit that separates them. Only the new
extent persists for the next edit. The paged index stores each stage
separately and binds the projection to its source,
consumer and version.

Declared footprints are scheduling hints. A tracked read that discovers
an uncovered earlier writer in the same partition adds an edge for this
settlement. WORTH charges the work budget, waits for the writer and
reruns the reader. This includes a pending read caught by the callback
and a probe that first missed a newly published span. The final reads,
including empty probes, remain tracked after reopening the home.
A declaration grants no additional read authority. Reading another
root at the same or a later rank refuses publication.

`committed.derived()` reports `footprint_updates`, `dag_waves` and
`dag_nodes_executed`. These count root projections, ready frontiers and
root dispatches respectively. With stage projections each stage has its
own frontiers. Two disjoint consumers following one resolution wave
therefore report two waves in total. Stage batches count separately.

`settlement_waves` counts dispatched batches and
`max_in_flight` counts the largest batch of producer callbacks up to the worker limit. These counters
describe this execution only and do not enter the commit or its digest.

### Share a calculation across settled writers

A ranked writer can inspect its earlier claims while a group writer
sees the final membership. If both need the same calculation, give it
one nominal input and declare `shares(Closed)` on each writer.

```rust,ignore
#[derive(WorthBinaryValue, WorthShared)]
#[worth(name = "ledger.closed", output = Option<u64>, version = 1)]
pub struct Closed {
    basis: u64,
    entries: Vec<(u64, u64)>,
}

let builder = builder.bind_shared::<Closed>(|input, work| {
    let mut total = 0u64;
    for (_, amount) in &input.entries {
        work.charge(1, ChargedBytes::ZERO)?;
        let Some(sum) = total.checked_add(*amount) else { return Ok(None) };
        total = sum;
    }
    Ok(total.checked_mul(input.basis))
});

// Inside either writer, after gathering its own declared reads
entries.sort_unstable();
let answer = reads.shared(&Closed { basis, entries })?;
```

Each writer reads its own facts under its existing permissions. Include
every operand, including the root, participant identities and basis when
they affect the answer. Use a consistent order for sets. The installed
function receives only the decoded input and borrowed work. Keep it pure
and increment `VERSION` when its meaning changes.

Within one settlement and disclosure owner, identical encoded inputs for
the same calculation share one completed answer across waves. Each writer
retains just its current calls with its published graph entry, including
after reopening. Each caller pays the calculation's work and bytes unless
its own opening entry already holds that exact call. Reusing a peer's answer
preserves the parallel span and records the debit for rehearsal. The peak
demand for work and bytes must fit, even when a meter spent less than it
requested. A discarded attempt cannot pay for its retry. Dropping an entry drops its credit.

Return a domain refusal as data, such as `Ok(None)`. A budget or cancellation stop latches
through the caller and leaves no answer. `OpsHome::new(&home).diagnostics().shared_attempts::<Closed>()`
counts executions and stopped executions, excluding hits. See
[the ranked and grouped example](../crates/worth-query-open/tests/suite/shared_inputs.rs).

### Produce one result per occupied group

Suppose `PickLine` declares `disclosed_with = Order`. Use a named group
when each order needs a separate producer for every carrier and cutoff
with at least one line. Name the group as the producer's `subject`.

```rust,ignore
#[derive(WorthGroup)]
#[worth(name = "stock.pick_wave", groups(PickLine by (PickLine::CARRIER, PickLine::CUTOFF)))]
pub struct Wave;

#[derive(WorthProducer)]
#[worth(name = "stock.units", subject = Wave, reads(PickLine::UNITS), output = u64)]
pub struct Units;

let builder = builder.bind_producer::<Units>(|reads, wave| {
    let mut units = 0;
    for line in reads.members(&wave)? {
        units += reads.read_field(line, PickLine::UNITS)?;
    }
    Ok(units)
});

let units = pin.output::<Units>(&worth_query_host::GroupRef::<Wave>::new(order, (carrier, cutoff)))?;
```

Declare `Units` among the program's producers and register it with the
ordinary `bind_producer` or `bind_row_producer` on a home or part.
`GroupRef<Wave>` has an `owner()` and a typed tuple `key()`. A single
field uses a one-element tuple such as `(carrier,)`. The callback can
read the members of its own group in ascending entity ID order. The
subject grants that list. Declare each field it reads from a member.

Choose one to four open, ordered, required fields on the same child.
Authored and emitted children both qualify. An ordered bound link to an
emitted row can be a group field. Such a link remains ineligible for a
`WorthKey`. The disclosure owner partitions every group, so two orders
with the same carrier and cutoff have independent results.

An empty address returns `None` for a visible owner. Removing the final
member retires the group's outputs and name claims in that commit. Replacing
all members in one commit preserves the group. Filling a previously
committed empty address creates a fresh group. Use the producer's
`settlement_stats` delta to inspect `group_key_visits` separately from
callback executions. The [stockroom journey](../crates/worth-query-open/tests/suite/stockroom/waves.rs)
also shows how to group an emitted row by a bound link.

### Produce one result per connected component

Use `WorthComponents` when the members of a group are connected by a
changing set of links. Here each `Bin` is disclosed with a `Depot`.
The plain `TransferLane` relation declares `from = Bin, to = Bin,
same_partition`. Each lane connects its ends in both directions for this
partition, regardless of its authored direction.

```rust,ignore
#[derive(WorthComponents)]
#[worth(name = "stock.zone", of = Bin, joined_by(TransferLane))]
pub struct Zone;

#[derive(WorthProducer)]
#[worth(name = "stock.cover", subject = Zone, output = u64)]
pub struct ZoneCover;

let builder = builder.bind_producer::<ZoneCover>(|reads, zone| {
    Ok(reads.members(&zone)?.len() as u64)
});
if let Some(zone) = pin.component_of::<Zone>(bin)? {
    let cover = pin.output::<ZoneCover>(&zone)?;
}
```

A `ComponentRef<Zone>` carries the disclosure `owner()` and the least
mobile member as its `label()`. The callback gets members in ascending
entity ID order. An isolated mobile bin forms a singleton. A missing,
undisclosed or prescribed bin has no component. Use the ordinary
`bind_row_producer` registration to emit rows, and key a bin's persistent
name by that bin if it should survive a change of label.

For two-ended authored rows, list the row and its endpoint fields in
`joined_by`. A third field can control participation. The prescribed flag,
both endpoints and the participation flag must all be open. For example,

```rust,ignore
#[derive(WorthComponents)]
#[worth(name = "stock.island", of = Bin, prescribed = Bin::GROUNDED,
        joined_by(TransferLane, Mount(Mount::A, Mount::B, Mount::ACTIVE)))]
pub struct Island;
```

Both ends are `EntityRef<Bin>` or `Option<EntityRef<Bin>>`. An empty end
denotes world. The row and its live ends must share a disclosure owner.
Use open fields and required booleans for the flags. A suppressed link,
a world end or a grounded bin cannot bridge two mobile islands. Making a
grounded bin mobile reconsiders its unchanged links in that same commit.
The [stockroom zones](../crates/worth-query-open/tests/suite/stockroom/zones.rs)
exercise these declarations, branch merging and name handoff.

### Give produced rows stable keys

Declare a `WorthKey` and the exact owner field for each output. For an
ordinal private to a tile, a bucket lives with its disclosure owner.

```rust,ignore
#[derive(Clone, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "plan.bucket_number", version = 1, life = owner)]
pub struct BucketNumber(pub u64);

#[derive(WorthEntity)]
#[worth(name = "plan.bucket", disclosed_with = Track, via = track, local_key = BucketNumber)]
pub struct Bucket {
    pub track: EntityRef<Track>,
    pub time: i64,
    pub pieces: u64,
}
```

For a row whose life follows an authored occurrence, include a required
`EntityRef` to that occurrence, directly or inside a nested key. The
producer must declare the input. WORTH checks each origin for a live,
non-recyclable identity under the subject's owner and scope. Key parts
may also be fixed integers, booleans, fieldless binary enums, options
or fixed arrays and `BoundedVec<T, N>` of supported parts. For example,
derive `WorthKey` on `Hop(EntityRef<Generator>, u32)` and on
`Chain(Hop, BoundedVec<Hop, 2>)` for one to three authored hops.
The required first hop supplies life. Each present hop is checked,
including those inside options and bounded suffixes. Construction and
decoding enforce the bound. Text and emitted references cannot supply a key.

Choose `emitted_key = K` for an address shared by the subjects of one
disclosure owner. Declare `targets(Settlement)` on the producer that
writes an invoice entry. Its callback can set
`payment: rows.target::<Settlement>(Number(n))?.into()` before the
payment writer runs. The payment writer can declare `targets(Entry)`
and point back. A writer may also target its own emitted table directly.
Use `.into()` on a target, a returned slot, or a live reference to supply
a pending endpoint. `NewInstalment` omits the owner, derived fields and
standing fields.

A target needs one required fresh writer of a complete set. A ranked
writer may supply targets, but cannot request them. Keep value reads,
linked inputs and `uses(...)` dependencies out of a cycle of targets. Have a
separate producer inspect the bound rows, as in the cyclic rim example in
`crates/worth-query-open/tests/suite/keyed_outputs/cyclic_references.rs`.
An unavailable address yields `BrokenReference` with the requesting
subject and field. Two subjects claiming the same address yield
`ContestedKey`. Repair the inputs and retry the action. Neither refusal
advances the head.

On an authored row a bound field takes an ordinary reference. With
`#[worth(link = Destination)]` on `bin: Option<EntityRef<Bin>>`,
`draft.set(item, Movement::BIN, Some(bin))?` replaces the old edge and
both reverse entries. Clear it with `None`. The writer needs access
to both targets. Declare the field write and register the relation
with `max_out = 1`. Producer-written links require `on_delete = block`.
Keep bound relations out of `emits(...)`. Only unbound relations accept
`rows.link` or `draft.relate`.

To read the whole population, leave the consumer unranked. For example,
`Cut` turns each span into pieces. Declare `reads(Tile::TRACK, Piece::START)` on `Fill`
and register both callbacks normally. The index probe waits for every
piece and every withdrawal, including a change to an empty range.

```rust,ignore
builder
    .bind_row_producer::<Cut>(cut)
    .bind_row_producer::<Fill>(|reads, tile, rows| {
        let track = reads.read_field(tile, Tile::TRACK)?;
        let time = reads.read_field(tile, Tile::START)?;
        let pieces = reads.probe::<PieceWindows>(track, time)?;
        rows.put(BucketNumber(0), NewBucket { time, pieces: pieces.len() as u64 })?;
        Ok(1)
    })
```

A changed piece wakes only the tiles whose probes or row reads it touches.
Changing the declared dependencies changes the program binding checked at
reopen. Reordering the producer registrations preserves that binding.

An invariant with `scope = changed` inspects the affected subjects together,
including deletions and subjects reached through `follows(..)`. In the check
function, use `row.before()?` for the old region and check `row.exists()`
before reading the new one. For example, to reject
overlap with any other surviving entry in either region, use

```rust
for row in rows.iter() {
    let old = row.before()?.map(|r| r.get(Entry::AREA)).transpose()?;
    let new = row.exists().then(|| row.get(Entry::AREA)).transpose()?;
    for area in old.into_iter().chain(new) {
        if rows.probe::<ByArea>(area)?.iter().any(|(id, _)| *id != row.id()) {
            return Err(Violation::new("occupied region"));
        }
    }
}
```

Each lookup costs one work unit plus one per disclosed result.
`rows.lookup_work()?` reports the units spent in this decision.
`probe_owned` confines the search to one parent. Empty predicates also
fence publication. The invariant sees records under the attempt's opening
authority. Hidden rows are omitted. A whole record with withheld fields
cannot be decoded and refuses the check. Use `sources_before` and
`targets_before` for a changed row's original endpoints.

A trusted `#[worth_query_decl::gate(..., scope = changed)]` can enforce a rule on a
governed branch. Iterate `rows.iter()` and use `row.before()?` even when
`row.exists()` is false. Call `rows.sources_before::<Link>(row.id())?`
or `targets_before` to recover prior endpoints. A metered
`rows.probe::<ByArea>(query)?` or `rows.probe_owned::<ByArea>(book, query)?`
returns pairs of typed IDs and surviving candidate records. A deleted
record never counts as its own replacement. Other scopes refuse these
lookups. Gate rows are trusted inputs. Keep reasons safe for every reader.

**Ordered computation.** For a private candidate that you can clone in
isolation, `Work::speculate_ordered_waves` evaluates proposals on a shared
base. Return `Ok((proposal, reads))` and include empty probes in `reads`.
Compare them with the writes accepted so far in the wave. Request a retry
whenever reuse is uncertain. Serial `apply(candidate, proposal, reads)`
returns `Ok(actual_writes)`, including an empty footprint for a no-op.
An error discards the candidate. If you need the reads behind a caught
refusal, carry that outcome in the proposal and retain the validated reads
before returning the error from `apply`. Keep publication in the action.

**Inspect, then publish.** Use `with` to settle an edit once. Historical
commits, named branches and proposed edits share the same `World` read and
diff operations. The receiver of `diff` is the newer state.

```rust
let plan = session.plan(EditPart { part, depth })?.keyed(key);
let prepared = session.with((&plan, None))?.inspect(
    |_, head| head.output::<Mesh>(part),
)?;
let acted = match prepared {
    Proposal::Settled(mesh, staged) => {
        check(mesh)?;                       // refusing here writes nothing
        staged.publish()?
    }
    Proposal::Answered(acted) => acted, // the key had its answer
};
```

`plan` is the plan you would pass to `execute`, and a key committed through
either answers a retry at both. The key is decided before the draft runs, so
a retry replays its receipt even when the head has moved or the draft would
now be refused. `publish` never rebases: if the head, authority or
policy moved it refuses, usually with `REL_HEAD_MOVED` (`err.head_moved_branch()`), and the key stays
unused, so prepare again under the same key. While a keyed preview is staged,
other runs of its key in the home answer `InFlight`. Dropping it frees the
key. Without a request key, `prepared.settled()?` gives the pair directly.
`session.with(input)?` uses the same `Proposal` result with a unit inspection.
Match `Proposal::Settled((), world)` for a new settlement and
`Proposal::Answered(made)` for a replay.

**Outcomes.** `act`, `act_keyed` and `execute` return `Result<A::Made, A::Refusal>`.
The handler chooses the refusal type. For a handler returning `Done` the
success value is `()` and the refusal is `Error`. Use `.map_err(Refused::from)`
on host errors when matching retry outcomes or `UnbornQuestionSubject`.
If `error.is_indeterminate()` is true, reopen and reconcile with the
original key. HTTP reports `503 INDETERMINATE` with `retryable: false`.
The WAL may already contain the write.
`Refused::InFlight` means a competing attempt still holds the key. Domain
checks in `execute_checked` can refuse the write before publication.

**Refusals.** `Error` is an opaque 8-byte refusal type shared by
`worth-query-host`, `worth-query-open`, and `worth-query-ops`.
`Error::kind()` returns a `RefusalKind`: `Authz`, `Protection`,
`Approval`, `Gate`, `Conflict`, `Stale`, `StalePlan`, `GraphLaw`, `NotFound`, `Validation`,
`Unavailable` or `Internal`. It is the `kind` of the refusal's `Error::spec()`
row, beside its code and HTTP status, set where the refusal is owned. Branch on
`Error::kind()`, `Error::category()`, `Error::code()`, and the typed accessors
(`invariant()`, `formula()`, `gate()`, `not_found()`, `step_up_subject()`,
`cursor_refusal()`, `withheld_field()`, `producer_refusal::<W>()`,
`answer_refusal::<A>()`, `producer_defect()`, `producer_order()`,
`reach_incomplete()`, `derived_field()`, `missing_ranked_footprint()`,
`snapshot_stale_commit()`, `head_moved_branch()`, `interruption()`) instead of
matching the error's text. For opening and recovery refusals (`speculative_cut()`,
`revoked_later()`, `foreign_home()`), import `worth_query_open::OpenErrorExt` (also
re-exported from `worth_query_ops::OpenErrorExt`); for operator-only refusals
(`backup_indeterminate()`, `schedule_failures()`, `closed_effect()`,
`is_outside_coverage()`), import `worth_query_ops::OpsErrorExt`. For a `Gate`
refusal, check `error.spec().gate_reason` for a declared public rule tag and
`error.gate()` for its `GateId`. A
row withheld from the reader and a row that never existed are both `NotFound`.

### Declare an exclusive deadline

Declare one `#[worth(valid_until)]` field on a branch entity. Its type is
`Timestamp` or `Option<Timestamp>`. An absent optional value has no deadline.

```rust
#[derive(WorthEntity)]
#[worth(name = "orders.quote")]
pub struct Quote {
    pub price: u64,
    #[worth(valid_until)]
    pub expires: Timestamp,
}
```

The quote is valid while `now < expires`. You can still inspect and renew it
after expiry. Keyed record expiry (`RecordExpiry`) is a separate deletion
policy and cannot be combined with this declaration.

- A display keeps two bounds. The earliest disclosed deadline determines
  `shown.is_current()?`, including a deadline already passed. The earliest
  future deadline wakes the display. Reading an answer's standing arms
  the wake from the question's recorded inputs, including nested recipes.
- Reading the marked field or the whole row in an action binds its deadline automatically.
  The draft checks disclosure and time. Publication checks the earliest
  relied deadline again, including after a prepared preview. Expiry
  returns `REL_LEASE_CHANGED` (`err.code() == "REL_LEASE_CHANGED"`). A clock below the durable floor withholds
  timed publication until the wall clock catches up.
- For an unconditional prerequisite, declare a `#[worth_query_decl::gate]`
  with `scope = table` checking `Term`'s deadline against `landing.now` and
  include it in the branch policy's `gates(..)` so every movement checks all
  standing deadlines (including untouched expired rows, which the default
  `scope = changed` would skip). Renewing or removing the expired row can
  make the candidate eligible again.
- When any one alternative suffices, select one row and rely on that row
  alone. A blanket current gate would require every alternative to stand.

### Following emitted rows

Declare an emitted table with its typed key. A field that follows it stores a
selection across regenerations. WORTH maintains the standing, the reverse
index and the observations that invalidate the resolution.

```rust
#[derive(WorthEntity)]
#[worth(name = "drawing.face", disclosed_with = Part, via = part, emitted, key(FaceKey))]
pub struct Face {
    pub part: EntityRef<Part>,
    pub bounds: SpatialBox<3>,
}

#[derive(WorthEntity)]
#[worth(name = "drawing.dimension", disclosed_with = Part)]
pub struct Dimension {
    pub part: EntityRef<Part>,
    #[worth(follows)]
    pub face: FollowRef<Face>,
}
```

When a field follows the emitted table, `rows.put(key, row)?` retains the
surviving slot's name and its lineage. A new slot gets a birth, including
inside a ranked producer. Supply donors only for a topology change. Each
split side uses its emitted key as its discriminator. Merges accept iterators
and borrowed slices of distinct keys. Repeating an explicit claim must
identify exactly the same donors. An invalid donor declaration aborts the
batch, including on tables with no automatic naming.

```rust
rows.put(FaceKey(1), left)?.split_from(FaceKey(0))?;
rows.put(FaceKey(2), right)?.split_from(FaceKey(0))?;

// A later regeneration joins the two sides.
rows.put(FaceKey(3), joined)?.merged_from([FaceKey(1), FaceKey(2)])?;
```

Select a disclosed face with `pin.follow(face_id)?`. Read the selection with
`pin.followed(dimension_id, Dimension::FACE)?`. A split returns
`Followed::Broken { candidates }`. Let the caller explicitly select a
replacement. A unique live successor returns `Followed::Live(id)`. Handle
`Retired` and `Withheld` separately. To require unbroken dimensions at
publication, call `draft.unbroken(Dimension::FACE, part)?` in the action.
Use `pin.broken(Dimension::FACE, part)?` to list disclosed failures.
`pin.lineage(selection)?` returns one hop of visible parents and successors.
Apply a choice with `draft.repair(dimension_id, Dimension::FACE, candidate)?`.
The action must declare that field writable. WORTH checks the choice against
the broken selection in the draft.

A settled producer declaring `reads(Hole::ANCHOR, Face::DEPTH)` can follow a
stored anchor and read its geometry. The resolution tracks both the field
and its standing, including changes to successor names.

```rust
let Followed::Live(face) = r.followed(hole, Hole::ANCHOR)? else {
    return Ok(0);
};
let depth = r.read_field(face, Face::DEPTH)?;
```

Native `#[read]` cursors expose `r.at(hole).anchor_followed()?` beside the
stored selection. For a mate disclosed with the assembly, use
`#[worth(follows, within = part)]` with a required part link and a released
projection of the target.

Use a unit struct with `#[worth_query_host::settle(name = "bore.mass",
totals(Cut::REMOVED by owner), summary = ExactSum<i64>)]` for an incremental
owner total. Replace `owner` with a required reference field to group by
that field. A reader gets `Whole::Undisclosed` when contributors are hidden.

A spatial index on `bounds` can drive a `WorthPairProducer`. Declare restricted
detail inputs with `sensitive_detail(PartnerPart::UNIT_COST)` and place the
result in a sensitive `Detailed` field. The open evaluator reads only its
declared open inputs.

### Persistent entity names and typed splits

Import the manual scheme derives from `worth_query_decl::advanced_naming`
and `NamePlan` from `worth_query_open::advanced_naming`. A manual
`rows.name` plan and automatic followed slots are mutually exclusive.

A branch entity can have a persistent name. List its scheme in the program's
`declare: [..]` list. Each split role declares one discriminator type and accepts
many values of that type. For example, a program with a `Parcel` entity can
declare a numbered side.

```rust
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "lot.roles")]
#[repr(u16)]
pub enum Role { Side = 7 }

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(name = "lot.ordinal", role = Role)]
pub struct Ordinal { pub index: u128 }

#[derive(WorthNamingScheme)]
#[worth(name = "lot.names", entity = Parcel, role = Role, split(Side = Ordinal))]
pub struct Names;
```

In an action declaring `writes(Parcel)`, give the original row a stable
occurrence key. Split it now or in a later action using its `EntityName`.

```rust
use worth_query_ops::OpsDraftAdvancedExt;

let (parent, _) = draft.name_entity(original, "lot.names", b"plan-42")?;
let parts = [(Ordinal { index: 1 }, west), (Ordinal { index: 2 }, east)];
let children = draft.split_entity::<Names, _>(parent, Role::Side, &parts)?;
```

The default `mint_new` posture retires the parent name and leaves its row
in place. Supply at least two distinct labels and distinct live, unnamed
holders other than the original. Each committed holder, including the
parent, must be visible and writable. Rows created by the action can also
hold names. A refusal leaves the split unapplied. Each discriminator's
complete `encode_column` result, including its wire tag, must fit in 4096
bytes. The returned names follow the input order. Reordering the pairs
preserves the identity of each side.

**Storing a pick.** List the scheme in `declare: [..]`. A branch entity in a
disclosure class can store a pick on another member of its class. Give
each field its own standing and a policy for loss of the exact holder.

```rust
#[derive(WorthEntity)]
#[worth(name = "lot.datum", disclosed_with = Plan)]
pub struct Datum {
    pub plan: EntityRef<Plan>,
    #[worth(on_broken = ask, standing = state)]
    pub target: NamedRef<Names>,
    pub state: NameStanding,
}

#[derive(WorthReferenceGate)]
#[worth(name = "release.references")]
pub struct ReleaseReferences;

use worth_query_ops::OpsDraftAdvancedExt;

let target = draft.named::<Names>(parcel)?;
let datum = draft.insert(NewDatum { plan, target })?;
```

List `ReleaseReferences` in the release policy's `#[worth(gates(ReleaseReferences))]`.
Assembly requires at least one reference gate for `ask`. All registered entities
contribute, including entities imported from other crates. Every reference gate
checks `ask`. A field declared with `on_broken = block(StudyReferences)` blocks
only that declared gate.

With `worth_query_ops::{OpsDraftAdvancedExt, OpsReadExt, ReadHeadOpsExt}`
in scope, use `pin.picked(datum, Datum::TARGET)?` to distinguish `Holder`, `Choose`,
`Gone` and `Withheld`. To repair a split, mint the selected descendant
with `draft.named::<Names>(chosen)?` and set `Datum::TARGET` to the result.
A pin can also mint a pick with `pin.named::<Names>(chosen)?`. Assignment
checks the live holder, scheme and disclosure owner again. A raw name id,
a weak reference, an aggregate and a blob cannot store a pick.

Pair `Option<NamedRef<Names>>` with `Option<NameStanding>`. On an optional
authored field, `on_broken = clear` presents confirmed loss or ambiguity
as `Picked::Cleared`. The saved pick survives, so undo can restore the
holder. Missing or withheld evidence gives `Unresolved`, presents as
`Withheld`, and still blocks release.

For an assembly using a library part, declare a mandatory
`#[worth(link = Uses)] part: EntityRef<Part>` on the same row and use
`#[worth(within = part, on_broken = ask, standing = state)]` on the pick.
Bind a directed `max_out = 1` relation with `on_delete = block` and
`target_ability = Read` for a read-only library. The named child must
declare a required open `public_projection`. The assembly owns repairs.
List its visible failures with
`pin.broken_references::<ReleaseReferences, _>(assembly)?` (via `worth_query_ops::OpsReadExt`). Call
`draft.require(Precondition::unbroken::<ReleaseReferences, _>(assembly))?` for every
owner included in a scoped release action. A protected branch checks
its whole destination, even after an unrelated edit or a restart.

On a pinned snapshot,
`pin.resolve_side::<Names, _>(parent, Role::Side, &Ordinal { index: 2 })?`
selects a direct child of `parent`, then follows only that child's lineage.
Suppose P splits into A (17) and B (91), and B splits into C (17) and D (42).
Side 17 of P selects A. Side 17 of B selects C. Deleting A leaves side 17
of P retired, even while C is live. Finite `KeepSide` still searches live
descendants by their finite discriminator.

`NameSelection::AllDescendants` follows nested splits. An exact lookup
reports `Ambiguous` when multiple live descendants remain, even if only
one is visible. A missing or withheld side cannot select a sibling. Only
disclosed candidates appear in the answer. A duplicate occurrence reports
`DuplicateBirth`. When the existing holder is withheld, the refusal does not
name it, and over HTTP every `DuplicateBirth` is withheld. An operation on a
withheld name returns `UnknownName`. Moving between disclosure scopes does not change
the identity minted from a scheme and occurrence.

**Dense-ordinal job boundary.** Persistent `NamedRef<S>` values and
`EntityId` handles never leave the home as strings or raw byte arrays
when dispatching work to an external physics engine or compute job.
Instead, build a deterministic dense-ordinal table (`0..n` `u32` indices)
inside the recipe or dispatch transaction that maps each `NamedRef<S>` or
`EntityRef<E>` in canonical order to a `u32` ordinal, send only the dense
ordinals and typed payload values to the external job, and map result
ordinals back through that table when admitting the job's answer inside
the home.

Undo, redo, merge and replay check the affected holders even when only
names changed. A merge preview identifies a disputed split by its parent's
holder and shows it only to readers of both competing lineages. Choosing
`Side::Source` or `Side::Target` selects that lineage as a unit. The losing
names leave the holder index, while the entities follow their own merge
rules. A conflict that remains unresolved prevents publication.

Deleting a holder retires its name. `Retired { at_commit }` reports the
branch clock of the retirement. If an intervening commit moves that clock,
the host retries the action. A cherry-pick, revert or gesture adoption
that newly retires a name uses the receiving commit's clock. This applies
to explicit retirement, holder deletion and names consumed by a split
or merge. For a declared entity scheme, an absorbed name stays consumed
even if the scheme has no split roles. Neither an authored birth nor a
producer birth can reclaim that occurrence. Raw naming batches cannot
change names under a typed split scheme.

When both branches retire the same name identically, even independently,
merging them keeps the target's retirement clock. Replaying the same
retirement also keeps that clock. A later pick can therefore recognize
the landed retirement as its base and undo it. Only the clock of a
currently retired name may differ. The operation, last holder, disclosure
scopes, parents, successors and every other field must agree.

A live name retains its retirement history for comparison. A branch
merge also compares each side with its common ancestor using the recorded
history. If only the source restored a retired name and retired it again,
the merge carries that later retirement.

A `bind_row_producer` producer names its rows with a `NamePlan`. Its split and
merge inputs are keys of rows that leave the producer's output in the same
commit. `NamePlan::merge` gives the joined row a new name, and
`NamePlan::merge_keeping` keeps the name of one input.

```rust,ignore
// `west` stays in its slot and takes in `east`.
let slot = rows.put(ParcelKey(0), west)?;
rows.name(slot, NamePlan::merge_keeping(ParcelKey(0), &[ParcelKey(1)]))?;
```

`west` keeps its exact `EntityName`, and the name of `east` retires into
it. Naming another slot moves the kept name there, and `west` must then
leave too. That slot must not hold another name. Every input must share
one naming scheme, disclosure owner and producer, and one commit uses each
input once.

Declare `departing(Parcel::AREA)` on the writer. Inside `bind_row_producer`, call `reads.departing::<Parcel>()?` to
read the slots this writer owned for this subject on the opening head.
A revert or cherry-pick reads the target head. Each `Departing<Parcel>`
returns `&ParcelKey` from `key()` and has a typed `entity`, writer fields such as
`field(Parcel::AREA)?` and optional `lineage` with disclosed adjacent
names. Results follow key order and exclude other subjects, even under
the same owner. Current-stage reads and reads of derived fields through
a departing slot are refused.

To keep a row and its name, put it under the same key without a new
name plan. To split it, pass that key to each `NamePlan::split`. To
reunite several parts, pass their keys to `NamePlan::merge` and put
the result under a distinct key. Subsequent edits can keep that joined
key or split it again.

A merge or an adopted gesture also shows the slots only its source
holds, so a parcel the source split and reunited over several commits
arrives as the reunited row, with its history and links. A slot the
source consumed is left out. If both branches moved the same name, the
writer reads the target head instead. When the merged inputs ask the
producer to consume, or leave out, a reunited row that only the source
held, the producer runs once more on the target head alone.

A link someone authored on the target follows its row into the one row
the source reunited it into. If the row now stands as several parts, or
as none, the relation's `on_delete` rule applies: the link detaches or
the merge refuses.

For a root that can return after all its parts have gone, use
`NamePlan::renewable_birth::<Names>(&occurrence)` from the first birth.
Give each root a stable nonempty occurrence unique within its scheme
and disclosure scope. This terminal plan uses a separate namespace from
`NamePlan::birth`. Ordinary retirement restores the same holder. A
split or absorbing merge consumes the name permanently, so the next
birth starts a fresh lineage. Settlement includes consumed names brought
in by a merge. The writer needs no history counter.

A nonrecursive ranked writer can renew a root because its disclosure
pool closes after all ranks finish. For example, rank 0 can move a
renewable birth to a new key while rank 1 fills the old key with an
unnamed row. The name follows the birth. Recursive ranked groups can
read names between ranks, so they cannot use renewable births.

A slot settles its kept merge once. Later commits may state the same keeper
and absorbed keys, and nothing more is absorbed, even when another subject's
row leaves under one of those keys. Any other plan is a new merge of rows
that leave in its own commit. So is the same plan once the slot has gone
without it.

A draft may take several commits to reach such a merge, and may drop the
plan or the kept row afterwards. Its names land the same from an adopted
gesture and a merged branch. A landing is refused with `divergent emitted
lineage` when the target moved, split or merged one of those names itself.

### Attach a blob

For a row with an optional `drawing: Option<BlobField<Drawing>>`, insert
it with `drawing: None` and attach in the same action, or attach to an
existing row. Give the action write access to that field.

```rust
let mut upload = session.upload_blob()?;
upload.push(bytes)?;
upload.flush()?;
let durable = upload.durable_len();
let staged = upload.commit()?;
let outcome = session.act_keyed(key, AttachDrawing { vault, staged })?;
```

For a resumable transfer, save `upload.lease()` with `encode_column`
before dropping the writer. Acknowledge only `durable_len()` after a
successful flush. Resume a parked upload with
`BlobUpload::resume(&session, id)?` and inspect `upload.durable_len()`, sending
from that durable offset including any short tail. The offset may have advanced
since the last inspection.
Completion leaves the ticket available to its principal until attachment,
`upload.abort()?` or expiry. Retry a keyed action with
the same key and request digest.

A named branch or preview can stage and attach its principal's uploads.
Attachment spends the ticket once, even if the branch is discarded or
the edit is undone. The branch still cannot dispatch external effects.

If you selected the row with `pin.view(vault)?`, use
`pin.open_blob(vault, Vault::DRAWING)?` to read that revision even after
another edit. For the current head, use `session.open_blob(vault, Vault::DRAWING)?`.
Both check disclosure at open time. An empty slot returns `None`. A reader
keeps its bytes available after the pin drops, so drop it when done.
For maintenance, pass only the deletion limits to
`OpsHome::new(&home).reclaim_within_budget(limits)?`. Durable memo entries have
[their own retirement](memoization.md#retiring-durable-entries), which
releases the blobs of their outputs. A running worker does both.

### Expose a program over HTTP

Add an `expose` block after the program's authorization. Only the named
operations become routes. The application needs `worth-http` with the
`http` feature. A program without an exposure has no HTTP dependency.

```rust
worth_program! {
    pub struct Shop;
    name: "shop",
    declare: [Order, OrderPage, DraftOrder, AcceptPrice],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    expose Desk at "/v1" {
        read OrderPage => "orders/{order}",
        act DraftOrder => "orders",
        act AcceptPrice => "orders/{order}/accept-price",
    }
}
```

A `read` route accepts a listing or an installed `#[read]` with a row
output. A function read returns a single disclosed row on GET. SSE and
WebSocket clients follow the same demand through a recorded watch.
Generated `edits` actions mount with `act`.

Use `Desk::router()?` with `WorthHttpServer::new`. Each whole path
placeholder supplies one declared query parameter or action input.
Supply the remaining query parameters as unpadded base64url JSON in
`?params=` and the remaining action fields as a JSON object in POST.
An entity ID is the unpadded base64url encoding of its 16 little-endian
bytes. Duplicate path and body values are rejected.

An `ActionAdapter` receives method, path, JSON body text and headers. Add
authentication and forward the supplied headers unchanged. Call
`await post_flags(send, {enabled: true}, {idempotencyKey: 'edit-1'})` in
TypeScript or `post_flags(send, post_flags_input(True), idempotency_key="edit-1")`
in Python. For `conditional_action`, pass the quoted ETag as `ifMatch` or
`if_match`. Unconditional actions reject that header. Both the first success and an identical keyed retry return the same HTTP 200 body with the typed `Executed` result. Handle `problem` (including a 409 key conflict or 412 stale
ETag) separately from `decode` (invalid input or malformed response).

For `fresh_auth`, configure the router's `step_up` callback with the
trusted issuer bound when opening the home. A 401 response carries a
`WWW-Authenticate: WorthStepUp` challenge. Sign its intent and coverage,
then retry the same request with the credential in `Worth-Proof`.
The workshop buyer server decodes a base64url WebAuthn assertion.
Changing the amount changes the challenge.

A quorum action exposes three POST paths. Send the action input to
`/plan` for `{digest, review}`. The `review` fields come from the read
named by `reviewing`. A reviewer sends `{payload, digest}`
to `/approve`. Send the same envelope to `/execute` to commit. Here
`payload` is the original request body. The server reconstructs the
proposal and refuses a changed digest. An exact retry of a committed keyed
execution replays its receipt even when the write changed the review. The home
records votes. Any worker serving that home can complete the operation.

### Pin the wire contract and generate clients

`Desk::wire_contract()?` returns deterministic JSON. Save it relative to
the package manifest, then opt in by writing
`expose Desk at "/v1", contract = "contracts/desk-v1.json" { ... }`.
Building the router or generating a client checks the embedded file.
Call `Desk::wire_contract()?` in a test to gate changes in CI. A removed
or renamed field identifies its old path in the error. Use
`#[worth(wire = "old")]` on the renamed field to keep its external name.
A changed wire type requires restoring the type or versioning the route.
Unpinned programs can rename fields freely.

```rust
std::fs::write("openapi.json", Desk::openapi()?)?;
let bundle = Desk::typescript()?;
bundle.sync_dir("generated")?;
bundle.verify_dir("generated")?;
```

Mount additional media or group routes before generating with
`routes.client_contract()?.plan(ClientTarget::TypeScript)?`.
`ClientTarget::OpenApi` produces OpenAPI 3.1. Generated TypeScript uses
extensionless imports for CommonJS or bundlers. The request adapter
supplies authentication and returns the status, raw response body and
ETag. The action adapter also forwards request headers and can return
the challenge header. Handle `problem` separately from a local `decode`
failure. Wide integer fields use `bigint`. Use a runtime with JSON
source access and `JSON.rawJSON`, such as Node 24.

### Subscribe to pages and grouped totals

GET with `Accept: text/event-stream` streams the same read. Use the
generated live route's `ssePath` and pass each event's `data` to `decode`.
For a live group, choose the key and the amount field before generating clients.

```rust
routes.grouped::<Board, _>("/by-owner", Pace::immediate(), |live| {
    live.grouped(Account::OWNER, Account::BALANCE)
})?;
```

A group exposes only its key and aggregate. OpenAPI lists WebSocket
commands and replies under `x-worth-live.subscriptions`.

Use an authenticated WebSocket to `/ws` with one subscription per socket.
Your adapter owns the connection. Send the generated command as text and
pass each raw message to the decoder, including its outer frame tag.

```ts
import {live_by_owner} from './generated';

socket.send(live_by_owner.subscribe());
socket.onmessage = ({data}) => {
  const result = live_by_owner.decode(data);
  if (!result.ok) return handleFailure(result);
  const frame = result.value;
  if (frame === 'Revoked') return clearBeforeNotify();
  if (typeof frame === 'string') return; // KeepAlive
  if ('Reset' in frame) replaceAll(frame.Reset.page, frame.Reset.cursor);
  if ('Delta' in frame) applyInOrder(frame.Delta.changes, frame.Delta.cursor);
};
socket.onclose = clearBeforeNotify;
```

Apply row `Enter` at its index, `Leave` by ID and `Update` only to fields in
the patch. An omitted key leaves the previous
value intact. An explicit null clears it. Groups replace a bucket on
`Upsert` and discard the key on `Remove`. Aggregate count, sum and non-null
bounds decode to TypeScript `bigint`. This requires
a JSON.parse reviver with source access, such as Node 24. Decoding fails
on engines that cannot recover the original integer token.

A quiet or pending poll sends nothing. To resume a retained page, pass its
cursor to `subscribe(cursor)`. A matching cursor yields `UpToDate`.
A `Reset` always replaces the complete page, including after lag. A slow
connection may close with 1013. Clear held data and cursors before
notifying observers on revocation or loss of the authenticated connection.
Send the route's `unsubscribe` string to stop. A problem in `Answer` yields
`problem` and a malformed message yields `decode`. Never apply a partial
delta after a decode failure. Subscribe afresh for a reset.

### Serve a development contract feed

Only in a trusted development server, after mounting the application, call
`routes.mount_dev_client_feed(ClientTarget::TypeScript)?;`. Repeat for other
targets as needed. The first successful plan freezes the application routes;
rebuild the router to publish changes. The feed uses normal authentication,
reads only the planned bundle in memory and is absent by default (404).

For a mounted target (`typescript` or `openapi`), use:

- `GET /_devtools/client-contract/<target>/manifest` for JSON with a hex
  `contract_digest` and a `files` map from relative path to hex SHA-256 of
  the exact UTF-8 bytes. Unlike the local sync manifest, these file hashes
  are plain SHA-256 so a downloader can use `hashlib.sha256` directly.
- `GET /_devtools/client-contract/<target>/file?path=routes%2Fpost_flags.ts`
  for one listed file. Unknown targets and files are refused.

Compare each digest with local bytes, fetch only missing or changed files,
and verify each download before replacement. Keep a separate list of paths
owned by the downloader. Prune only retired entries from that list, never
unlisted siblings, then publish the new list last. If a rebuild changes a
file during transfer, restart from the manifest.

### Serve files and protected fields over HTTP

In the HTTP service, mount a declared action and its writable field.
Resolve the target from the route's optional base64url JSON `params`.
For a fixed vault, the mounts can look like this.

```rust
routes.blob::<Edit, _, _, _>(
    "/drawing", worth_http::BlobTarget::Fixed(MAIN, vault), Vault::DRAWING, upload_key,
)?;
routes.secret::<Edit, _, _, _>(
    "/pin", move |_| Ok(vault), Vault::PIN, (keys, kms),
    move |who, intent, target, credential| {
        issuer.issue(credential, who, intent, [target]).ok()
    },
)?;
```

For generated clients mount the fixed blob before planning and keep
secret routes on a separate router. `BlobTarget::Fixed` accepts null
parameters. Use `BlobTarget::Custom(Box::new(resolve))` for an application
resolver on a server-only router; it reads the request's parameters with
`QueryParams::decode` into its own type.

The generated `media_drawing` takes a `MediaAdapter` that adds credentials,
forwards method, path, optional raw body and headers, and returns status,
raw response bytes and headers. TypeScript uses a `Uint8Array` and
case-insensitive `headers.get(name)`. Preserve Content-Length,
Content-Type, ETag, Accept-Ranges, Content-Range and upload headers.

```ts
const saved = await media_drawing.upload(send, bytes);
if (!saved.ok) return handleFailure(saved);
const read = await media_drawing.download(send, {range: 'bytes=0-99'});
if (read.ok && read.value.status === 206) display(read.value.bytes, read.value.etag);
```

`upload` creates a ticket and finishes it with the supplied bytes. For
resumable transfers use `create`, `append`, `inspect` and `finish` separately.
Keep the returned token private. Offsets are decimal strings in TypeScript.
Download options are `ifMatch`, `ifNoneMatch`,
`ifRange` and `range`. Check the returned status before consuming bytes. A 304
or 416 carries no file data. A normalized refusal such as 404 or 412
returns `problem`. Malformed metadata or a malformed body returns `decode`.

Keep the service's 32-byte upload signing key secret and stable across
restarts. Send the same application credentials on every request. Field
routes reject `Idempotency-Key` and WebSocket upgrades.

| Request to the blob route | Result |
|---|---|
| POST `multipart/form-data` with one part named `drawing` | 204 after attachment. A filename is optional and ignored. |
| POST an empty body with `Upload-Operation: create` | 201 with `Upload-Token` and `Upload-Offset`. |
| GET with `Upload-Token` | 204 with the durable `Upload-Offset`. |
| POST raw bytes with `Upload-Operation: append`, `Upload-Token` and `Upload-Offset` | 204 with the flushed offset. A stale offset returns 409. |
| POST the remaining bytes with the same headers and operation `finish` | 204 after committing the tail and attaching the file. |
| GET without an upload token | 200, or 206 for a single byte range. A matching `If-None-Match` returns 304. Unsupported or unsatisfiable ranges return 416. |

Use whole 64 KiB chunks for intermediate appends. After interruption,
query the offset and resend from that byte. If the previous writer is
still attached, the server returns a retryable 503 with code
`STORE_LEASE_BUSY`. Keep the token and query again after the previous
connection closes or times out. Only `finish` retains a short tail.
The upload cap covers the complete multipart body or the cumulative
resumable file. `max_body_bytes` bounds JSON and secret requests.

If a finish acknowledgement is lost, offset queries and repeated finishes
return a retryable 503 with code `REL_UPLOAD_FINISHED` to the owner until
the ticket expires. This means the bytes were committed. Attachment may
still be pending. Check the destination field before retrying. The ticket
cannot attach the same upload twice. Foreign and expired tickets return
404.

Configure a trusted `FreshAuthIssuer` with a single-use challenge policy.
The issuer must verify the credential for the principal, intent and target
and recognize repeat presentations of one event by its original nonce
and time. POST to the secret route with a fixed content length and
`Secret-Operation` set to `seal`, `rotate` or `reveal`. Seal takes the
declared plaintext's `encode_column` bytes. Rotate takes an empty body
and uses the provider's active version. Both return 204. Reveal takes
the fresh credential and returns a private, non-cacheable canonical
column. Decode it with `decode_admitted` and wipe the client buffers
after use. Ordinary queries expose no plaintext.

A reveal without a credential, or with one the issuer refuses, returns
401 with `WWW-Authenticate: WorthStepUp intent="<hex>", coverage="<hex>"`.
So does a stale or spent proof, or a row the caller may not reveal. The
values are the `IntentDigest` and the canonical coverage
(`StepUpChallenge::canonical_coverage`) the next credential must
authenticate. An empty reveal body asks for this challenge without
presenting anything.

A 503 with code `INDETERMINATE` means recovery must resolve the outcome
of an attachment, seal or rotation. Check the resulting field after
recovery before deciding whether to repeat the action.

### Sign users in with passkeys, OpenID Connect and step-up

`worth-sso` serves an identity home over the same router. Open it and
mount its routes:

```rust
let sso = WorthSso::open(&identity, &kms, SsoConfig::new("https://app.example.com")?.login_ui("/login"))?;
sso.mount(&mut router)?;
let admits = sso.authenticator(); // the HttpAuthenticator for application routes
```

For a trusted CLI running alongside the identity writer, open a fresh
snapshot for each command. Pass the stored refresh secret and the expected
audience from application configuration.

```rust
let snapshot = HomeBuilder::<Identity>::directory(identity_path, DirectoryMode::ExistingOnly, config).open_read_only()?;
let reader = IsolatedIdentityHome::new(snapshot);
let secret = RefreshTokenSecret::from_wire(&stored_refresh)?;
let claims = reader.authenticate_refresh(&secret, audience)?;
let principal = &claims.principal_key;
```

The principal key identifies a local or federated account. The refresh
claims expire at the family deadline. Inspection leaves the credential
usable and issues no tokens. For a raw hybrid access token, use
`reader.verify_bearer(token, audience, &custody)?`. The identity home's
key custody opens the sealed keys for verification. Both methods use the
home clock and return `Error::CredentialRefused` on authentication failure.

A snapshot retains the authority selected at open. Reopen to observe a
writer's later rotations, sign-outs, deactivations or key retirements.
Keep this reader in trusted host code and use the live authenticator for
ongoing HTTP requests and streams.

`SsoConfig::client` registers an OpenID Connect client
(`OidcClient::new(id, redirect_uri)`, public and using PKCE). Its `scope`
can name the purpose that the access token acts for; naming a scope again,
`openid` included, replaces its purpose. A request whose scopes name two
purposes is refused. `/oauth/authorize` takes a GET query or a form POST. Discovery is at
`/.well-known/openid-configuration`. An authorization request without a
browser sign-in redirects to the login page with `?tx=<id>`.

The login page uses the TypeScript that `WorthSso::typescript_client()`
returns. It has no dependencies and speaks the binary `/auth` routes:

```ts
const auth = createWorthAuth("/auth");
const user = await auth.signInWithPasskey();          // or signInWithTotp, redeemRecoveryCode
const tx = await auth.authTx(new URLSearchParams(location.search).get("tx")!);
location.assign(await tx.complete());                 // back to the client with a code
const secret = await auth.stepUp("/api/secret", { headers: { "Secret-Operation": "reveal" } });
```

A protected reveal trusts the step-up authenticator as its fresh-auth
issuer. Bind the application home once it is open:

```rust
let step_up = sso.step_up_authenticator();
let issuer = Arc::new(FreshAuthIssuer::new(step_up.clone()));
let policy = AuthChallengePolicy::new(max_age).trusting(&issuer).single_use();
let (app, _) = HomeBuilder::<Vault>::new(media, config.fresh_auth(policy)).open()?;
step_up.bind(&app)?;
```

A home that hosts both the identity home and the app can build the same
verifier with `identity.step_up_authenticator(RelyingParty::new(issuer)?,
device_bound)`. Bind each verifier to exactly one application home. A
second `bind` fails.

`auth.stepUp` reads the 401 challenge and signs it with a passkey, so the
proof covers only that intent and coverage. Each proof works once. Every
`/auth` refusal is the same empty 401, whatever the reason.

### Accept sign-ins from Okta or Entra and provision users with SCIM

The identity home can also be the relying party of external OpenID
providers. Register each provider, and give `SsoConfig` the transport that
reaches them; the federation routes mount with the others:

```rust
identity.register_federation(OidcProviderConfig {
    id: "okta",                                  // part of every principal key it names
    issuer: "https://corp.okta.com",
    client_id: "bank",
    allowed_algs: &[InteropAlg::Es256],          // nothing else is verified
    group_claim: Some("groups"),                 // optional group sync
})?;
let config = config.federation_transport(|request| https_call(request)); // GET, or POST of request.form
```

A link to `/auth/federation/start/okta` sends the browser to the provider
with a state, a nonce and a PKCE challenge, and sets a state cookie. The
provider returns to `/auth/federation/callback/okta`, which redeems the
code, verifies the ID token against the provider's published keys, and
checks `iss`, `aud`, `azp` (required with several audiences, and always
this client when present), `exp`, `nbf`, the nonce and `at_hash`. A
published key whose `use`, `alg` or `key_ops` names another purpose or
algorithm verifies nothing. It then signs the user in with a native
session and redirects to the login page, so App Homes still admit only
hybrid-signed tokens. Every failure is the same 401. Both routes are
`async_protocol_route`s. Set `HttpLimits::protocol_handlers` to bound
concurrent handlers per reactor and `keepalive_timeout` for idle streams.
Use `SsoConfig::lifetimes` with `SsoLifetimePolicy` to shorten sign-in,
code exchange or ceremony windows and tune provider key refresh and waits.
Code retention controls how long the service can recognize an expired code.

The user is the principal `idp:okta:sub:<sub>`. An email claim never names
it, because a provider may give an address to someone else. Read a user's
standing through a `FederatedSubject`:

```rust
let user = FederatedSubject::from_principal_key(&claims.principal_key);
let (principal, status) = identity.federated_principal(&user.unwrap())?;
```

Keys are fetched once per provider for every sign-in that needs them, with
no thread of their own. They are refetched an hour after they were fetched,
or when a token names an unknown key, at most once a minute. A failed
fetch, even one whose transport panics, is retried after a backoff.

SCIM 2.0 serves the provider's provisioning client:

```rust
mount_scim_routes(&mut router, &identity, SCIM_PURPOSE)?;
identity.register_workload(WorkloadSpec::new("okta", WorkloadKind::Worker, credential, SCIM_PURPOSE, SCIM_AUDIENCE, ttl)?)?;
```

The client is the workload named like the provider, with a hybrid token for
`SCIM_AUDIENCE` and that purpose, acting for no user. It reaches only its
own provider's users and groups; everyone else gets one 401. Users are
created, found with `filter=userName eq "..."` (a list needs a filter),
replaced and patched; groups gain and lose members. Each write applies
to what the home holds when it lands, so concurrent writes are not lost.
`active: false` or a DELETE deactivates the user, ends every session and
closes its streams; a write that leaves `active` out keeps the standing.
A sign-in that was waiting on the provider at that moment does not stand.

SCIM changes also reach every application home bound to a step-up
verifier. The change matches users by directory key. A suspension or
DELETE takes effect in the app before the SCIM response. Pending approvals
from that user then return `ApprovalDiscard::Inactive`. Reactivation lifts
only the provider's suspension. A local `deactivate_principal` stays in
place until the app lifts it. The identity home keeps a durable list of
every user whose standing it set. `bind` first gives the app each listed
user's current standing, so a user deactivated while the app was closed is
suspended before the app trusts anything, and its pending approvals return
`Inactive`. A user reactivated meanwhile has the provider's suspension
lifted. Binding again after a reopen, even a cold one, changes nothing.
Each open of the app takes a fresh verifier. Bind before you mount the SCIM
routes. To link a federated user with an earlier local author in the app,
call `identity.link_federated_author(&app, local, &subject)`.

An in-process provisioner applies the same writes without HTTP. Each one
takes the same path the routes take:

```rust
identity.apply_scim_user(&subject, &ScimUserWrite::Create { user_name: "alice".into(), active: None })?;
identity.apply_scim_user(&subject, &ScimUserWrite::Update { user_name: None, active: Some(false) })?;
identity.apply_scim_user(&subject, &ScimUserWrite::Delete)?;
```

## 6. Read through `Session::pin`

```rust
let pin = session.pin()?;
let project: Project = pin.row(beta)?;   // Required full row
let view = pin.view(task)?;              // TaskView
match view.cost {
    Disclosed::Present(cost) => println!("task {} costs {cost}", view.number),
    Disclosed::Absent | Disclosed::Withheld => println!("cost withheld"),
}
let page = pin.query(Tasks)?;            // QueryPage: rows(), next() cursor, plan()
```

- **Full rows.** As on a draft, `pin.row(id)?` requires the row and
  `pin.get_row(id)?` returns an `Option`. Both snapshot methods require `AllOpen`.
  For example, `let project: Option<Project> = pin.get_row(beta)?;` handles a
  project that may have been deleted.
- **Disclosed views.** Use `pin.view(task)?` for the generated `TaskView`.
  The sensitive `cost` field prevents a whole-row snapshot read at compile
  time. A reader without `ReadSensitive` gets `Disclosed::Withheld` for
  `cost`, which reveals nothing about whether a value is present.
- **Hidden rows.** Missing and hidden rows both yield `None` from `get_row` and `get_view`,
  `RefusalKind::NotFound` (`err.not_found()`) from `row` and `view`, and `false` from `exists`. Queries,
  walks and pages omit them.
- **Query plans.** `page.plan()` (via `worth_query_ops::OpsQueryPageExt`) reports `QueryPlan::Ordered { index }`
  when the index supplied the candidates and `QueryPlan::Scan` for a
  scan, including a scan over a sensitive key. To require an index, put
  `#[worth(index(ordered))]` on `Task::number` in the schema, add the
  following query to the program's `declare: [..]` list, and pass a set of
  task numbers in one call.

  ```rust
  #[worth_query_decl::listing(name = "pm.by_number", from = Task, public, require_index)]
  pub struct ByNumber {
      #[worth(on = number, cmp = "in")]
      pub numbers: Vec<u32>,
  }

  let page = pin.query(ByNumber { numbers: vec![3, 7, 11] })?;
  ```

  The flag also fits the flat `#[worth(name = "..", from = Task, public,
  require_index)]` form. Assembly returns `Error::QueryRequiresIndex`
  unless an ordered index has open keys and a required equality,
  membership, range or text prefix parameter on its first key, or a
  spatial index has an open box a required `overlaps` parameter reads. A
  partitioned one also needs its open partition fixed to one value, by a
  required equality or a constant of the filter, since a membership may
  name several partitions.
  An open, orderable `unique(number)` or `unique(sku, revision)` also
  qualifies. A bound on `sku` alone can drive the composite lookup.
  A bound on `revision` alone cannot. Every key field must be open.
  Assembly reuses suitable declared indexes first. For queries that still
  need a probe, it considers the fewest usable unique keys first, breaking
  ties by entity and the sorted list of candidate keys. It reuses a selected
  key when possible and otherwise adds the first candidate. Queries with
  identical choices supply the alphabetically first query name as the
  `QueryPlan::Ordered` label. Renaming a query can change this label while
  the probe's storage identity stays tied to the entity and ordered key fields.
  An empty membership list matches no rows. The query's `limit` still
  controls page size. When an index over open fields also lists the
  query's leading order keys, a page reads it in order and stops once it
  has enough visible rows. Otherwise the query projects every matching
  candidate before it sorts them and applies that limit. A comparison of a
  field with a constant in `filter`, as in `filter = "status == 1"`, narrows
  the same way a parameter does.
- **Filter budgets.** Query filters use `worth_query_decl::ExpressionProfile::interactive()`
  by default. To raise the budget on a query, define
  `const BATCH: ExpressionProfile = ExpressionProfile::engineering();` and
  use `#[worth_query_decl::listing(...)]` with `filter_profile = BATCH` (or
  `filter_profile = ExpressionProfile::engineering()`). Parsing, admission
  and each evaluation on disclosed fields use that same profile.
- **Function reads.** Declare the entity with `#[worth_query_decl::entity]`.
  A cursor is a copyable address. Only a getter observes a field. Missing rows
  and withheld fields stop the read. Use `.disclosed()?` to accept withholding.

  ```rust
  use worth_query_decl::EntityRef;
  use worth_query_host::{read, Answer, Disclosed, Reads};

  #[read(name = "pm.task_cost")]
  pub fn task_cost(r: &Reads, task: EntityRef<Task>) -> Answer<Disclosed<i64>> {
      r.at(task).cost().disclosed()
  }

  let answer = session.read_with_explain(TaskCost { task })?;
  let observed = answer.explain();
  // Dependencies are normalized and coalesced. They do not trace call order.
  let cache = answer.cache;
  let deadline = answer.valid_until;
  ```

  Declare `TaskCost` in the program. Pass the same request to `session.read`,
  `session.explain`, `session.watch` or `world.read`. Use `world.inspect`
  for callback inspection. A refused read also has `explain()`. A foreign key with `inverse = lines` gives the parent
  cursor a `lines()` method. Use `po.lines().order_by(PoLine::LINE).select::<LineView>()?`
  with a `#[worth_query_decl::view(of = PoLine)]` containing the order field.
  To bound the projection, insert `.page(after, limit)` before `.select`.
  Start with `None` and resume after the last child entity on the same pin.
  Use `r.fold::<OrderTotal>(first)?`
  for a declared reader fold on that snapshot. It returns `Whole::Undisclosed`
  when the fold requires a line the reader cannot see.
- **Lists.** Use `query_all(query)` for all disclosed rows in order.
  Use `query(query)` and `query_after(query, cursor)` for bounded lists.
- **Row order.** Rows tie-break by entity, so a page's order is total. Moving a
  row between scopes its reader sees alike changes no page and no cursor.
  Use the same pin for `query(query)` and `query_after(query, cursor)` to walk
  one snapshot. With a new pin, a sort-key edit can move a row across the
  cursor and cause a skip or repeat. Each page still checks current access.
  If a cursor is refused with `HOST_CURSOR`, restart from the first page.
- **Installed questions.** Declare `question = EntityRef<Item>` for a single
  subject or derive `WorthQuestion` and `WorthBinaryValue` on a type containing all
  operands. Add `#[worth(subject = item)]` to identify the subject through
  the `item: EntityRef<Item>` field. Otherwise `about()` returns `None`. Register each implementation once with `builder.bind_recipe::<W>(...)`.
  Use `pin.with_job(|job| job.ask::<W>(&question))?` (via `worth_query_ops::ReadHeadOpsExt`) or `job.ask::<W>(&question)?`. To persist
  the answer use `OpsHome::new(&home).memo_writer().persist_answer::<W>(job, &question)?`.
  Inside the recipe, use `confined.field`, `project`, queries and probes for
  declared inputs. For a child declared by `uses(Child)`, call
  `confined.ask::<Child>(&key)?` or `confined.ask_each::<Child>(&keys)?`.
  See [installed questions](memoization.md#installed-questions) for
  validation, ordered work, stop handling and domain refusals.
- **Measure producer work.** From the trusted home, sample
  `OpsHome::new(&home).diagnostics().question_stats::<W>(&pin, Some(&question))?` or use `None` for all
  readings of a fresh producer under that disclosure posture and relation epoch. For required
  producers use `OpsHome::new(&home).diagnostics().settlement_stats::<W>(Some(subject.id()))?`
  or `None` for all subjects. This latter measurement covers this
  open home alone: an environment fork counts apart, from zero. Keep it
  private to operators.
  Sample before and after an edit and call `after.since(before)?`, which
  refuses samples of different homes, subjects or resets.
  Memo hits include persisted reuse. A reuse across commits counts as a
  footprint skip. Settlement counts canonical evaluations, equal outputs
  and disjoint spatial subscriptions per changed posting for targets
  the commit has not already reached. `preview_executions` counts the
  callbacks completed for a preview, a merge under review, a gesture's
  frame or an inspection, none of which adds to `executions`. Landing an
  answer computed for one of them adds to neither, and shows as a replay in
  `attempts`. Verification does not contribute. Attribution visits
  matching spatial partitions while active. When finished call
  `OpsHome::new(&home).reset_producer_stats()?` to release selections and stop attribution.
- **Display one face at a time.** Keep one pin for the frame. For each
  face include its ID, scale and every other rendering option in the
  typed question and
  read the declared dimensions through `confined.field`. Both producer
  calls use the supplied pin. A persisted miss can write a Home memo
  row without moving the branch head or consuming redo. The
  [display history test](../crates/worth-query-open/tests/suite/display_history.rs)
  exercises six named faces at the same scale before and after undo.
  A fresh process reuses the first display of the restored revision
  and recomputes only the edited face on redo.

  Both calls encode the entire typed output as one atomic column.
  The stored codec limits column bytes to `worth_query_decl::lowering::MAX_COLUMN_BYTES`, nesting to
  64 and variable-length collections to 1,048,576 items in total. The
  **entire encoded Home delta**, including the memo binding and commit
  ID, must fit the 16 MiB WAL payload limit for persistence.
  Neither memo stages or retains blob content. Encoding a `BlobField`
  in the result only encodes its reference. `Draft::attach_blob` on a
  branch row is an authored edit and can clear redo. Use
  `pin.open_blob(face, Face::RASTER)?` to open the attachment selected by
  the frame under current read authority. `session.open_blob` takes
  a fresh pin. An open reader keeps its object.
- **Inspect a field.** With `worth_query_ops::{OpsLiveExt, OpsReadExt, OpsSessionExt, ReadHeadOpsExt}` in scope,
  pass a `CausalBudget { max_depth, max_nodes }` to
  `pin.why_derived(row, field, budget)` for the visible inputs of a
  derived value, or `pin.impact(row, field, budget)` for downstream
  fields and invariant names. Check `truncated` before treating either
  list as complete. `pin.lineage_of(row)` returns the current name and
  visible links when the row holds a name. Match the IDs returned by
  `session.live_impact(field)` against `live.id()` in that session.
- **Graph reads.** Each is typed by the relation's endpoints, so a
  `Part`-to-`Bin` relation's reads take and return the right row types,
  and a mismatch does not compile.

  ```rust
  use worth_query_ops::OpsReadExt;

  let bins = pin.neighbors::<StoredIn>(part, 50)?;     // Walk<Bin>
  let parts = pin.neighbors_in::<StoredIn>(bin, 50)?;  // Walk<Part>
  let held = pin.edge::<StoredIn>(part, bin)?;          // bool
  let near = pin.walk::<Attached>(part, EdgeDirection::Out, WalkLimit::new(3, 200))?;
  for (depth, row) in near.steps() {
      let view = row.view()?;                           // PartView, disclosed
  }
  ```

  A `Walk` holds the rows reached in `(depth, EntityId)` order, each as a
  `DisclosedEntity` (`view()`, `value(field)`, `id()`). `walk` starts at
  depth 0, needs a relation from a row type to itself, and enters each row
  once however many paths reach it. `WalkLimit::new(depth, rows)` bounds
  it; `truncated()` says the row bound left rows out, always the last
  ones. `neighbors` lists the rows one edge away, the start itself for a
  self-loop. Use a declared `WorthReach` for a bounded precedence question.
  A hidden row,
  or an identified edge whose own row is hidden, is never entered nor
  counted: it answers exactly like one that does not exist.

  A recipe that only needs identities can use `neighbor_ids` or
  `neighbor_ids_in`. Call `.complete()?` on the result before computing a
  total or an expiry over all visible neighbors. For a bounded list, check
  `.truncated()` and take `.into_prefix()`.

  To find a connected component, pass relations with the same declared
  entity at both ends. The program must declare the root entity even for
  an empty relation list. The walk checks both endpoint tables before
  following the relations in both directions at every hop.

  ```rust
  use worth_query_ops::{ReadHeadOpsExt, WalkRelation};
  let links = [WalkRelation::of::<Power>(), WalkRelation::of::<Air>()];
  let island = pin.component(machine, &links, 200, 1_000)?;
  ```

  This allows 200 distinct rows including the start and 1,000 visible
  adjacency visits across the whole walk. Each edge costs one visit at
  each endpoint, even when a cycle leads back to a known row. A symmetric
  link between distinct rows stores both directions, so a full walk spends
  four visits on it, two at each endpoint. Repeated
  relation names count once. Hidden endpoints and hidden edges cost
  nothing. Check `island.truncated()` before treating the result as
  complete. An edge cutoff can leave a partial last level, still sorted
  by entity ID.
- **Batch reads.** Annotate a struct with
  `#[worth_query_decl::view(of = Part)]` and the desired fields of `Part`. Given that
  projection `PartSummary` and a projection `BinSummary` of `Bin`, two
  hops use the distinct targets of the first hop directly.

  ```rust
  let bins = pin.neighbors_many::<StoredIn, BinSummary>(&parts, 500)?;
  let contents = pin.neighbors_in_many::<StoredIn, PartSummary>(bins.unique_targets(), 500)?;
  ```

  `bins.for_source(part)` lists target references. `bins.target(id)`
  borrows the projection shared by every source reaching that bin.
  Each hop limits visible pairs across all distinct sources in source
  then target ID order. Check `truncated()` on each batch for omitted
  visible pairs. Hidden rows and edges consume no entries.

  `pin.project_many::<PartSummary>(&parts)?` returns one
  `(EntityRef<Part>, PartSummary)` pair per distinct visible row in ID
  order. Missing and hidden rows are omitted. Join by the returned ID,
  since positions can differ from the input. A projection may mix plain
  fields with fields such as `cost: Disclosed<i64>`. A hidden cost gives
  `Disclosed::Withheld` while the other fields and rows remain available.
  Requesting `cost: i64` makes disclosure of that field mandatory.

  ```rust
  let summaries: std::collections::BTreeMap<_, _> =
      pin.project_many::<PartSummary>(&parts)?.into_iter().collect();
  ```

  A withheld field refuses the batch. With `worth_query_ops::ReadHeadOpsExt`,
  use `pin.rows_projected()`
  to count disclosed projections across reads. A memoized producer may
  project rows through `Reads`. Batched adjacency records the owners and projected fields it visits.
- **Field-grain reads.** `pin.project::<M>(id)` reads only projection
  `M`'s fields' aspects; `pin.aspects_read()` (via `ReadHeadOpsExt`) counts the aspects read so
  far. `pin.partition::<E>(scope)` returns one disclosure scope's rows from
  one contiguous scan: rows are placed in a cluster derived from their
  scope. A row's `stamp` moves only with fields the reader may observe.
- **Other branches.** `session.pin_at(PinTarget::Branch(branch))` pins another branch's
  head without switching to it. It refuses a branch the session may not
  enter exactly as it refuses one that does not exist.
- **Release disclosure.** `pin.has_unrestricted_read_disclosure()?` (via `worth_query_ops::ReadHeadOpsExt`) and
  `session.has_unrestricted_read_disclosure()?` (via `worth_query_ops::OpsSessionExt`) check current Home governance
  for the reader's branch and purpose, including on a historical pin.
  They require branch entry and sensitive read, branch read for Home
  records, and read in every disclosure scope (including sensitive read
  when the program has sensitive branch fields). A live read denial, even
  on an absent entity, or a policy that could withhold those rights by
  relation returns `false`. No domain rows are inspected. Secret reveal
  and custom capabilities remain separate. Check at the point of use.
  Scope zero is implicit. Declare each other scope with a scope grant
  before placing rows there. Revoking the last grant leaves the declaration
  in place because historical rows can still belong to it. Named programs
  require a new store if their existing image predates scope declarations.
- **Asking first.** `session.can(ability, target)` answers whether an
  attempt needing `ability` on a row, scope or branch would be allowed, for
  enabling a button before trying. On a branch it also applies the
  branch's protection and preconditions: no commit to a branch closed to
  direct writes, no fork of one closed to branching, no merge into one
  closed to merges, and no delete of `MAIN`, of a branch under an open
  gesture or of one the session may not enter. A row or branch the
  session may not see answers `false`, as an absent one does.
- **History.** `session.pin_at(PinTarget::Commit(commit))` reads history, disclosed under
  today's authority; `session.pin_at(PinTarget::Commit(to))?.diff_from(&session.pin_at(PinTarget::Commit(from))?)?`
  (via `worth_query_ops::OpsReadExt`) lists the rows two commits differ by.
  Use `session.history().commit_log(after, limit)?` to page through commits.
  Follow a parent with `session.history().commit_info(commit)?`.
  `record.replayed_from()` names the original commit of a
  cherry-pick, revert or reapplied merge.
- **Snapshot differences.** With `worth_query_ops::OpsReadExt` in scope, `let changes = pin.diff_from(&earlier)?` works
  across branches. A different home, principal or purpose returns
  `REL_FOREIGN_VIEW` (`err.code() == "REL_FOREIGN_VIEW"`). For `ChangeKind::Updated { fields }`, check
  `fields.contains(&Task::COST.id())`. Fields are distinct and ordered by
  declaration. A rewire alone has an empty payload field list.
  Use `let edges = pin.edge_diff_from(&earlier)?` alongside the row diff
  to catch relation edits even when neither endpoint row changed. Each
  `EdgeChange` names the declared relation, `from`, `to` and an
  `EdgeChangeKind` of `Added` or `Removed`. Both pins apply current rights
  on their respective branches. A visible rewire removes the old pair
  and adds the new one. A payload edit alone leaves adjacency unchanged.
- **Field revisions.** With `worth_query_ops::ReadHeadOpsExt`,
  `pin.why_changed(task, Task::COST, 10)?` returns up
  to ten disclosed revisions, newest first. Each includes the commit,
  kind, typed `after` value (`None` for a clear), timestamp, summary, replay
  origin and any merge decision. The actor requires branch `ReadSensitive`.
  Without branch `Read` the history is empty.
- **Durable answers.** Declare a reusable fresh producer and name it in
  the answer entity's `answers` attribute. This form of `WorthEntity`
  implements `WorthAnswer`. The subject must be a branch entity in the
  producer's `reads` list.

  ```rust
  #[worth_query_decl::question(name = "bank.price", question = EntityRef<Property>, output = u64, memo(Property::SIZE))]
  pub struct Price;

  #[derive(WorthEntity)]
  #[worth(name = "bank.appraisal", answers = Price)]
  pub struct Appraisal {
      pub property: EntityRef<Property>,
      #[worth(evidence)] pub asked: EvidenceRef<Price>,
      #[worth(answer)] pub value: Option<u64>,
  }

  let (home, _) = HomeBuilder::<Bank>::new(media, config)
      .bind_recipe::<Price>(|reads, lot| {
          let size = reads.field(*lot, Property::SIZE)?.present()
              .ok_or_else(|| Error::not_found_entity(lot.id()))?;
          Ok(2 * size)
      })
      .open()?;
  ```

  Register both entities and the producer in the program. Declare
  `writes(Appraisal)` on the action and run it with a writable branch
  subject. Each composed action asks on its own subject. For a new subject,
  commit the subject first, then ask in the next action. A same-action ask
  returns `HOST_UNBORN_QUESTION_SUBJECT`. The answer row stores the commit ID
  of the observation. A candidate containing that row would need its own ID
  before sealing its contents. The committed parent cannot witness a birth.
  Within the action, `let row = draft.request_answer::<Appraisal>(lot)?.row();`
  records the question on the action's parent and writes the result, basis
  stamp and observed inputs together. Each new asking commit gives you
  a new row even if the price repeats. Spatial probes through
  `r.probe_ids::<Areas>(window)?` record the
  area even when it contains no rows.

  Keep the row reference. After reopening, `pin.standing(row)?` checks the
  original line without rerunning the producer. A missing or foreign line
  and a reader lacking an input right all yield `None`. For a visible line,
  match `Standing::Current { value, asked_on }`. A producer returning
  `Option<V>` can leave a question `Open` by returning `None`. A changed
  input yields `Standing::Retired { historical }`, and a reached deadline
  yields `Standing::Expired { at }`.
  Use `draft.read_answer(row)?` to take a current value into another action.
  Reading a row again, or relying on it, walks only the commits since the same
  reader last read it. Each row read holds one entry of the memo budget. An
  evicted entry, a changed grant, a pin behind the last one read or a
  restart costs one full walk from the ask. A question that reads witnessed
  rows, names or settled pages is walked in full after every commit, since
  the head can change who may see what older commits held.
  The seal rejects a draft that changes the inputs of an ask or reliance.
  The ordinary row view exposes only the subject.
- **Answers a person gives.** Mark the value `#[worth(answer = person)]`.
  The question's output is then what the person is told, and the row waits
  as `Standing::Open` until somebody supplies the value:

  ```rust
  #[worth_query_decl::question(name = "floor.inspect", question = EntityRef<Part>,
          output = u64, refusal = Refused, memo(Part::SIZE))]
  pub struct Inspect;

  #[derive(WorthEntity)]
  #[worth(name = "floor.inspection", answers = Inspect)]
  pub struct Inspection {
      pub part: EntityRef<Part>,
      #[worth(evidence)] pub asked: EvidenceRef<Inspect>,
      #[worth(answer = person)] pub measured: Option<u64>,
  }

  let (home, _) = HomeBuilder::<Floor>::new(media, config)
      .bind_recipe::<Inspect>(|reads, part| {
          let size = reads.field(*part, Part::SIZE)?.present()
              .ok_or_else(|| Error::not_found_entity(part.id()))?;
          Ok(size)
      })
      .bind_answer_check::<Inspection>(|asked, measured, _parts, work| {
          work.charge(1, ChargedBytes::new(0))?;
          if measured > asked {
              return Err(AnswerRejection::refused(Refused::TooLarge));
          }
          Ok(())
      })
      .open()?;

  // In an action that writes Inspection, run on the row or its subject:
  draft.answer(inspection, 41)?;
  ```

  The writer needs `Write` on the subject. The value lands only while the
  question still stands on the head the commit reaches. An edit that was made
  and restored in later commits closes the question with
  `HOST_ANSWER_CLOSED` (`err.code() == "HOST_ANSWER_CLOSED"`). Ask again for a new row.
  `bind_answer_check` registers the one check a supplied value passes, whether a person
  or a job supplies it. It sees the question's output, the value and the
  uploads in custody, never a row or a clock. Return
  `AnswerRejection::refused(reason)` with the refusal the producer declares
  to reject the value. Charge the `Work` it is lent and use `?`, so a budget
  or cancellation stops the check and leaves the question open. Opening
  a home refuses a supplied answer with no check, or with two.
- **Answer history.** Run `draft.request_answer::<Finding>(part)?` in an action
  on that same part. The asker needs write authority there. Undo and
  redo restore the original history. A fresh ask after undo creates a
  distinct row, even when all inputs match. Keep its typed row reference
  and call `pin.standing(row)?` to read the answer after reopening.
  A scope move retires a whole-relation reading when the relation epoch
  changes. A field-only reading still compares the selected observations.
  Use `draft.read_answer` for a dependency outside an approval case.
  To find the latest answer by subject, call
  `pin.current_answer::<Finding>(part)?`. A unique newest disclosed ask
  yields `Some(StandingAnswer { row, value, asked_on })` only while supplied
  and current. An open or retired newer ask supersedes older values. A tie
  gives `None`. Hidden asks never enter the choice. The same lookup on a
  draft or confined reader records the subject prefix even when empty.
  An ask reads the action's parent. See the
  [candidate-view design note](candidate-view-asks.md) for the seal rules.
- **Merge decisions.** On a pin at a merge, with
  `worth_query_ops::ReadHeadOpsExt`, `pin.why_merged(task, Task::COST)?`
  returns a `FieldMerge` with a decision and an optional `source_branch`.
  The branch that wrote the source parent is shown only while readable.
  Untouched, absent and withheld fields return `None`, as does an ordinary
  commit. A stable name reference can report `LineagePrecedence` when
  its disclosed record changes.
- **Durable review.** With `worth_query_ops::OpsSessionExt` in scope, `let shown = session.durable_shown()?` samples
  `shown.pin()` and `shown.head()` together. Both this call and
  `session.durable_branch_head()?` refuse memory-only forks and gestures
  with `HOST_SPECULATIVE_BRANCH` (`err.code() == "HOST_SPECULATIVE_BRANCH"`). After adoption, select the parent to
  review the landed change. A history position alone cannot authorize a write.
- **Reviewed actions.** Pass `shown.head()` to `session.plan`. A new request
  against a different Home or branch, or a head that moved through publication
  (even away and back), returns `REL_HEAD_MOVED` (`err.head_moved_branch()`) without rebasing, publishing
  or consuming the key. Review the changed head before resubmitting.
- **Retiring a draft branch.** Capture `session.current_branch()?`,
  `session.expected_sharing()?` (via `worth_query_ops::OpsSessionExt`) and `session.branch_head()?` while standing
  on it, and refresh the head after your own commits. Switch away and call
  `branches().delete_expected(branch, &head, &sharing)?` (via `worth_query_ops::OpsSessionBranchesExt`). It deletes only
  that branch, never another that took its name. It refuses with
  `REL_HEAD_MOVED` (`err.head_moved_branch()`) when someone committed, and `REL_SHARING_MOVED` when a
  grant on the branch was made or revoked. `branches().delete(name)?` deletes
  whatever holds the name now.
- **Keyed retries.** Reviewed keys are scoped to the branch, principal and
  purpose. WORTH binds the action, subject and reviewed position to the
  request. Retry an uncertain outcome with the identical head, key and
  payload digest. After current authorization, a matching receipt replays
  before the head check without entering the draft, even after undo or a
  restart. Reusing that key for other input returns `Refused::IdempotencyConflict`.
  A matching retry returns exactly the original identities.
  Read current state separately. Branch policy determines durability.

### Define an ordered summary

Use `worth_query_decl::WorthSummary` for a total, associative fold in key
order. Provide an identity and 3 to 16 samples that cover extremes and ties.
`ProgramDecl::of::<P>()` validates every reduction and fold summary automatically
(checking both identities, every sample triple, and the declared payload bound of
at most 1,024 bytes, with a compile-time wire-bound assertion). `ExactSum<Unit>::of(i64)`
counts members and accumulates in `i128`. Give each unit a distinct
`WorthBinaryValue` fingerprint so stored sums cannot change units. Its `total()` returns `None` only
when the count exceeds `u64::MAX`. In a `Whole<S>` fold, an undisclosed
operand withholds the entire answer.

### Fold a value along an acyclic relation

Derive `WorthFold` on a unit struct; single-field folds with no edge input
auto-generate `FoldLaw` (use `custom_law` to write a custom `FoldLaw` impl).
List the fold in `worth_program!` `declare: [...]`.

```rust,ignore
#[derive(WorthFold)]
#[worth(name = "stock.kit_mass", along = KitLine, node(Item::TARE_GRAMS),
        edge(KitLine::QUANTITY), summary = Grams,
        withheld_targets = "a shipping weight that omits a part is wrong")]
pub struct KitMass;
impl FoldLaw for KitMass {
    fn node(item: KitMassNode) -> Grams { Grams::of(item.tare_grams) }
    fn edge(line: KitMassEdge, part: &Grams) -> Grams { part.times(line.quantity) }
}

let weight = ctx.fold::<KitMass>(kit)?;
```

`node(row)` is the local contribution. `edge(line, child)` is the effect of
one line, and by default passes the child's summary through. The relation
must be `acyclic` and join one table to itself. Only an identifiable
relation has line fields. Each input is one required stored field, so an
`Option<T>` or `additive_set` field is refused at compile time. Lines combine
in line ID order for identifiable relations and target ID order for plain
relations.

A bolt shared by two brackets is evaluated once. If the kit uses two of
one bracket and three of the other, and they require five and seven bolts,
the total is `2 × 5 + 3 × 7 = 31`. To count each distinct class once, use a
bounded set such as a bitset with union. To interpret a weighted fold as
an exploded parts list, the edge transform must preserve the identity and
distribute over combine. Sticky overflow followed by a zero quantity can
break that law.

The declaration chooses one disclosure mode.

| Attribute | What the reader can learn |
|---|---|
| neither | Hidden parts and lines are absent. A withheld field on a visible node or line makes the answer `Whole::Undisclosed` all the way up. |
| `withheld_targets = "reason"` | A hidden part or line also makes the answer `Undisclosed`. The reader learns that something is hidden, never how much. |
| `releases = "reason"` | Protected inputs contribute to a summary of at most eight payload bytes, settled inside each commit. Everyone who may see the row may read that summary. |

Read the first two with `job.fold::<F>(root)` under the caller's rights and
job budget. With `worth_query_ops::ReadHeadOpsExt` in scope, a pin can run the same operation with `pin.fold::<F>(root)`. Only visible nodes and lines are charged, so spending tells nothing
about hidden ones. A stop returns its error and stores nothing. A hidden or
absent root is `Undisclosed`. `OpsHome::new(&home).memo_writer().persist_fold::<F>(job, root)` also saves
each node's answer for reuse after the home is closed and opened again.

Register a released fold with `HomeBuilder::bind_released_fold::<F>()` and read it with
`pin.released_fold::<F>(root)` (via `worth_query_ops::ReadHeadOpsExt`). It returns `None` for a row the reader may not see. Its failures
name no row, since the cause may be hidden.

`OpsSessionExt::live_fold` and `live_released` (in `worth-query-ops`) follow one root. Each `poll` returns
`Frame::Quiet` while the answer is equal. A private line gives no notice, so
poll a `withheld_targets` fold before acting on its answer.

When a node's answer stays equal, its ancestors reuse theirs. Recomputing a
kit with 5,000 lines still combines all 5,000 contributions. The
[stockroom tests](../crates/worth-query-open/tests/suite/stockroom/kits.rs)
show budgets, merge, backup and reopen.

### Read an account's pocket in cents

Declare both the co-disclosed child and the reduction in `declare: [..]`.
Keys and ordering fields must be open. Leaves can include
protected local scalar fields. When a reader lacks the owner or any
required field, the reduction withholds the entire answer before checking
for members. A required producer can emit the child using `bind_row_producer`
with the same disclosure owner and an emission key. Replacements and
retractions update the same tree.

```rust
#[derive(WorthEntity)]
#[worth(name = "bank.allocation", disclosed_with = Account)]
pub struct Allocation {
    pub account: EntityRef<Account>,
    pub pocket: i64,
    pub usd_cents: i64,
}

#[derive(WorthGroup)]
#[worth(name = "bank.pockets", groups(Allocation by (Allocation::POCKET)))]
pub struct Pockets;

#[derive(WorthBinaryValue)]
#[worth(name = "bank.usd_cent")]
pub struct Cents(pub i64);

#[derive(WorthReduction)]
#[worth(name = "bank.by_pocket", group = Pockets,
        leaf(Allocation::USD_CENTS), summary = ExactSum<Cents>)]
pub struct ByPocket;

fn balance(session: &Session<Bank>, account: EntityRef<Account>)
    -> Result<Whole<ExactSum<Cents>>, worth_query_host::Error>
{
    session.pin()?.reduction::<ByPocket>(&worth_query_host::GroupRef::<Pockets>::new(account, (7,)))
}
```

To total independently disclosed lines, declare a required reference
`order: EntityRef<Order>` with its ordinary lifecycle policy and use it as
the grouping field.

```rust
#[derive(WorthReduction)]
#[worth(name = "sales.total", on = Line, by = order,
        leaf(line_total_cents), summary = ExactSum<i64>)]
pub struct Total;
```

Read it with `pin.reduction::<Total>(order)?`. The owner and every
contributing row and source field must be visible for `Whole::Known`.
One hidden contributor gives `Whole::Undisclosed` for the entire bucket.
The index only visits that bucket. A co-disclosed class can still use
`by = owner` and check access once.

A zero-cent allocation counts as a member. A complete empty pocket has
`total() == Some((0, 0))`. A missing or hidden owner gives
`Whole::Undisclosed`. To fold in posting order, add
`ordered_by = Allocation::POSTED` for a stored posting field. Ties use the
immutable member id. A custom summary implements `ReductionLeaf<T>` for
one field or the corresponding tuple for several fields. Declare
`reductions(ByPocket)` on a required producer to use
`reads.read_reduction::<ByPocket>(&at)?` and inherit the leaf disclosure policy.

A pin acquired at the head retains its original cents across a price or
pocket edit. Membership changes, a rewind (even undo followed by redo),
a fast-forward or an arbitrary historical selection can yield
`SnapshotStale`. Acquire a new head pin if the current balance is acceptable.
Never substitute today's balance for an unavailable historical one.

### Keep every pocket nonnegative

Add the floor to the program's `declare: [..]` list. Use an open signed
reduction over one i64 bucket and one i64 amount, with no order fields.

```rust
// Inside worth_program!
declare: [ByPocket, CreditFloor, nonnegative(ByPocket, "bank.pocket_floor")],
```

A teller can replace a hold without first looking up the balance.

```rust
fn replace_hold(teller: &Session<Bank>, hold: EntityRef<Allocation>, cents: i64)
    -> Result<(), worth_query_host::Error>
{
    teller.act(ReplaceHold { hold, cents })
}
```

With 100 cents and a zero hold, setting the hold to −100 succeeds.
Setting it to −101 leaves the head unchanged and returns
`HOST_INVARIANT` (`err.invariant()` with `rule() == "bank.pocket_floor"`) with the message
“the group total would be negative”. The teller needs write permission
and read access to the affected accounts, including the one a move leaves.
A write-only caller cannot use the response to test a guessed balance.

Merges check the combined holds. Resolve field conflicts first. If the
floor still fails, correct the source allocations and preview again.
When adding the rule to existing data, reconcile each branch before
relying on full coverage. Repair a negative pocket under the prior
program or in an authorized migration and retry the transition.

### Guard a withdrawal with the staged balance

Use the same index in an ordinary action. Declare `Teller` with
`writes(Allocation)` for the insert. An action can read the total without
that declaration. The actor needs access to every reduction input at the
owner's original and staged scopes. Missing field access returns `Withheld`
even for an empty bucket. WORTH binds the action's input to the key.

```rust
use worth_query_host::{Error, IdempotencyKey};
use worth_query_ops::OpsDraftAdvancedExt;

#[derive(Debug)]
enum Withdrawal {
    InsufficientFunds,
    Platform(Error),
}

impl From<Error> for Withdrawal {
    fn from(error: Error) -> Self { Self::Platform(error) }
}

#[worth_query_host::action(name = "bank.withdraw", subject = account, writes(Allocation))]
pub fn withdraw_action(
    w: &mut worth_query_host::Draft<'_, Bank, WithdrawAction>,
    account: EntityRef<Account>,
) -> Result<EntityRef<Allocation>, Withdrawal> {
    if w.staged_total::<ByPocket>(&worth_query_host::GroupRef::<Pockets>::new(account, (7,)))?.sum() < 60 {
        return Err(Withdrawal::InsufficientFunds);
    }
    Ok(w.insert(Allocation { account, pocket: 7, usd_cents: -60 })?)
}

fn withdraw(
    teller: &Session<Bank>, account: EntityRef<Account>, key: IdempotencyKey,
) -> Result<EntityRef<Allocation>, Withdrawal> {
    let plan = teller.plan(WithdrawAction { account }).map_err(Error::from)?.keyed(key);
    teller.execute(&plan, None)
}
```

With 100 cents available the first successful call returns the new allocation
reference. Read the balance on a fresh pin. A domain refusal rolls back the
attempt. A declared floor also protects against other actions overdrawing.
Keep external calls out of the closure. A fresh action can retry proven
no-effect races up to eight attempts before `Contended`. Keyed actions use
the keyed runner. After `Indeterminate`, recover and repeat the **same key
and request** within its retention window. `InFlight` means the request is
still running. `Refused::IdempotencyConflict { .. }` signals different inputs. An expired key returns
`Refused::IdempotencyExpired`. A retry returns the original allocation reference. Read a new pin for
today's balance, which may have changed since the withdrawal.

A draft total visits pending keys and projects affected members. Reading
after each insert can revisit every earlier insert. A declared query still
reads the starting head. Group reads are unavailable inside speculative
ordered field evaluations. A read with no publication gives no guarantee
for a later transaction.

### Optional read replicas

For a single typed row, use `session.replicated_row(account)?` (via `worth_query_ops::OpsSessionExt`) on the
source. Its result is the same governed view as `session.pin()?.view(account)?`.
A missing or lagging replica leaves the source serving the read locally.
Keep the transport reactor running independently of the calling thread.
The caller waits at most 500 ms for a remote response before retrying locally.
Only the source can admit and release a principal read.

For deployment, declare a `Replicate` variant with `WorthAbilities` and
include the ability set in `worth_program!`. Provision a distinct member ID,
positive generation, random 32-byte channel key and the two pinned leaf
certificates in DER form. Keep the key in operator custody. The deployment
digest and installed program must agree at both sites.

```rust,ignore
let ability = Operations::Replicate.ability();
let site = ReplicaSite::new(deployment, member, generation, ability, key,
                            (source_der, destination_der))?;
home.govern(|tx| tx.grant(&Grant::allow(worth_query_host::grant_named(b"replicate-east"), peer,
                      Rights::of(&[ability]), site.target(home_id))))?;
let source = OpsHome::new(&home).replica_source(site.clone())?;
source.authorize(peer)?;
```

The transport operator maps the destination certificate to that active peer,
who also needs `Enter` on `MAIN`. Register `server.serve_replica(site.clone())?`.
On the destination use the same Home ID with a separate empty directory,
`DirectoryMode::CreateOnly` and `HomeBuilder::<Bank>::directory(path, mode, config)
.open_replica(site)?`. Reopen with `ExistingOnly`. Call
`client.follow(&replica)?` on a fresh mutually authenticated connection and
drive the usual Net steps. Keep all schedule and effect handlers at the source.

`replica.status()?` reports received, durable and applied points, the release
and any reseed reason. These are operator diagnostics. Reconnect after a
transport interruption. For retired coverage or divergence, isolate the old
directory and enroll a new blank destination. A base or individual successor
including its objects must fit the 32 MiB transfer limit. There is no
promotion, writer reopen, disconnected session or secret reveal on this handle.

## 7. Keep it live with `Session::live`

```rust
use worth_query_host::{Frame, Pace};

let mut live = session.live(Tasks, Pace::immediate())?.with_fold(Task::COST);
match live.poll()? {
    Frame::Reset(_) | Frame::Delta(_) => println!("total {:?}", live.folded()),
    Frame::Pending { .. } | Frame::Quiet => {}
}
```

- **Evaluation limits.** Set `ExecutionProfile::live_evaluations` to bound live
  projection and reduction work per evaluation. The default is unlimited.
  When `poll()` refuses and `error.interruption()` is
  `Some(Stop::Execution(ExecutionStop::BudgetExceeded))`, the last
  delivered frame remains valid and the next poll retries.
- **Pace.** `Pace::debounce(span)` and `Pace::throttle(window, leading)`
  run on the home's clock. A burst of commits costs one evaluation.
- **Frames.** `Frame::Reset` replaces the whole view, and `Frame::Delta`
  carries `RowDelta`s to apply: `Update { entity, fields }` holds a
  `FieldPatch` of only the fields whose disclosed value changed
  (`fields.get(Task::TITLE)?`). The page moves only the changed rows,
  `O(k log N)`, and rebuilds when more than `min(N / 4, 4096)` rows of its
  entity had a read field change as this reader sees them, for `N` rows
  admitted; other tables' rows and unread fields never count. A fold
  keeps `Aggregate { count, sum, min, max }` over the values this reader
  may see, and re-reduces `O(log N)` per changed row; a folded field the
  query does not select stays off its rows. Counters fold their totals.
  `live.stats()` (via `worth_query_ops::OpsLiveExt`) returns `LiveStats`: evaluations, wakes delivered, rows
  touched, `last_buckets_touched`, fold work and whether the last
  evaluation rebuilt, each counting only what this reader observes.
  If you buffer a live response, capture `live.delivery()?` before polling.
  Check `delivery.is_continuous()?` before each write. A hidden relation edit can
  silently update the fingerprint without triggering an evaluation or
  changing a pacing deadline. On `false` or refusal, discard buffered
  output and reopen the stream under current authority.
- **Groups.** `session.live(Accounts, pace)?.grouped(Account::REGION,
  Account::BALANCE)` keeps an `Aggregate` per region: `Reset` holds
  every region, and `Delta` holds `GroupDelta::Upsert { key, aggregate }`
  or `Remove { key }` for only the regions whose fold changed, in key
  order. A row moving between regions touches those two alone; a row
  whose key or value this reader may not see joins no region, exactly as
  one with no key. The key must be a field of the query's own entity. A
  grouped view reads and watches only the query's filter and parameter
  fields, the key and the folded field: editing a field the query only
  selects or orders by never wakes it or counts toward a rebuild.
- **Waking.** `live.on_dirty(cb)` wakes a host instead of polling, from the
  moment the view opens. It stays silent for edits this reader cannot see,
  and for any field the query neither selects, compares, filters nor
  orders by: declare `select(title, number)` on the query to show and
  watch only those. Use the callback to schedule a poll. The publishing
  thread can still own the branch lane, so avoid a synchronous write back
  to it. A disclosure failure or authority change can wake a page with
  unread data. Overlapping wakes for one registration coalesce into a
  later pass. A callback already captured can finish after close.
- **Predicate routing.** Pages, groups and folds can skip unrelated edits
  using one open field with an ordered encoding, even without an ordered
  index. A rank edit wakes the page for the row's current code. A move from
  code 1 to code 2 wakes both pages. The query still checks every condition
  after disclosure. Permission changes and rewinds can require a reset.
  A scope move is judged at both heads, even when the row's fields
  and physical keys stay the same. Leaving a readable scope removes
  the row. Moving between two hidden scopes alone causes no data wake.
  A branch switch rebinds the watch. Revocation always takes priority.
- **Measuring fan-out.** Run
  `cargo nextest run -p worth-query-open -E 'test(a_parameter_move_leaves)'`.
  One viewer holds 2, 10 and 100 unpaced pages for distinct codes,
  first as independent watches and then through one `live_streams()`
  controller. Only one page matches the edited row. The test
  counts callbacks, polls every page (including quiet ones) and compares
  the change in `live.stats().evaluations` (via `worth_query_ops::OpsLiveExt`). Each rank edit costs one
  wake, one evaluation and one field patch. The move costs two wakes
  and two evaluations. On a stable rank edit WORTH looks up just
  the matching query in either layout. Each additional matching page
  has its own delivery window. Uncertain rows and authority changes can
  still require every query in the affected group. See the
  [separate traversal and delivery counts](live-query-fanout.md).
- **Revocation.** When a reader's rights are revoked, their live views move
  on the next poll. Snapshots pinned before the revocation drop the revoked
  rows and fields at their next read.
- **Commit notices.** Keep one watch for each branch you monitor.

  ```rust
  let watch = session.on_commit(move |notice| {
      let _ = sender.send((notice.branch, notice.head));
  })?;
  ```

  Each watch stays on the branch where it opened, even after a session
  switch. It reports each disclosed edit's publication head in order, even
  when several edits publish together. Inserting or deleting a visible
  `disclosed_with` child, deleting its parent with it, or moving a document
  between readable folders can reset a row stream. The watch still reports
  each exact head if the reader keeps all rights on surviving rows.
  Hidden moves and deletions that leave access unchanged stay silent and
  preserve pending notices. Moving a document out of reach discards them.

  The watch rechecks entry and polls for authority changes before each
  callback. Loss of entry, an authority reset, failed disclosure or overflow
  discards pending notices without a callback. Use a change stream when the
  display needs to recover from lag. Keep callbacks short and drop the watch
  to unsubscribe.
- **A computed value.** Open `let mut watch = session.watch(OrderPage { order })?`
  and register `watch.on_dirty(wake)?`. For a clock-dependent calculation use
  `session.watch_sample(|reader, as_of| ..., wake)?` with the supplied time.
  The computation may be retried. Keep it free of side effects. Poll once,
  then schedule a poll on each wake and at the earliest `watch.next_wake()?`.
  WORTH tracks changes to the rows and relations read on each turn, including
  replacement deadlines. `Live::Value` replaces the value. `Live::Pending`
  keeps it and supplies the next timer, including an immediate retry under
  contention. `Live::Refused` replaces it with a refusal and keeps watching.
  Clear the display on `Live::Withdrawn`. For a separate renderer handoff,
  use `let frame = watch.frames()?` and call `frame.accept()?` at delivery.
  An abandoned frame leaves the answer due. `frame.revision()` reports the
  last accepted revision of this watch. It reveals no branch commit count.
  Call `watch.close()` to unsubscribe.
- **A screen with several sources.** Open `session.frames()?` and
  schedule polls with `display.changes().on_dirty(wake)?` and `next_wake`. Handle withdrawal first.
  Read all siblings from the offered pin and call `display.accept(offer)?`.
  Pass a failed question to `display.refuse(offer, error)`. A delivered
  decline clears the offer and its old answer. A transient failure can retry.
  The display arms the earliest future disclosed deadline automatically.
  To compare alternatives use `offer.shown().select(|pin, as_of| ...)`
  and return `Ok(Some(winner))` with a typed entity reference, or `Ok(None)`.
  Use the supplied sample for eligibility. The winner contributes its
  deadline even if the displayed value is unchanged. See [Show one bundle from one pin](primitives.md#show-one-bundle-from-one-pin).
- **Change streams.** `session.changes()?` (via `worth_query_ops::OpsSessionExt`) compares disclosed rows between polls
  (`Frame<u64, Vec<RowChange>>`). A stream that falls behind gets `Reset`.
  That poll resumes at the head and rearms `on_dirty` for the next
  observable edit. No extra poll is needed to drain older items.
- **History moves.** Live pages, folds and change streams follow the
  session. After `session.history().undo(&seen)`, `session.history().redo(&seen)` or `branches().switch(b)`, the
  next poll delivers a `Delta` of what differs, not a `Reset`. A switch to
  a branch where other authority decides what the principal sees (a deny
  on one of the branches, an elevation on one of them, or any switch under
  a policy that discloses through relation edges) resets a change stream
  and rebuilds a fold instead, and a revocation that landed before the
  switch still resets. A switch does not call `on_dirty`; poll after
  switching.

### Settle rows from several owners

A clash between two suppliers' parts belongs to neither of them. Declare it as
a settled row and let WORTH find the pairs. This continues a program with
`Part { area, load, cost }`, where `cost` is sensitive, and a supplier's
`Recipe`, whose `weight` is `#[worth(public_projection)]`:

```rust
#[derive(WorthIndex)]
#[worth(name = "floor.areas", on = Part, spatial(area))]
pub struct Areas;

#[derive(WorthSettledRow)]
#[worth(name = "floor.near", key(left, right), witnessed_by(left, right))]
pub struct Near {
    pub left: EntityRef<Part>,
    pub right: EntityRef<Part>,
    pub load: i64,
    #[worth(sensitive)]
    pub price: Detailed<i64, Unpriced>,
}

#[derive(Clone, Debug, PartialEq, Eq, ProducerRefusal)]
#[worth(name = "floor.unpriced")]
pub enum Unpriced {
    #[worth(say = "a part has no cost")]
    NoCost,
}

#[worth_query_decl::settle_inputs(reads(Part::COST))]
pub struct NearDetail;

#[derive(WorthPairProducer)]
#[worth(
    name = "floor.find_near", left = Areas, right = Areas, row = Near, pad = 0.5,
    reads(Part::LOAD), detail = NearDetail, linked(MadeBy, Recipe::WEIGHT)
)]
pub struct FindNear;
```

List them in `worth_program!` `declare: [..., Near, FindNear, ...]`, then give the home both callbacks:

```rust
let (home, _) = HomeBuilder::<Floor>::new(media, config)
    .bind_pair_producer::<FindNear>(
        |reads, left, right| {
            let mut load = 0;
            for part in [left, right] {
                let weight = reads.linked_field::<MadeBy, _, _>(part, Recipe::WEIGHT)?;
                load += reads.read_field(part, Part::LOAD)? + weight.unwrap_or(0);
            }
            Ok(Some(NearOpen { load }))
        },
        |reads, left, right, open| {
            Ok((reads.read_field(left, Part::COST)? + reads.read_field(right, Part::COST)?) * open.load)
        },
    )
    .open()?;
```

- **Who sees a row.** Whoever sees every row it was computed from. Grants on
  the settled row itself do nothing. A reader missing one part gets the same
  answers as if that part did not exist.
- **What a callback may read.** The declared open fields of its two ends, or of
  a row whose witnesses are all theirs. Return `Ok(None)` for no row, or
  the producer's declared refusal as `Err(reason.into())` to settle the pair
  undecided. Neither stops the commit. An undeclared read does. A page's
  `gap.refusal::<FindNear>()?` gives the reason back in its own type.
- **Restricted values.** Only the second callback reads the `detail` set, and its
  answer is one `Detailed` field under the policy of those reads. If it
  refuses, `Detailed::Failed(reason)` is stored in that field, so a reader
  without the right cannot tell. Use `bind_pair_producer` for a row without one.
- **Two ways to meet.** Spatial indexes join boxes in one partition, no further
  apart than `pad`. Ordered indexes join equal keys. An index on a settled row
  can be joined too: placed paths against each other, or drawing views against
  the paths of their product.
- **Placing shared assemblies.** `bind_path_producer` settles one row for each way
  down from a root, so a part in an assembly used twice has two rows, each
  with its own witnesses. Its callback receives the same `ProducerReads`.
  Declare `probes(Overrides)` to probe a class under a row on the path.

To join each path to its terminal item's children, declare
`key(root, owner), witnessed_by(path)` on the settled path row. Give
`owner` a required open `EntityRef<Item>` matching the inward relation's
target. Join `ordered(owner)` to the child index and keep `ordered(root)`
or a root-partitioned spatial index for views. The engine fills both fields.
`Below::Stop` keeps the current target and `Below::Substituted` replaces it.
A reader must see the target as well as the route. An absent or hidden
substitution yields no visible step. A retained step with no declared
target and no substitution leaves a `MissingTerminal` gap at the root
unless the step already has a refusal. No child is inferred for an unknown
owner.

For automatic registration, put the pair declaration directly on the
deciding function. This works inside a `#[part]` implementation too.

```rust
#[worth_query_host::settle(name = "bore.clearance",
    pairs(left = Boxes, right = Boxes, row = Fit, pad = 0.25),
    reads(Solid::DRILLED))]
pub fn clearance(r: &mut ProducerReads<'_, Clearance>,
    a: EntityRef<Solid>, b: EntityRef<Solid>)
    -> Result<Option<FitOpen>, Unproduced> {
    let drilled = r.read_field(a, Solid::DRILLED)? || r.read_field(b, Solid::DRILLED)?;
    Ok(Some(FitOpen { clash: !drilled }))
}
```

List the producer and row in the program. `session.watch` can read
`r.pairs::<Clearance>(PairQuery::Window { probe, clearance: 0.0 })?`
together with a reduction on the same snapshot. Handle gaps even when
there are no hits. The window tracks both entrants and departures.

Read the pairs of one end, whichever side it is on:

```rust
use worth_query_host::PairQuery;
let page = pin.pairs::<FindNear>(PairQuery::Left(part))?;
match page.complete() {
    Ok(rows) => show(&rows),
    Err(incomplete) => {
        let (rows, gaps) = incomplete.into_parts();
        show_unfinished(&rows, &gaps);
    }
}
```

**Coverage.** A page holds its rows and its gaps: every pair of that end this
reader sees that could not be decided, and every undecided row it was joined
from, down to the one that refused. With a join on several fields, only rows
that agree on all of them count. An empty page with a gap does not mean clear. `complete()` gives the
rows only when there is no gap. `PairQuery::Right(end)` starts from the right end of
a join of two kinds. `PairQuery::Within { end, clearance }` narrows to a clearance no larger than
the pad, and refuses a larger one, because pairs further apart were never
settled. For a spatial self-join, use
`pin.pairs::<FindNear>(PairQuery::Window { probe: area, clearance })?` (or
`probe: (root, area)` for a partitioned spatial index).
Both ends must be in the selection. The page contains each decided pair once
and reports gaps, including upstream gaps in the partition. A confined read
tracks the selection even when no pairs match.
`OpsReadExt::settled::<I>` and `OpsSessionExt::live_settled::<I>` read a spatial index of the row
partitioned by one of its key fields, with the same gaps. A live one wakes for
settled rows that touch its box and for any change to the rows behind a gap.

**Totals are readings.** Do not settle a count or a sum over such rows. A
total over every owner would tell each reader how much is hidden from them.
Compute it with `pin.with_job(|job| job.ask(...))` or `pin.fold` (via `worth_query_ops::ReadHeadOpsExt`) from the rows the reader sees: two readers may
get different totals, and both are right.

**What a released projection reveals.** `Recipe::WEIGHT` above reaches everyone
who sees the pair, including someone who may not see the recipe. They learn
that a recipe is linked, its weight, and when the weight changes. They learn
nothing of its other fields, not even that one changed. Release only what you
would tell every reader of the rows that link to it.

**Limits.** A commit settles every pair it makes or changes before it lands,
and dense overlaps are quadratic, so choose boxes and partitions that keep
them rare. A lost pair runs no callback. Add these producers when you create a
home: one that already exists without them refuses to open and is left as it
was. `Diagnostics::pair_stats::<FindNear>()` counts work over every owner's
rows and is for the operator only. `Receipt::derived()` leaves that work out,
and a commit that lands near another at the same time settles again without
running its action again.

**Inspecting one commit.** Before the edit, get an operator feed from
`OpsHome::new(&home).diagnostics().subscribe_transactions()?`. Capture
the receipt with `session.observe_publication(...)`, then call
`feed.poll()?` and match the event to the receipt by commit ID. The
event's optional `work` holds a `CommitWork` for the sealed submission.
Inspect `authored_writes`, `producers_run` by name, `executions()`,
`derived_rows_changed`, `rows_read`, `spatial_probes`, `pair_checks` and
`global_scans`. For a local edit, assert `work.global_scans == 0`.
A missed event or missing report means work is unknown. Keep the report
out of session responses because it includes hidden rows and producers.

## 8. Branch, explore, merge

A generic helper that changes branches, replays commits, casts approvals,
or administers a home needs `P: WorthProgram` on its `Session<P>` or
`Home<P>`. Both `worth_query_decl` and `worth_query_host` export the trait.
For example, `session.branches().lookup(name)` needs no program bound, while
`session.branches().create(name)` does. The caller still needs the usual
branch rights at runtime.

### Release a reviewed merge with a declared action

1. Open a ref transaction on the durable target. Add the pin and conditional
   tag with `RefOrigin::LandedCommit`. Explicitly protect the source, preserving
   its policy and existing restrictions. Preview the merge and resolve each
   conflict. Refresh after choosing until the review shows a settled plan.
   Use exact heads and omit the proof during planning.
2. Display `review.chosen(conflict)?` for each conflict, including derived
   resolutions. Use `review.unresolved()?` for the remaining list. A stale
   review returns an error. Bind the installed action with
   `let plan = review.with_ticket(ticket).land_with(input)?;`. The action
   sees the merged values. The 32-byte ticket defaults to the review digest.
   Save the ticket and `plan.digest()` before publication.
3. Each reviewer calls `session.inspect_signed_merge` and votes with
   `session.branches().approve(plan.proposal())`. Consult
   `session.branches().approval_readiness(plan.proposal())` for the native tally. A gate requiring the approved
   subject remains unknown until joint admission. A standalone approved
   action still needs direct-write permission and cannot attest a merge.
4. Obtain any required fresh proof for `plan.proposal().intent()`, covering
   both the branch and the action subject. The original publisher calls
   `session.prepare_signed_merge`. Inspect the settled rows. Drop a staged result
   to cancel, or pass it once to `session.publish_signed_merge`. Only a committed
   merge records sign-off. Even a fast-forwardable change has two parents.
5. After a lost reply reopen authoritatively and use
   `session.signed_merge_status(ticket, digest)`. Navigate to `Published(receipt)`
   by `receipt.commit`. `InFlight`, `Withheld` and `Indeterminate` leave the
   outcome unresolved. `Conflict` means the ticket has another binding.
   `Unused` gives no reservation. A stale review needs a new plan and votes.


```rust
let main = session.current_branch()?;
let explore = session.branches().create("explore/agent-1")?;   // O(1), inherits grants
session.branches().switch(explore)?;
session.act(SetTaskCost { task, cost: 400 })?;

session.branches().switch(main)?;
let review = session.branches().review(ReviewTarget::Merge(explore))?;
assert!(review.conflicts().is_empty());
match review.commit(None, None)? {
    LandingOutcome::Landed { receipt } => show_receipt(receipt),
    LandingOutcome::NotReady { review, reopened } => show_review(review, reopened),
}
```

For an atomic cutover, use the following in place of the final merge above.
The session must hold fork and commit rights on the target and
`Protect` on the source, in addition to the ordinary merge rights.

```rust
use worth_query_decl::BranchProtection;
use worth_query_ops::RefOrigin;

let cutover = session.branches().ref_transaction()?
    .pin("release/v1", RefOrigin::LandedCommit)
    .tag(7, None, RefOrigin::LandedCommit)
    .protect(explore, BranchProtection::open().forbid_direct_writes());
let review = cutover.review(explore)?;
let receipt = cutover.land(review, None)?;
```

The pin is immutable and takes the program's rules for its name. The tag
belongs to the target branch. Pass `None` for an empty slot or `Some(old)`
to compare and move it. A stale comparison, taken name, conflict or denied
operation leaves every ref unchanged. The receipt identifies one WAL frame.
`LandedCommit` selects the result of the merge, including a fast-forward or
an already current target. `BranchHead` selects the head before the merge.
For a publication without a merge use `BranchHead` and finish with
`.publish(None)?`. All edits use the authority in force before the publication.
A tag on the opening head also needs direct-write permission.

When the decision to publish rests on a record, such as a policy or a
waiver, state the stamp you checked:

```rust
let checked = session.pin()?.stamp(waiver)?;
// ... verify the waiver ...
let refs = session.branches().ref_transaction()?
    .pin("release/v1", RefOrigin::LandedCommit)
    .expect_stamp(waiver, checked);
```

The fence compares it with the target's record as you observe it, before the
landing. A record written, deleted or created since refuses the merge and
every edit with `REL_EXPECTATION_FAILED`. `None` expects an absent record; one
hidden from you answers the same. The approval digest binds each stamp, so a
reviewer and the lander must state the same ones. A preview does not judge them.

To keep votes across unrelated target commits, bind the release terms before
previewing. Here `team` is the additional group principal and `issuer` is the
issuer trusted by `HomeConfig::fresh_auth`. The application supplies verified
authentication evidence to that issuer.

```rust
use std::num::NonZeroU8;
use worth_query_decl::{BranchProtection, RuleId};
use worth_query_host::{BranchId, BranchIntent, ExtraClauses, GrantTarget};
use worth_query_ops::RefOrigin;

let mut extra = ExtraClauses::default().group(RuleId::new(73), team, NonZeroU8::MIN, true);
extra.require_fresh_auth = true;
let intent = BranchIntent { source_pinned: true, extra, payload: None };
fn release<P: worth_query_decl::WorthProgram>(branches: worth_query_host::SessionBranches<'_, P>, explore: BranchId)
    -> Result<worth_query_host::RefTransaction<'_, P>, worth_query_host::Error> {
    Ok::<_, worth_query_host::Error>(branches.ref_transaction()?
        .pin("release/v2", RefOrigin::LandedCommit)
        .tag(8, None, RefOrigin::LandedCommit)
        .protect(explore, BranchProtection::open().forbid_delete()))
}
let review = release(session.branches().governed(intent.clone(), None), explore)?
    .review(explore)?;
let proposal = review.proposal()?;
reviewer.branches().approve(proposal)?;
team_member.branches().approve(proposal)?;
let proof = issuer.issue(&evidence, session.principal(), proposal.intent(),
                         [GrantTarget::Branch(main)])?;
let receipt = release(session.branches().governed(intent, Some(&proof)), explore)?
    .land(review, None)?;
```

The ref transaction checks both reviewed heads. If the target advances, refresh
the review before submitting. Check that the digest still matches the approved
proposal and inspect any reopened questions before proceeding.

Each extra clause joins the installed policy. A changed source, new conflict,
changed contribution or revoked grant can invalidate a previously ready
release. The default `ExactHeads` also invalidates on every target advance.
Use `preview_publication` and `publish(Some(proposal.digest()))` for a reviewed
publication at the current head. For a typed branch action, call
`session.plan_branch_action(explore, anchor, input, &intent)` (via `worth_query_ops::OpsSessionExt`) and
`session.execute(&plan, None)`. The anchor selects the declared ability. Author separation
covers the entire source contribution, including replay origins. A branch
vote returns `Recorded` and each rule assesses it at the current fence.

- **Forks.** `branches().fork(name, DurabilityPolicy::MemoryOnly,
  ForkGrantCeiling::..)` makes a speculative fork. Effectful actions are
  refused there (`HOST_SPECULATIVE_EFFECT`), so exploring cannot reach the
  outside world. A clean `Home::close` discards every memory-only branch whose
  protection does not forbid deleting it, with its name and any history line
  or bookmark it is, so each name is free again; a protected one is kept.
- **Sealed releases.** `branches().create_withholding("release/1.0",
  Rights::of(&[Ability::Protect, Ability::Fork]))` (via `worth_query_ops::OpsSessionBranchesExt`) forks durably, every
  copied grant without the rights withheld. The name, the protection its
  `WorthBranch` rule declares and the narrowed grants land in one commit,
  so even the steward who created it cannot `protect` it open or fork it
  through a copied grant, while `Enter`, `Merge` and the rest stay.
- **Tags.** With `worth_query_ops::OpsSessionBranchesExt` in scope, read a branch-local `u32` slot with `branches().tag(branch, slot)`.
  Pass `TagChange::Create(commit)`, `Move { expected, to }` or
  `Delete { expected }` to `branches().change_tag(branch, slot, change)`.
  Reads require entry. Changes also require direct commit authority.
- **Approvals.** Merges, actions and ref publications can require approval. A branch policy that asks for votes
  must also declare `forbid_direct_writes` or the program is refused. That
  closes direct commits, cherry-picks, reverts, reapplied merges, gesture
  adoption, undo and redo. Protecting a branch under such a policy without
  it is refused with `REL_APPROVALS_BYPASSED` (`err.code() == "REL_APPROVALS_BYPASSED"`), and a branch recorded open
  before the policy asked for approvals is treated as closed.
  Re-read after `REL_TAG_MOVED`.
- **Divergence.** `branches().divergence(other)` returns the merge bases and
  how many commits the current branch is `ahead` of `other` and `behind` it.
- **Gestures.** `session.begin_gesture()?` opens a temporary session for
  isolated edits you `adopt(None)` as one undo step, or `cancel()`.
  Use `adopt(Some("Move bolt"))` to label that step in
  `session.history().commit_log(None, limit)?`. Every branch reader sees the
  summary, even when the edited rows are hidden.
  Ticks write no WAL and copy no environment.
  Dropping the gesture discards it. Only adoption can be durable.
- **Review and inspection.** `world.diff(&before)?` returns disclosed `rows`
  and `edges`. Row updates retain field identities and both class owners.
  Use `review.with_sides(index, |target, source, base| ...)` with an index below
  `review.base_count()` to inspect the exact review inputs. A disputed
  cherry-pick accepts side choices before publication. Use
  `session.branches().discard_merge_review(source)?` to drop a saved draft.
  Approval `verdict()` is `Pass`, `Fail` or `Unknown`. Only `Pass` is ready.
  Inspect `rules()` and `gates()` for disclosed progress. Owners can call
  `home.govern_read(|g| g.has_role(who, &role))` to check enrollment.
- **Undo and history.** Take `let shown = session.durable_shown()?`
  and show `shown.pin().commit_log(None, limit)?`. Pass
  `let seen = shown.head().position()` to `session.history().undo(seen)?`
  or `session.history().redo(seen)?`.
  When `redo` returns `HistoryStep::ChoiceRequired(lines)`, pass a chosen line
  to `session.history().redo_line(seen, line)?`. A
  `Selected` step publishes nothing. A `Moved` step has landed even if
  `selected` is false. Keep its head for the next decision. After another write, refresh the observed head. Refresh stale observations on `HeadMoved`.
  See [history movements](primitives.md#history-movements). A bookmark's branch,
  `Bookmark::pin()`, is fixed: you can read it and fork from it, but a commit,
  merge, undo, gesture, bookmark or delete there refuses with `REL_BRANCH_PINNED`.
  `session.history().bookmark(BookmarkOp::Goto(name))` starts a new line from it,
  and `BookmarkOp::Remove(name)` deletes it.
  Taking, returning to or removing a bookmark needs commit access on the line
  it was taken on, held until the change lands.
  `OpsSessionBranchesExt::reapply_undone_merge` reapplies a merge
  retained in the current branch's history or at its redo tip.
- **Review.** A unified `ConflictReview` owns its decisions for merges,
  reverts and cherry-picks (`ReviewTarget::{Merge, Revert, CherryPick}`). Clone an
  individual `Conflict` before mutating the review. Every `Conflict` carries a
  `ConflictSeal` bound to the review that issued it.

  ```rust
  let mut review = branches.review(ReviewTarget::Merge(source))?;
  for conflict in review.conflicts().to_vec() {
      if conflict.matches_field(Account::CREDIT_LIMIT) == Some(account) {
          review.resolve(&conflict, Side::Source)?;
      }
  }
  let shown = review.with_candidate(|p| p.view(account))?;
  ```

  Call `review.resolve(&conflict, resolution)?` for every conflict variant
  (`Conflict::{Field, Relation, Unique, Name, Delete, Policy}`), passing `Side::Source`/`Side::Target` or a `Resolution`.
  Inspection returns owned data without publication.
  Use `ReadHead` (`name_of`, `resolve_name`, `resolve_side`) and `worth_query_ops::OpsReadExt` (`neighbors_many`, `neighbors_in_many`, `partition`, `diff_from`, `edge_diff_from`, `lineage_of`, `verify_name`) on that candidate.
  Call `p.with_job(|job| job.ask::<W>(&question))` (via `worth_query_ops::OpsPreviewExt`). Nested recipes see the same settled
  rows, edges and required outputs. A reading answers from the reader's
  committed durable memo while the candidate leaves everything that memo
  rests on alone. Entries that are only resident are bypassed. Otherwise it
  runs on the candidate. A preview never writes a memo.
  Hidden disputes keep the target during inspection and may prevent landing.
  The proposal, digest and readiness describe the last preview.
  Call `let reopened = review.refresh()?;` after editing to update
  them before requesting votes. Inspection and landing (`review.commit(approval, proof)`) use the current choices.
- **Producer disputes.** A required producer can call
  `reads.dispute_precedence::<Precedes>(a, b)?` and return its ordinary
  ambiguous answer. Both rows must be authored, readable by the producer
  and in its disclosure class. Declare `Precedes` as a directed relation
  from that row type to itself, with no independent edge row. WORTH
  reviews a pair only when neither input's settled answer reported it.
  One row exclusive to a head is enough to assign the pair if the other
  row is shared or exclusive to the opposite head. For example, an edit
  to a shared rule on the target can conflict with a source insertion.
  When both rows stand on both heads, WORTH orders the pair by ascending
  entity ID, independent of branch order and producer argument order.

  For each disclosed `Conflict::Relation { directions: Some(dirs), .. }` in
  `review.conflicts()`, inspect its entity and `dirs`. A branch assignment
  offers `DerivedChoice::TargetBeforeSource` and `SourceBeforeTarget`.
  Shared rows offer `DerivedChoice::FirstBeforeSecond` and `SecondBeforeFirst`.
  Use `conflict.alternative::<Precedes>(direction)` to see the exact edge
  and `review.resolve(&conflict, direction)?` to choose
  it. `Side::Target` and `Side::Source` select branch directions only.
  `review.chosen(&conflict)?` returns an `Option<Resolution>`.

  The undecided candidate remains readable with `with_candidate`. A pair exclusive
  to one head has no directions. Hidden pairs leave the disclosed preview
  unchanged. Any outstanding new dispute blocks publication. An unassignable
  or undisclosed pair returns `ReleaseUnavailable` at publication.
  The approval digest and saved draft bind the endpoint order and direction.
  WORTH checks the producer's alternatives again, admits the edge as an
  authored write and settles the result in the merge commit.
- **Save partial choices.** Call
  `let saved = branches.save_merge_review_choices(&review)?;` after making
  at least one decision. Saving replaces the draft without moving a head.
  After reopening, use the same target and original intent, then call
  `branches.resume_merge_review(source)?`. A matching draft gives
  `Some(review)`. Both operations issue a whole review with new handles
  for answered and outstanding questions. Inspect recorded decisions for
  any conflict variant with `review.chosen(&conflict)?`.
  Refresh after choosing to expose dependent questions. The next review
  keeps previously answered prerequisites and lists outstanding conflicts.
  Both branches require `Enter` and `Read`, and the target also requires
  `Merge` or `Approve`. Changed heads return `MergePlanChanged`. Missing
  and withheld drafts both return `None`. Start a new review in either case. Use
  `branches.discard_merge_review(source)?` to delete your own draft.
  Landing clears all reviewers' drafts for that branch pair atomically.
- **Carry choices after repair.** Use
  `let reopened = review.refresh()?;` to rebuild on the
  current heads in place. A changed subject, side, target or common frontier reopens
  the question. A withheld question yields neither a choice nor a handle.
  Answer the returned handles on `review`. Lifecycle bundles reopen together.
  Producer decisions require the same subject directory, direction basis
  and endpoint bundles on both heads. For a repair on a different source,
  open a review of the fork and call `let reopened = current.carry_merge(&earlier)?;`
  (via `OpsConflictReviewExt`).
  The fork must include the reviewed source head, and the reader needs
  current history access on the target and both sources. Carry preserves
  the receiver's prerequisites and leaves saved drafts alone.
- **Protected targets.** On a target with `require_distinct_approver`, the
  approver's own session mints an `Approval` with
  `branches().approve(review.proposal()?)`. A holder of `Approve` without
  `Merge` may `review` the plan it approves. `ApprovalDigest` prints
  as 64 hex digits and parses back with `str::parse`. `from_bytes` and
  `as_bytes` give the raw 32 bytes.
  `BranchProtection::without(ProtectionRule::..)` lifts one rule and keeps
  the rest.
- **Readiness.** `review.readiness()?.details()` (via `OpsReadinessExt`) lists,
  for each approval rule, the
  approvers it counts and each approval it discards, with an
  `ApprovalDiscard` reason: `PlanChanged`, `Lander`, `Inactive`, `OutOfReach`,
  `LacksAbility`, `AuthorCannotApprove` or `AuthorsUnknown`. Approvers are shown as a
  sensitive field is: a requester without `Read` and `ReadSensitive` on the
  target sees only its own discarded approval, never another's.
  `branches().readiness_for(&review, lander)` (via `worth_query_ops::OpsSessionBranchesExt`) asks the same for
  another lander. It needs `ReadSensitive` to see that lander.
  `review.readiness()?.details().independent_publisher` certifies separation from
  every source author, including linked accounts. Hidden contributor
  identities, unknown authors, replays and multi-parent contributions
  prevent certification. This verdict alone grants no permission to land.
- **Landing.** `review.commit(approval, proof)?` consumes the review.
  `LandingOutcome::Landed { receipt }` describes the published commit.
  A moved head, unresolved question, failing gate or missing quorum can
  return `LandingOutcome::NotReady { review, reopened }` without publishing.
  Inspect the returned review before resubmitting, even if every choice
  carried forward. Authority and publication errors can still refuse a merge.
- **Reviewed cherry-pick.** When a check depends on the combined state,
  use `let review = session.branches().review(ReviewTarget::CherryPick(selected))?;`.
  This settles the selected commit's first-parent delta in memory. It
  requires full disclosure of both the target and source histories.
  A conflict refuses the pick. Call
  `let clear = review.with_candidate(|head| check_clearance(head))?;`
  to run queries and producers on the candidate. Drop `review` to cancel.
  If the check passes, call `review.commit(None, None)?`.
  The writer checks both references and their protection. Any target
  movement, even a change to another row, returns `REL_HEAD_MOVED` (`err.head_moved_branch()`).
  Start a fresh review and repeat the check. Calling `cherry_pick(selected)`
  would compute an independent candidate.
  The pick is a direct write. On an approval-protected target, inspect
  and land on a writable branch, then use the normal approved merge.
- **Reviewed revert.** Use `let mut review = session.branches().review(ReviewTarget::Revert(selected))?;` for
  an entry in this branch's history. The review requires full disclosure.
  `OpsConflictReviewExt::inspect_revert_sides` lends **current**, **selected** and **before** (first parent)
  in that order. Resolve each offered `Conflict` with `review.resolve(&conflict, Side::Target)?` (keep current)
  or `Side::Source` (restore before).
  Once resolved, call `review.with_candidate(|head| ...)` to inspect and `review.commit(None, None)?`
  to publish, or drop `review` to cancel. Inspection never
  creates a branch or publishes a change.
  Shared writable and delete-protected branches allow direct revert subject
  to grants and gates. A direct-write ban or approval requirement permits
  inspection but blocks landing with `DirectWriteForbidden`. Review again
  on an authorized work branch and merge through normal approvals.
  On stale input, start a new review. An unchanged receipt has zero LSN.
  After an unknown outcome, reopen history and compare the parent, origin,
  actor and actual result before deciding what happened. The origin alone
  cannot identify the request. Never retry an uncertain submission automatically.
- **Other moves.** `cherry_pick(commit)` and `revert_commit(commit)` run
  through the same fence and the same invariants.
- **Gates.** A policy's `#[worth_query_decl::gate]` checks decide movements of the branch's
  ref, undo and redo included. The audit-only commit for break-glass
  elevation is exempt. A responder can still obtain a temporary bypass
  when a gate refuses. The repair itself runs the gates and records any
  bypass it uses. A gate with `scope = changed` (or a custom scope selector
  taking `&Landing` and returning `Scope::changed()`) sees only the rows the
  movement changes, each readable as it stood before with `row.before()?`
  (`None` for a row it creates).
  A row the movement deletes is there too: `row.exists()` is `false`, and
  `row.get` refuses it, so a gate that never asks refuses deletions. Over
  `Scope::partition(p)`, a row brought into `p` from another partition
  reads as created: a partition gate judges only its partition.
  `landing.movement` is a `RefMove`: `Commit`, `Merge`, `FastForward`,
  `Rewind` (undo or redo) or `Revert`, so a gate may let a revert take back
  what it refuses a commit. `landing.actor` is the `Principal` moving the
  ref; compare it with a `Principal` field of the row (`submitted_by:
  Principal`, set from `Principal::new(session.principal())`) to say "the
  submitter does not approve". An invariant's rows have no prior state.
  `landing.edits.iter()` gives each `PublicationEdit` a ref transaction
  publishes in the same frame, so a release gate can refuse a merge without
  its pin, tag or freeze. Other movements publish none.
- **Expiring records.** `landing.now` is a `Timestamp` from the same trusted
  clock as `Home::clock()`. For an exclusive deadline, refuse when
  `landing.now >= row.get(Waiver::EXPIRES)?`. Choose a scope that includes
  the waiver even when the movement edits only another row. A preview can
  pass and later expire. Publication checks again if time advanced, with
  the same timestamp for scope, enforcement and any disclosed explanation.
  With an OS clock, expect this second check on most publications. A
  table-scoped gate scans the table again while the writer holds the lock.
- **Gates across owners.** To judge a row by rows other owners hold, list
  paths in the gate's `follows(..)`, as an invariant does, and read
  `row.projected(PATH)?`. Each reached row shows its id and its
  `#[worth(public_projection)]` fields; reading any other does not compile.
  The gated row or the reached row holds every link of the path. With `Scope::changed()` a movement that changes a
  reached row or a link to it hands the gate each gated row behind it, so
  the library's edit is refused as the design's would be. A summary a
  required producer emits is settled before the gate reads it. A merge
  preview reports such a gate `Unknown`. `row.before()?` holds the gated
  row's own former values and refuses `projected`. A gated row whose path
  enters more than `MAX_FOLLOW_NODES` rows refuses the movement: with
  `FollowBudget` when the mover may read that row, and otherwise with the
  denial any hidden row gives.

  ```rust
  const STATE: FollowPath<Occurrence, SolidState> =
      FollowPath::targets::<Instantiates>().then_sources::<StateOf>();

  #[worth_query_decl::gate(
      name = "fleet.released_are_ready",
      on = Occurrence,
      scope = changed,
      reasons("unready"),
      follows(path = STATE),
      as = ReleasedAreReady,
  )]
  pub fn released_are_ready(
      _landing: &Landing,
      rows: ScopeRows<'_, Occurrence>,
  ) -> Result<(), Violation> {
      for row in rows.iter().filter(|row| row.exists()) {
          let mut ready = !row.get(Occurrence::RELEASED)?;
          for state in row.projected(STATE)?.iter() {
              ready |= state.get(SolidState::READY)?;
          }
          if !ready {
              return Err(Violation::with_subject("unready", row.id()));
          }
      }
      Ok(())
  }
  ```
- **Public gate reasons.** On `#[worth_query_decl::gate(...)]`, declare
  `reasons("reopen", "delete")`.
  A check can return
  `Err(Violation::new("approved document").with_reason("reopen"))`.
  To identify a failing part, declare `"incomplete"` and return
  `Err(Violation::with_subject("incomplete", part_ref))`. Write a pure
  check and take the first failure in the supplied entity id order.
  Enforcement sees every row. On refusal the check can run again over
  disclosed rows to select the public explanation. Only a nonempty listed
  tag and a subject in those rows can reach `ErrorSpec::gate_reason` and
  `ErrorSpec::gate_subject`. HTTP uses `gate_reason` and `gate_subject`,
  with the usual URL-safe base64 entity id. An untagged refusal reaches
  HTTP as `404 NOT_AVAILABLE`. Hidden-only failures give the ordinary read
  denial in process and over HTTP, without a gate id, reason or subject.
  Pick tags that every caller may see. Never select distinct tags based
  on a hidden value, identity or row's existence.

### Run a job on a feature branch

The Home owner calls `OpsHome::new(&home).fork_feature(&session, "design")?` and
`session.branches().switch(branch)?` before the action that asks and dispatches.
The source must permit the fork and already support dispatch. Give this
authority only to a branch trusted with external effects and shared keyed
records. Ordinary forks remain previews. Job identity binds the branch, kind and asking row.
Keep the ID returned by `dispatch`. Asking again creates a fresh row and a
fresh ID even when the question reads the same. After a lost reply, recover
the ID from the answer row with `jobs.issued::<Solve>(&viewer, row)?`. Use
`jobs.status(&viewer, job)?` and `jobs.watch(job, &viewer,
wake)?` as the requester with current read and entry rights on the origin.
Other viewers receive `UnknownJob` for either operation.

The worker's agent needs `Enter` and `Read` on that branch for the job's
purpose. The signed lease exposes `origin()`. Direct admission writes
the rows and job record atomically there under the agent's own rights.
Forward commits, fast-forwards and undo of unrelated edits preserve work.
Undo of an unsent dispatch cancels that effect. Redo can reinstate it.
Home refuses to undo a dispatch that may already have been sent.
Deletion or lost access fences admission. After recovery the worker needs
a new lease. A replacement branch with the same name has a new identity.

When `MAIN` already forbids direct writes, fork a feature first. Dispatch
there, complete into an intake and land it on that feature. Then review
and merge the feature into `MAIN` under its existing protection.

### Ask a worker a question

A job supplies the value of one answer row and writes nothing else. Mark
the value `#[worth(answer = job)]`. The producer's output is everything the
worker is told, including any `BlobField` it holds:

```rust,ignore
#[derive(WorthEntity)]
#[worth(name = "desk.rendering", answers = Brief)]
pub struct Rendering {
    pub quote: EntityRef<Quote>,
    #[worth(evidence)] pub asked: EvidenceRef<Brief>,
    #[worth(answer = job)] pub pages: Option<u64>,
}

impl WorthJob for Render {
    const DESTINATION: u64 = 71;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = RENDER_PURPOSE;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    type Answer = Rendering;
}

let jobs = JobHost::open(home.clone(), lease_key)?;
// In an `effect = external` action that writes Rendering:
let asked = draft.request_answer::<Rendering>(quote)?;
let job = jobs.dispatch::<Render>(draft, &asked, options)?;
```

List `JobRun` among the program's records and `JobDispatch<Render>` among
its effects. Opening the job host binds its platform record grant to that open
Home and the installed `JobRun` table. Dispatch through this job host in
actions on the same Home. Declare `question = EntityRef<Quote>` on `Brief` and register
both `bind_recipe::<Brief>` and `bind_answer_check::<Rendering>` on the builder. No admission
action is declared. `Draft::answer` does not compile for a job's answer,
and no job can answer for a person.

The requester and the agent acting for the job's purpose must both see
everything the question read. `dispatch` refuses a file the agent may not
read with `Error::LeaseRefused`. Losing any other right on either side ends
the job before the worker is told anything more. Changing any of it withdraws the question, even if
you restore the original value in a later commit. Workers then receive
`JobEnded`. Undoing the edit itself restores the question. Direct
admission checks the question through publication. Landing a staged result
checks both the origin history and the resolved merge under current
authority, even after the worker lease expires.

A local worker finishes with `jobs.complete::<Render>(token, &pages)?`. If the
check refuses the value, nothing lands, the worker receives
`HOST_ANSWER_REFUSED` (`err.answer_refusal::<Render>()`) and the job ends. The requester reads the typed
reason with `jobs.refusal::<Render>(&viewer, job)?`.

For an external Rust worker, forward each `LeasedJob::frame()?` intact on a
private stdin pipe. Start the worker with the loopback custody address as
its first argument. The worker supplies only the computation.

```rust
fn main() -> Result<(), Box<dyn std::error::Error>> {
    worth_jobs::serve::<Render>(|job| Ok(render(job.question())?))
}
```

The runner renews the lease while the callback runs. Use
`job.inputs()` and `job.download(handle, offset, length)?` for files,
`job.progress(3500)?` for progress and `job.checkpoint()?` to stop long
computations on cancellation. For a family, call `job.part(key, slice)?`
for each part and return its summary. The runner packs the parts, submits
the result and checks the receipt. It retries an interrupted completion
once with identical bytes. The host reissues failed attempts under the
job's retry policy. Closing stdin drains the final assignment.

The worker receives `LeasedJob::blobs` in the order they occur in the
question. Pass one handle to
`jobs.download::<Render>(&token, handle, offset, length)?` for at most
`MAX_DOWNLOAD_BYTES` (1 MiB) and a work ledger. For HTTP, mount the same
completion routes described below and POST an encoded `JobDownload` column to
`/jobs/input` with the signed lease, input handle, byte offset and positive
length. A 200 response carries raw bytes. Resume at the first byte still
needed. A short response, including an empty response at the end, means EOF.
Use the latest lease after renewal. A handle alone grants no access.

The ledger releases the input references when the job ends. Branch history,
snapshots and other live owners can still retain those objects.

### Renew a worker lease and publish a large result

Choose `JobOptions::timeout` as the interval a worker can go silent
(up to 15 minutes). Each attempt has a separate `WorthJob::LIMITS.max_runtime`
(default 12 hours, at most 24 hours). The worker calls
`jobs.heartbeat(&token, Some(JobProgress { basis_points: 3500 }))?`
before expiry. Use `None` to leave progress unchanged. On
`Heartbeat::Renewed(signed)`, replace the lease and verify the new token.
Serialize heartbeat, upload and completion calls. The old deadline stops
working when the new one commits, even if the reply gets lost. A lost
lease recovers through expiry and reissue. `JobStatus::Running` reports
one value from 0 through 10,000, monotone within this attempt.

The trusted host passes the authenticated requester's principal to
`jobs.cancel(requester, job)?`. Only the original requester with current
branch access can cancel. A pending job ends immediately. A running job
enters `Cancelling`, refuses publication and answers the next heartbeat
with `Heartbeat::Cancelling`. Stop work and call
`jobs.acknowledge_cancel(&token)?`. If the worker disappears, the first
probe at or after expiry ends the job without another dispatch.

Give a result too large for one value an answer that comes in parts. Set
`JobLimits::family` to
`Some(FamilyLimits { max_parts: 256, max_part_bytes: 4 << 20, max_bytes: 1 << 30 })`
in `WorthJob::LIMITS`, based on `JobLimits::DEFAULT`. Only such a kind may
upload, and a kind whose answer has parts is refused with
`Error::InvalidConfig` without it, from dispatch to completion. An attempt defaults to 16 uploads, 64 MiB in total and 64 MiB each.
Override `max_staged_blobs` (up to 256), `max_staged_bytes` and
`max_upload_bytes` there. Concurrent uploads reserve these limits before
writing. The lease signs the logical ceilings. Allow for framing separately
in `max_staged_bytes`. For example, with 64 MiB uploads, 18 slots and
`(1 << 30) + 65536` wire bytes fit 256 full 4 MiB parts in groups of 15.
One pack takes one upload slot. Count the encoded column, including its
type framing, against the logical limit.

Declare `question = EntityRef<Model>` on `Grid` and register its recipe.
Declare the answer and its typed parts with `WorthEntity`.

```rust,ignore
#[derive(WorthEntity)]
#[worth(name = "solver.field", answers = Grid)]
pub struct Field {
    pub model: EntityRef<Model>,
    #[worth(evidence)] pub asked: EvidenceRef<Grid>,
    #[worth(answer = job)] pub active: Option<bool>,
}

#[derive(WorthEntity)]
#[worth(name = "solver.tile", part_of = Field, key(step, region))]
pub struct Tile {
    pub owner: EntityRef<Field>,
    pub step: u32,
    pub region: u32,
    pub nodes: u64,
    #[worth(payload)]
    pub data: Option<BlobField<StressField>>,
}

impl FamilyAnswer for Field {
    type Part = Tile;
    fn layout(cells: &Cells) -> Result<Vec<PartLayout<Tile>>, worth_query_decl::Error> {
        Ok(cells.tiles.iter().map(|t| ((t.step, t.region), (t.nodes,))).collect())
    }
}
```

`layout` derives the parts the answer must have from the question's own
output, in ascending key order. A completion with a missing, extra or
repeated part is refused whole. A scalar key can be a `u32` or `u64`. A pair
uses two `u32` fields in declaration order within `key(...)`. The parts are
written with the answer, by the platform. No action declares them.
The `bind_answer_check` callback can inspect them while they are still in custody
through `parts.entries()` and `parts.open(key, work)?`.

Workers call `Parts::<Field>::pack(&[((step, region), payload)])?` for
each sorted group of up to 256 entries. Upload each pack with
`let (handle, charges) = jobs.upload::<Solve>(&token, &pack)?;` or through
the blob route, and include every returned handle once. Finish locally with
`jobs.complete_with::<Solve>(token, &active, Parts::new(handles))?`.
For remote workers use `Parts::<Field>::new(handles).encode(&active)?`
as the completion output and mount
`jobs.completions().family::<Solve>()?.mount(&mut router)?`.

Before dispatch, check the **origin branch** for each staged workload.
When `require_quorum` is set, its protection must require a distinct approver
or have an approval policy. For example, extend the current protection
with `g.protect(origin, g.protection(origin)?.require_distinct_approver())?`.
Admission checks this again at completion. A missing protection can surface
as HTTP 503. Inspect the origin policy on the host and keep worker errors coarse.

`JobHost::serve` pushes the signed assignment to your delivery callback.
Queue it promptly. The worker posts to `/jobs/input` for each input,
renews at `/jobs/heartbeat`, posts packs to `/jobs/blob`, then sends the
encoded result to `/jobs/complete`. Use `worth_query_host::RawBytes`
for the owned wire buffer and `worth_query_decl::InlineBytes<N>` for a
bounded field in the schema.

Import `worth_jobs::ReadPin` on a pin or shown review. Use
`pin.parts::<Tile>(owner, (step, 0)..=(step, u32::MAX))?` for metadata
and `pin.part::<Tile>(owner, (step, region))?` to decode one payload.
Call `require_family(&pin, owner)?` before relying on the entire result.
`pin.manifest(owner)?` lists every coordinate, digest and length without
opening a payload. The parts stand and retire with their answer. Those of
a retired answer stay readable through `historical_part::<Tile>`. An
action that writes `Tile` can call `release_parts(&jobs, draft, owner, &keys)?` in sorted key order to clear them.
The directory retains their identities. Earlier pins and retained history
continue to hold the corresponding bytes.

For ordinary jobs mount `jobs.completions().kind::<Render>()?.mount(&mut router)?`.
Before starting the server, set `HttpLimits::max_body_bytes` to at least
`router.required_body_bytes()`. Startup rejects smaller budgets. This
includes 8194 bytes of framing for the largest upload and a separate
allowance for the lease and column framing on completions.
POST binary data to `/jobs/blob` with a
two-byte big-endian lease length followed by the signed lease and raw
payload. Decode the response as a `JobBlob` column. POST a `JobHeartbeat`
column to `/jobs/heartbeat`. A successful reply carries the raw replacement
lease or an empty body to request a stop. Set `acknowledge_cancel` on the
final heartbeat after stopping. The acknowledgement also returns an empty
success. Local admission and `/jobs/complete` both accept up to 1 MiB of
encoded output. Set `JobLimits::max_completion_bytes` for a smaller limit.

### Quarantine AI and bulk intake on staging branches

Declare `AdmissionMode::StagingBranch` to keep a job result on a separate
intake until reviewed. The job targets the issuing branch. A staged webhook
targets `MAIN`, and its admission action declares `basis = reviewed`. The following example reviews a job issued on `MAIN`.

```rust
use worth_jobs::{AdmissionMode, StagingPolicy, WorthJob};

pub const AI_QUOTES: StagingPolicy = StagingPolicy {
    branch_prefix: "intake/ai-quote",
    max_open_branches: 8,
    require_quorum: true,
};

impl WorthJob for ExtractQuote {
    const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch(AI_QUOTES);
    // DESTINATION, OPERATION, PURPOSE and Answer as for any job
}

// Give the agent `Enter` and `Read` on `MAIN` and nothing more there;
// its row rights come from scope or entity grants as usual.
OpsHome::new(&home).governance().protect(MAIN, BranchProtection::open().require_distinct_approver())?;

let admitted = jobs.complete::<ExtractQuote>(token, &quote)?;
let intake = admitted.intake.expect("a staged result names its intake");

// Review and land: another principal approves, the lead merges.
let review = jobs.intakes().preview_land(&lead, intake)?;
let approval = rev.branches().approve(review.proposal()?)?;
jobs.intakes().land(AI_QUOTES, &lead, review, Some(&approval))?;
// Or throw it away: nothing of it reaches MAIN.
jobs.intakes().reject(AI_QUOTES, &lead, other_intake)?;
```

- **One intake per result.** A job's intake is named for its job,
  attempt and result digest (`<prefix>/<job>-a<attempt>-<digest>`), and a
  webhook's for its inbox key (`<prefix>/<key>`). A worker's retry finds
  the same intake, and no other attempt or result ever does. Intakes are
  listed by `<prefix>/`, so give distinct policies in one home prefixes
  that do not nest.
- **Two commits.** An intake may change no home record, so admission takes
  two commits. The first runs on the intake, as the agent or integration
  principal, only at the intake's fork head. It requires every fence a
  direct admission does: the lease, the live attempt, the original
  dispatch (`OpsDraftExt::require_current_effect`), a named delegation, and the
  agent's grant on the intake. It then writes the answer there. The
  second records job state through home governance. Webhooks use the
  ingress action on `MAIN`. Each requires those fences again with
  the agent active, then ends the job `JobStatus::Quarantined { attempt,
  branch }`, or the inbox entry `InboxStatus::Quarantined { branch_id }`
  with its subject's cursor advanced. If either commit is refused, the
  intake is deleted, so no intake is ever orphaned. A crash between the
  commits leaves the intake ahead of its fork, and the retry goes straight
  to the second commit: the result is written once. Once the second commit
  lands, the agent's grant on the intake is revoked, so what is reviewed is
  what lands. The job's other intakes are retired.
- **Recovery.** A crash between an attempt's fork and its record leaves an
  intake no record names. The next attempt retires older attempts'
  intakes before it forks, so an orphan never holds a slot against it.
  When the ledger closes an attempt or ends the job, every intake that
  can no longer be recorded is retired. Each retirement also revokes
  the agent's grant on the recorded intake again, as does the next
  admission or reconciliation of a quarantined webhook delivery, so a
  crash after the record never leaves the agent able to commit there.
- **Backpressure.** At most `max_open_branches` intakes of a policy are
  open at once. A job result past the cap is refused with
  `Error::StagingFull` and its job keeps running, so the worker retries it
  on its lease. A webhook delivery past the cap stays `Accepted` until a
  landing or rejection frees a slot.
- **Quarantine fence.** A staged kind is refused with
  `Error::StagingOverPrivileged` when its agent holds, through its own
  grant or a group's, any of `Commit`, `Write`, `Merge`, `Approve`,
  `Protect` or `BreakGlass` on the target. Each intake grants the agent only
  `Enter` and `Commit`, and copies no lifecycle right from the target.
- **Quorum.** `require_quorum: true` needs the target protected with
  `require_distinct_approver()` or a registered policy with an `Always`
  rule that cannot be bypassed and requires a vote from someone other
  than the lander. Otherwise the kind is refused with `Error::InvalidConfig`.
  `Intakes::land` then refuses with
  `Error::QuorumRequired` unless a principal other than the lander approved
  the plan. The target's protection decides the merge at its fence either way.
  `land` refuses an intake its record does not name with
  `Error::UnknownIntake`, and atomically merges and closes the intake branch
  in one `RefTransaction` (`close_merged_source`), transitioning the job to
  `JobStatus::IntakeSettled { disposition: IntakeDisposition::Landed { .. }, .. }`
  (or `Rejected` via `reject`) while retaining `intake_id` for idempotent
  worker retries. Preview an intake merge with `Intakes::preview_land` so
  reviewer approval digests bind the atomic close.
- **Protected job targets.** Dispatch remains subject to the issuing
  action's normal authorization. Even if direct writes are forbidden at
  delivery or completion, job bookkeeping moves no target head.
  `JobAdmission.intake` and `JobStatus::Quarantined` identify the branch
  to review. Stand on the recorded origin for both review and landing.
  `Intakes::land` uses the existing merge checks and preserves the intake
  on refusal. A signed-merge policy still requires its normal signed
  review flow. Webhook ingress still needs direct writes on `MAIN`.
- **Conflicts and undo.** An intake is a fork of the target. `preview_land`
  shows field conflicts with edits made on the target since the fork, and
  `land` consumes the lead’s own review. An undo on the target rewinds its ref,
  so an intake forked before the undo carries the undone rows back as its
  own. Its review shows them, so read the review before approving.
- **Replies & outbound signing.** A quarantined or direct webhook reply
  immediately confirms the outbound effect it answers via
  `OpsHome::confirm_effect` right after its admission commit (leaving
  probes for crash recovery). Connectors sign hybrid webhook requests with the
  public `worth_jobs::sign_webhook_request` helper.

## 9. Effects and schedules

For a local process, declare a typed message with `#[derive(WorthEffect)]`,
list it in the program's `declare: [..]`, and send it from an
`effect = external` action with `draft.send(&DispatchPo { order: 42 })?`.
Include a business identifier in the payload. Identical payloads at the
same destination and operation share a provider key within a Home.

```rust
use worth_query_decl::{WorthBinaryValue, WorthEffect};
use worth_query_ops::HomeWorkerBuilder;

#[derive(WorthBinaryValue, WorthEffect)]
#[worth(name = "orders.dispatch", destination = 7, operation = 1)]
struct DispatchPo { order: u64 }
// worth_program! { pub struct Orders; … declare: [DispatchPo, …], … }

let worker = HomeWorkerBuilder::new(&home)
    .on_effect::<DispatchPo>(|send, po| provider_send(send, po))
    .on_reconcile::<DispatchPo>(|probe, po| provider_status(probe, po))
    .on_schedule::<ExpireQuotes>()
    .on_error(|err| eprintln!("{err}"))
    .spawn()?;
```

The handlers return `DriverOutcome`, `ReconcileOutcome` and
`Result<(), Error>`, respectively. The worker drives schedules on
`MAIN` and reads the original message from `probe.intent()` for status
questions. A worker with only schedule handlers leaves pending effects
untouched. Registering either typed handler reserves both dispatch and
reconciliation for inline messages on that route. Use `.fallback(&driver)`
for unregistered routes and blob payloads.
A borrowed driver must live for the whole worker lifetime, including a
`'static` lifetime for a spawned thread. Missing handlers and malformed
typed payloads report an error and leave the operation uncertain.

Use `.build()?` for manual control. Call `step()?` for one turn or
`drain_due()?` to reach the next future deadline, then check `next_wake()`.
Use `send.origin()` and `probe.origin()` to identify the branch that emitted
the effect during dispatch and reconciliation.

The spawned thread wakes on publication and deadlines. Call `worker.wake()`
after advancing a manual clock. Use `worker.is_running()` to check whether
the thread is still alive. Give provider I/O a timeout because both
`worker.stop()?` and dropping the handle wait for the current operation.
Stop the worker before closing the Home. One worker at a time can supply
additional schedule handlers. Its registrations expire when it stops.

For process-local deduplicated fetches (such as OIDC key refresh), use
`worth_http::SingleFlight` (configured with `FlightPolicy`, `RetryPolicy`,
`RetryLimit`, and `Backoff`, re-exported from both `worth_http` and `worth_sso`).
Use the durable `OpsHome` effect ledger below for provider operations that must
survive restart.

- **Sending.** An `effect = external` action calls `draft.send(&msg)` for typed declared effects.
  The effect becomes a pending row of the home effect ledger in the same
  commit, and is dispatched only once that commit is durable.
- **Driving delivery.** Implement `worth_query_ops::EffectDriver` and call
  `OpsHome::new(&home).drive_effects(&driver, 8)?` from a trusted worker. Eight
  is the total turn budget across sends and probes. Use `next_due()?`
  and the Home's due-work notification to wake the worker. Register the
  driver with `WorthNetDaemon::set_effect_driver` when serving over Net.
  Keep keys, provider evidence and diagnostics off session projections.
  The first claim binds the provider key to one ledger row. Duplicate
  requests wait while that row owns the operation. If the provider closes
  every attempt without execution and the origin withdraws the request,
  a standing duplicate can take over after the retry deadline only if
  the owner had send budget left. It starts above the closed generation
  and uses its own send budget. Undo preserves an exhausted dead letter.
  Use a distinct operation for each new business decision.
- **Sending once.** Authenticate the destination, stable key and
  `send.attempt().generation()` together on the provider channel. Start
  work once inside `dispatch`. Poll with a bounded timeout and call
  `send.renew()` between polls. If renewal fails, stop and return
  `DriverOutcome::Uncertain`. Use that outcome for timeouts, disconnects,
  cancellation and unknown errors after release. Use `Failed` only for a
  definitive terminal rejection and `Accepted` for incomplete work owned
  by the provider. This driver supports standalone Homes only.
- **Resolving uncertainty.** In `reconcile`, ask about the same key
  through `probe.through_generation()`. Return `Confirmed` for completion.
  Return `ProvenNotExecuted` only when the provider atomically seals every
  covered generation against delayed sends and queued work and proves
  none executed. An empty lookup or lost answer means `StillUncertain`.
  The next turn can only ask again. For callbacks, save `send.pin()` or
  `probe.pin()` before I/O, authenticate the reply and call
  `OpsHome::new(&home).report_effect(pin, outcome)?`. A pin obtained by looking up
  an id and key with `effect_pin` can only confirm completion. A negative
  covering an older, already closed generation is redundant. Deleting
  the origin branch stops sends and renewals while preserving questions
  and completion for outstanding operations. Conflicting evidence parks
  delivery and preserves the recorded terminal fact.
- **Checking a provider.** No home can tell a false `ProvenNotExecuted`
  from a true one, and the retry then executes the operation twice. In
  your adapter's tests, implement `worth_devtools::ProviderBench` so the
  checks can hold a send in front of the provider and count executions
  there. Then run `check_provider` and assert that the report conforms:

  ```rust
  use worth_devtools::check_provider;

  let report = check_provider(
      &bench,
      run, // new for each run if the provider remembers keys
      |media, config| Ok(HomeBuilder::<Planner>::new(media, config)
          .bind_recipe::<TaskCount>(count_tasks).open()?.0),
      |home, number| enqueue_notice(home, number),
  )?;
  assert!(report.conforms(), "{:?}", report.findings);
  ```

  A provider that always answers `StillUncertain` conforms. Read
  `closes_queued_sends` and `confirms_lost_replies` to see whether a lost
  reply can end in anything but a dead letter. `SandboxProvider` is a
  reference implementation of the fence.
- **Operating the ledger.** Set `HomeConfig::effect_retry` to change the
  policy for future enqueues. Each row keeps its original policy and
  absolute deadlines through restart. Defaults allow five claims and 32
  questions per claim, with jittered backoff from a 250 ms base to a 60 s
  cap, a 30 s lease and a 30 minute runtime limit. Page through
  `dead_letters(after_id, limit)?`. For an exhausted unknown, inspect the
  provider and use `resume_probe(id, expected_generation)?` to audit a
  fresh question budget. An exhausted known-unsent operation needs a new
  authorized business decision.
- **Emergency hold and forks.** Call
  `OpsHome::new(&home).set_effect_posture(EffectPosture::Inert)?` to stop new
  releases, renewals and probes. A hold cannot recall an earlier send.
  Restore up to 256 selected destinations with `Scoped`. With `Live`,
  the driver rotates through bounded pages across all destinations.
  Neither setting limits how many destinations sessions can enqueue.
  Ordinary branches share the Home ledger. To create a separate Home,
  call `OpsHome::new(&home).environment_fork(media, config)?` with fresh media, a
  different Home id and the same program transition policy. A media
  fork starts with schedules paused and dispatch inert. A nested fork
  starts the same way. Use synthetic data. A distinct Home id prevents
  revealing copied sealed fields even with the original keys, but the
  copy still contains ordinary data and history.
- **Same-Home previews.** `OpsHome::new(&home).fork_environment(&session, "rollout")?`
  captures the current head and returns a new branch ID. Switch with
  `session.branches().switch(id)?` and inspect `OpsSessionExt::branch_effect_posture(&session)?`.
  After a lost reply, check `session.branches().lookup("rollout")?` before
  retrying. These previews are permanently inert. A durable preview
  may enqueue held effects, but cannot dispatch, reveal secrets, change
  schedules or write shared application records or governance. A durable
  named branch can consume a single-use proof or approved action plan
  in its commit. Memory-only branches and gestures refuse that spend.
  Use domain
  actions and synthetic inputs to rehearse a change. Shared Home data
  remains visible under the current disclosure policy.
- **Replay a preview.** Only the trusted Home operator can inspect or set
  schedule posture. A primary starts `Running`. While paused, a valid branch
  has no wake and a tick leaves its frontier unchanged. Starting timers can
  change application data. Keep providers inert while inspecting the new
  backlog, including effects from each catch-up batch.

  ```rust
  let ops = OpsHome::new(&preview);
  assert_eq!(ops.schedule_posture()?, SchedulePosture::Paused);
  assert_eq!(ops.effect_posture()?, EffectPosture::Inert);
  ops.set_schedule_posture(SchedulePosture::Running)?;
  let fired = ops.tick_schedules(MAIN)?;
  ops.set_schedule_posture(SchedulePosture::Paused)?;
  for firing in fired {
      for &id in firing.receipt.effects() {
          let held = ops.effect(id)?;
          println!("held {id} for destination {}", held.intent().destination);
      }
  }
  ops.checkpoint()?;
  preview.close()?;
  ```

  A pause takes effect at its durable receipt. Earlier commits stand.
  An in-flight handler can finish computing, but a stale attempt cannot
  publish. Resume uses the original frontier and catches up at most 1,024
  occurrences per schedule per tick. Check `next_wake(MAIN)?` again for
  remaining work. Enabling a destination separately can release only the
  fork's own effects, even while timers are paused.
- **Schedules.** `OpsDraftExt::schedule::<A>(draft, name, Temporal::..)` defines a
  schedule on `MAIN`. Other branches never fire schedules. `HomeBuilder::bind_schedule::<A>(..)` registers what
  it does. `OpsHome::new(&home).tick_schedules(branch)` fires everything due by the home's
  clock, each firing as its own commit made as the defining principal, and
  `OpsHome::new(&home).next_wake(branch)` says when to tick next. Nothing in the core
  sleeps. A handler reads with `draft.query(Q)`, which returns the rows the
  definer may see as they stood when the firing began, under the authority
  it began with, and writes in the same draft: a recurring task copies its
  template rows. The query refuses a definer that may not enter the
  branch. What decided the page joins the attempt's read set: the part of an index
  it was read through with the fields read there, or the whole table when no
  index answers the query, and every grant deciding who sees its
  rows. A competing commit that changes any of these can invalidate the firing.
  A row inserted under another key of that index cannot. A handler that reads a field can also
  cross a grant boundary before sealing, including expiry without a new
  commit. In that case the host reports a `ReadSetChanged` conflict.
  On conflict, `tick_schedules` leaves the occurrence due so the next tick
  can retry with current authority. A fresh `Session::act` retries internally.
  Recoverable failures leave other schedules free to fire. A bare branch
  returns all landed receipts, or the first failure if nothing fired.
  Pass `ScheduleTick { branch, on_error: Some(&mut callback) }` to collect
  every failed schedule ID and cause separately. Workers report each through
  `on_error` as `HOST_SCHEDULE_FAILURES` (`OpsErrorExt::schedule_failures(&err)`) and retry the lane after 250 ms.
  A handler panic follows the same path. A fatal Home error ends the turn.

### Host a binary projection

The embedding service supplies each endpoint's certificate chain, private
key and peer roots in `worth_net::Identity`. Give `WorthNetServer::new` a
mapper from a verified leaf to the `AuthenticatedCaller` it names, as
`HttpAuthenticator` answers for HTTP, and a persistent service signing seed.
Its `purpose` decides what its stream discloses, and its `expires_at` ends
the lease. Pass `judge_logins` the check that revokes an ended login.
Provision its verification key to the client. Register a declared query
with `register::<Q>` and a decoder for its binary parameters. A client opens
one `ProjectionStream::<Q>::new(params)` per connection and may pass the
last signed cursor to `subscribe`.

Drive the client on input, pending writes and its lease deadline. After
the initial page grant more frames with `credit(LIVE, n)`. Streams 2 and
above have separate blob credits. Renew before expiry. Discard the local
page on `Withdraw`, `Revoked` or lease expiry, including during a disconnect.
Set `WorthNetServer::with_policy` before admitting peers. `NetPolicy`
can reduce the six-chunk queue and sixteen credited streams, tune replica
retry and drain timeouts, and size the executor. Allow at least three
outstanding jobs so each Home work lane can issue one. Two or three
threads let schedules progress during a blocked effect.
`WorthNetDaemon::serve` owns the listener, fires due main-branch schedules,
runs bounded blob reclamation each minute and drains on `shutdown().request()`
before closing the home. Release any independently held sessions first.

## 10. Inspect and certify

**Back up an exact cut.** Use the trusted Home, never a Session. Assign a
unique 32-byte deployment identity to the installed build and lineage. Keep
it with the release configuration, not just in the archive. Supply a fresh
32-byte attempt for each copy and a separate empty directory for the first
archive. Use `BackupArchive::open` for later attempts in that directory.

```rust
let release = builder.installed_release(deployment)?;
let (home, _) = builder.open()?;
let mut archive = BackupArchive::create(destination)?;
let request = BackupRequest { attempt, deployment, limits };
let receipt = OpsHome::new(&home).backup(&mut archive, request)?;
let trusted_id = receipt.id.to_bytes();
```

Save all 64 bytes of `trusted_id` outside the backup. The attempt locates
the descriptor; its digest authenticates it against that external record.
When a backup fails with `OpsErrorExt::backup_indeterminate(&err)` returning `Some(id)`, a
visible descriptor may not survive a crash. Retain that exact `id` and pass it
to `archive.confirm_completion(id, limits)`, which rechecks the entire copy and
durably reinstalls the same descriptor under one lock. Repeat with the same ID
if still indeterminate. If absent or
conflicting, investigate and use a fresh attempt for a new copy. Never use
`discover(attempt)` as the source of an expected digest.

On a disconnected machine rebuild `release` with `installed_release` on
the matching builder without opening the source.

```rust
let archive = BackupArchive::open(destination)?;
let verified = archive.verify(BackupId::from_bytes(trusted_id), limits)?;
let report = verified.inspect(&release, limits)?;
```

Set `RecoveryLimits` for unique parts, part bytes,
page depth, logical blob bytes and inspected entries. Limits are inclusive;
zero is not unlimited. The report describes the exact cut, MAIN, clock
floor, structural counts and excluded upload custody. Protect the archive
as you would the original storage. Offline verification and inspection
leave the destination untouched.

### Archive a running Home and inspect an incident boundary

Give the storage operator a separate archive directory and an independent
durable custody record. Use a fresh 32-byte archive ID and attempt for each
enrollment. Schedule bounded calls with one borrower per destination.

```rust
let ops = OpsHome::new(&home);
let plan = ArchivePlan {
    archive_id, request, hold_bytes_cap: 1 << 30, max_frames_per_range: 256,
};
let base = ops.start_archive(&mut archive, plan)?;
custody.save_base(base.id.to_bytes())?;
ops.activate_archive(&base)?;
let status = ops.archive_step(&mut archive, 128)?;
if let Some(tip) = status.acknowledged {
    custody.save_tip(tip.to_bytes())?;
}
```

Here `custody` is your external durable record. Activation attests the base
save. After a crash, read `archive_status()`, confirm the saved ID with
`archive.confirm_completion(id, limits)`, then activate that receipt again.
Activation preserves later progress. Without a trustworthy ID explicitly
end the attempt with `ArchiveEnd::BreakCoverage` before starting over.
The last acknowledgment records past custody. Verify current availability
from the external copy before relying on it.

At `ArchiveLimit { required }` retry with at least that many frames.
A visible successor fixes the interval even if newer writes arrived.
On `ArchiveBehind` or `ArchivePressure`, drain through the writer tip,
then checkpoint to release retained segments or retry close. The cap
includes WAL headers, a segment overlapping a cut and outstanding blob
content. Leave room for the largest transaction and 4 KiB of maintenance.
Recovery and close can take held bytes above the cap. Keep free disk space
for them and drain the backlog before resuming ordinary writes.
Stop writes for a final drain and call
`ops.end_archive(archive_id, ArchiveEnd::Drain)`. A deliberate break
releases the hold with a recorded gap. Never infer coverage from poll time.

```rust
let tip = RangeReceipt::from_bytes(&custody.load_tip()?)?;
let coverage = archive.coverage(tip, limits)?;
let candidate = coverage.at_high_water(incident_time)?;
let exact = coverage.at_lsn(operator_confirmed_lsn)?;
let report = coverage.select(exact)?.inspect(&release, limits)?;
```

With whole-archive custody, use `coverage.publications()?` to read every
publication after the base through the verified tip in WAL order, including
edits to branches deleted before the tip. Each record carries its stamp,
ref edits and any merge source head. This structural audit does not replay
the installed program or verify external endorsements.

Check the candidate's whole tie span and next strictly higher recorded
authority time before confirming the exact LSN. A backwards clock extends
a tie. Times beyond the last observation and before the base are refused.
The point immediately before a suspect write can also be selected by its
checked predecessor LSN. A raw action receipt supplies only a search hint.
The report gives the applied count, MAIN, authority floor, branch and
commit counts, retained blobs, keyed receipts and effects by state.
Pending effects include work held on inert previews. Selecting a point
after preview deletion shows that work as cancelled.
Later provider history remains unknown. Reconcile with the provider in
the original system. Inspection exposes no writable Home.
`later_revocations` counts access in force at the point that the archive
withdraws after it. The counts compare the point with the archive's end, so
access withdrawn and then returned is not counted.

| Count | What it covers |
| --- | --- |
| `principals` | Active at the point and suspended since. |
| `memberships` | Ended since, where the group held an allow at the point. Begun since, where the group or one above it is denied something. If the policy uses `deny_on_relation` or a `PathRule`, every membership a rule could turn on counts. |
| `grants` | Allows revoked or narrowed, denials added or widened, and any change to a delegated allow. |
| `spent_nonces` | Step-up proofs and action approvals spent since. |
| `inapplicable` | Those of the above that `LaterAuthority::Apply` cannot make. |

Relations and fields that policy rules read are data. The point keeps them
as they were, and access lost only because that data changed later is not
counted.

### Restore an isolated child for governed inspection

Keep the expected source Home ID and deployment with the trusted release.
Choose a new Home ID, a fresh directory and a separate cursor key for the
child. Configure required producers as for the matching release. Recovery
reads their recorded outputs and leaves schedule handlers uninstalled.
Omit `initial_owner` because the child inherits the recorded governance.

For a checkpoint, use the verified base while the archive is open.

```rust
let verified = archive.verify(BackupId::from_bytes(trusted_id), limits)?;
let (child, report) = HomeBuilder::<Bank>::directory(&child_path, DirectoryMode::CreateOnly, child_config.clone())
    .recovery_source(RecoveryOptions::new(source_home, deployment))
    .restore_isolated(verified)?;
let head = child.inspect(principal)?.commit();
assert_eq!(head, report.prefix.main_head);
child.close()?;
```

For an incident boundary, use a fresh destination and the exact point
selected from verified coverage.

```rust
let point = coverage.at_lsn(operator_confirmed_lsn)?;
let (child, report) = HomeBuilder::<Bank>::directory(&incident_path, DirectoryMode::CreateOnly, incident_config)
    .recovery_source(RecoveryOptions::new(source_home, deployment))
    .restore_through(coverage.select(point)?)?;
assert_eq!(report.point(), point);
child.close()?;
```

If the archive withdraws access after the point, the restore publishes
nothing and answers a refusal whose `OpenErrorExt::revoked_later(&err)` returns
the `PrefixReport` inspection. Decide on
the builder, then select the point again.

- `.later_authority(LaterAuthority::Apply)` publishes the point with those
  withdrawals made. The child's grants and memberships open nothing that
  the point or the archive's end withholds. An allow rewritten since
  narrows to what both versions open, and is deleted if nothing is left or
  if it is delegated. A denial widens to what either version withholds, and
  one lifted since stays. New allows are not added. When a withdrawal cannot
  be made on those terms, `inapplicable` is above zero and the restore
  still answers `HOST_REVOKED_LATER` (`OpenErrorExt::revoked_later(&err)`). For example, someone may have joined
  one group that is both denied one thing and allowed another.
- `.later_authority(LaterAuthority::Acknowledge(report))` gives the access
  back, for example to reproduce what a suspended principal could see. It
  admits only the exact inspection passed to it. Read the new one if the
  archive has grown.

A checkpoint verified without its later ranges cannot show what was revoked
after it. Use `restore_through` with the latest trusted tip when that
matters.

`RestoreReport` identifies the destination and its epoch. Its `prefix`
reports applied frames, authority floor, MAIN, retained keyed receipts,
effect states and excluded upload custody. A missing receipt, a pending
effect, an in-flight claim and a completed effect have different meanings.
Later provider history remains unknown. Never resend work based on a drill.
`OpenErrorExt::speculative_cut(&err)` returns the refused `RecoveryPoint` and identifies an active
gesture or memory-only branch. Inspect it offline or explicitly choose
another point.

Reopen the checkpoint child independently of the source and archive.

```rust
let child = HomeBuilder::<Bank>::directory(&child_path, DirectoryMode::ExistingOnly, child_config)
    .recovery_source(RecoveryOptions::new(source_home, deployment))
    .open_isolated()?;
let pin = child.inspect_branch(principal, MAIN)?;
if let Some(commit) = pin.tag(7)? {
    let historical = child.inspect_at(principal, MAIN, commit)?;
    let account = historical.commit_info()?;
}
drop(pin);
child.close()?;
```

`IsolatedHome` offers governed pins and `inspect_home_row`. Use
`ReadHead::open_blob` on the selecting pin. Drop readers and pins
before closing. Ordinary live open refuses the child, including after a
restart. After an interrupted seed, try `open_isolated` on the existing
destination. If publication never completed, restore to fresh media.

### Send an interval to an independent examiner

Keep the complete archive under whole-Home custody. A session's commit log,
cursors and live updates remain subject to disclosure. Never distribute a
global sequence, missing count or signing result to a clerk.

At enrollment, at a base switch, before deleting protected ranges and at
each requested close, have independent custody compare the previous anchor
and verify the extending history through a separately controlled path.
The witness must atomically accept a single successor and retain its ID.
Keep every private key outside WORTH and every backup.

```rust
// signer names the accepted key ID and policy epoch. The external witness
// returns detached signatures over request.id() after checking the interval.
let start = coverage.anchor_request(None, base.cut.through, signer, None)?;
let first = witness.endorse(&start)?;
let close = coverage.anchor_request(Some(&start), tip.through(), signer, None)?;
let last = witness.endorse(&close)?;
let interval = AuditInterval {
    anchors: vec![first, last], rollovers: vec![],
};
coverage.export_audit(interval, &mut media)?;
```

Here the tip is a later immutable range boundary. Include all intervening
anchors. At rollover pass the new backup ID as the final argument and
include it in `rollovers`. At rotation obtain both endorsements in outgoing,
incoming order. A signing outage leaves the range unwitnessed. Retain the
archive and retry the same request. Discard partial output on write failure.
Preserve conflicts for investigation. After compromise establish a fresh
trust start independently and flag the disputed interval.

On an isolated machine run
`worth-devtools audit verify PACKAGE PINS EXPECTED`. Supply separate binary
files. PINS repeats the 32-byte key ID, u64 policy epoch and 32-byte
Ed25519 public key of each accepted binding. Omit withdrawn bindings.
EXPECTED contains the independently saved enrollment and terminal anchor
IDs (32 bytes each) and the exclusive base and inclusive last LSN (u64 each).
Use little-endian integers. Never reconstruct these inputs from the package.

`AuditVerifier::verify` returns a history only after exact EOF and complete
admission. Read `records()` and `original_payload(lsn)` in custody. Each
record's `effects` lists what it asked to send and the operator audits it
logged: `AuditEffect::Elevated` carries a break-glass principal, rights,
times and reason, and `AuditEffect::ProbeResumed` the effect resumed. A
break-glass commit is accounted to the principal that elevated, as
`RecordedAccount::Elevated`. Other publications without an account remain
`Unattributed`. Use `gate_evidence` with the exact landing,
row key, expected scope, source, bases and your trusted application decoder.
The landing records the target and source head. Supply merge bases from
independent review. The verifier compares them with the decoded evidence
row because the landing delta does not list the bases. An undo, redo or
fast-forward on the target can change branch rows without logging their
new values. Only branch writes after the last such move can establish
inclusion. Home rows remain eligible across branch moves.
`EvidenceUnavailable` affects only that claim. Inclusion authenticates
neither the CI issuer nor the actor's identity. For a separate semantic
pass, call `history.replay(&installed_release)` in isolation with your
locally admitted deployment. The CLI executes no application code.

- **Inspection.** `worth-devtools` docks an inspector on a session. It
  shows rows, history, branches and tapped transactions exactly as that
  session may see them. Pass a `DockPolicy` to `DevToolsDock::attach` to
  bound journal depth, retained changes and inspected rows independently
  of the transaction tap and engine history. The `worth-devtools` binary
  inspects, verifies and scrubs a closed home directory offline.
- **Inspect one poll.** In a developer tool, sample the same handle around
  the poll you already perform. Keep using `frame` for normal delivery.

  ```rust
  use worth_devtools::{DevToolsDock, LiveReport};
  use worth_query_ops::OpsLiveExt;

  let before = live.stats();
  let frame = live.poll()?;
  let report = LiveReport::from_frame(before, live.stats(), &frame);
  let fragment = report.as_ref().map(DevToolsDock::<Planner>::render_live);
  ```

  Use `from_groups` for a grouped handle. A counter moving backwards gives
  `None`. Wakes count only within the sampling interval, not necessarily
  the wake that prompted the poll. Work describes the last evaluation and
  is omitted if there was none, even after a rebuild. Only a page reset
  reports a plan. A fold-only delta can have zero row changes.
- **Inspect causes.** On one pin (with `worth_query_ops::{OpsSessionExt, ReadHeadOpsExt}`),
  obtain `forward` from `pin.impact` and
  `backward` from `pin.why_derived` with explicit budgets (see **Inspect a
  field**). Get `readers` from `session.live_impact(field)` in that same
  session and purpose. Pass `DevToolsDock::<Planner>::render_causes(&forward,
  backward.as_ref(), &readers, label)` a function mapping each returned
  field ID to display text. Each direction has its own `truncated` flag;
  `None` means no explanation is available. Reader IDs denote open handles
  watching the field, not causes of a particular edit. Never join IDs across
  sessions, even for the same principal. Refresh the list on refold or close.
  Neither fragment is saved in the dock or rechecks access. Discard stale
  output on a viewer, purpose or authority change or any refused read.
- **Certification.** `courts/dst-court`'s `certify` kit certifies a program
  against the host's laws. You supply a world and a workload. Twin worlds
  then check fresh-view equivalence, zero-write reads and S8
  non-interference after every step.
- **Errors.** `worth_query_host::Error` is the single error type. Refusals
  are typed variants such as `Authz(..)`, `Invariant { .. }`,
  `NotFound(..)` and `SpeculativeEffect { .. }`, never strings to parse.

## 11. Put it together: a purchase desk with ERP plugins

`packages/worth-workshop` is a whole application on the public facades
alone. Buyers sign in with passkeys, submit purchase orders that sync to a
remote ERP, and review the supplier's price changes. Its tests drive every
step over real loopback TCP on TLS 1.3 with the X25519MLKEM768 hybrid. The
snippets below are taken from it.

**One home, one identity provider.** `PurchaseDesk::open` opens the
`WorthSso` provider, binds the step-up action to that provider's issuer,
then opens the application home and binds the step-up authenticator to it:

```rust
let sso = WorthSso::open(identity, custody, sso)?;
let step_up = sso.step_up_authenticator();
let issuer = Arc::new(FreshAuthIssuer::new(step_up.clone()));
let config = config.action_issuer::<AcceptPrice, _>(&issuer);
let (home, _) = workshop_home(media, config).open()?;
step_up.bind(&home)?;
let jobs = JobHost::open(home.clone(), lease_key)?;
let ingress = WorthWebhookIngress::open(home.clone())?;
```

An environment fork must bind the same issuer in its `HomeConfig`, or the
fork refuses to open.

**Least privilege by declaration.** The sync is a question about the
order, and the ERP supplies its answer. Whatever rows a plugin's grants
open, a sync job can write that acknowledgement and nothing else:

```rust
#[worth_query_host::question(name = "workshop.erp_handoff", about=PurchaseOrder,
    answered_by=worker(row=ErpSync,name="workshop.erp_sync",field=po,value=ErpAck,
        job=SyncPurchaseOrderToErp,destination=0x5750_4f01,operation=1,purpose=ERP_SYNC),
    lease="60s",attempts=3)]
pub fn erp_handoff(
    reads: &Reads<'_, Workshop, ErpHandoff>,
    order: &EntityRef<PurchaseOrder>,
) -> Result<PoRef, Demanded<SyncRefused>> {
    let number = reads
        .at(*order)
        .number()
        .map_err(worth_query_host::Error::from)?;
    Ok(PoRef { number })
}
```

`ErpHandoff` reads the order's number alone, so later edits to the order do
not withdraw its sync. The desk shows an order as synced while its
acknowledgement stands. `workshop_home` installs the `ErpHandoff` recipe
for `EntityRef<PurchaseOrder>` and checks that the acknowledgement names
the order it was asked about.

Grants close what declared fields leave open. Orders and their lines are
keyed in two scopes, `ORDERS` and `LINES`. The sync plugin's manifest
grants `Read | Write` on `ORDERS` but only `Read` on `LINES`, so no action
it runs, not even `DraftOrder`, writes a line or sets a price. The pricing
plugin is the reverse: it writes `LINES` and only reads `ORDERS`. A buyer
delegates its `ORDERS` rights to the sync plugin and never its `LINES`
rights.

Budgets and internal notes are `#[worth(sensitive)]`. Neither plugin's
manifest grants `ReadSensitive`, so neither ever reads them, over HTTP or
through its own session.

**Submit and sync in one commit.** The buyer's submission checks the
order's status inside the draft that writes it, then asks for the sync
and dispatches it there too. No pre-flight read can race it:

```rust
#[worth_query_host::action(
    name = "workshop.submit_order",
    subject = order,
    writes(PurchaseOrder::ERP_STATUS, ErpHandoff)
)]
pub fn submit_order(
    d: &mut Draft<'_, Workshop, SubmitOrder>,
    order: EntityRef<PurchaseOrder>,
    number: u64,
    authority: SubmitAuthority,
) -> Result<JobId, Error> {
    match d.read_field(order, PurchaseOrder::ERP_STATUS) {
        Ok(Some(ERP_DRAFT)) => {}
        Ok(Some(_)) => return Err(worth_jobs::Error::JobExists.into()),
        Ok(None) => return Err(Error::UnknownOrder(number)),
        Err(e) if e.kind() == RefusalKind::NotFound => return Err(Error::UnknownOrder(number)),
        Err(e) => return Err(e.into()),
    }
    d.set(order, PurchaseOrder::ERP_STATUS, ERP_SUBMITTED)?;
    let (_, job) = d.ask::<ErpHandoff>((order, authority.to_job_authority()?))?;
    Ok(job)
}
```

For a person use `answered_by = person(row = ..., name = "...", field = ...,
value = ...)` and `tx.ask::<Q>(subject)`. For a fixed workload add
`agent = PRINCIPAL` to `worker(...)` and pass just the subject. Workshop
passes a delegation chosen at submission. Both worker forms require the
program's `JobDispatcher` resource and the job record and effect declarations.
The worker question in `writes(...)` implies external work. A failed dispatch
aborts the whole attempt, even if the handler catches the error. A worker can
read `job.id()`, `job.attempt()` and `job.renewal_deadline()?` without exposing
the lease. Fund's `VarQuestion` also declares a part layout and two landing
lanes. Its request includes the job options and a direct-lane flag.

The buyer delegates its
order rights to the plugin's principal for the plugin's purpose through
`session.grant(..)` (via `worth_query_ops::OpsSessionExt`). The write-back is decided on that
delegation as it stands when the result lands: a buyer deactivated
mid-job, or a revoked delegation, refuses it with `403`.

**Webhook ordering.** Workshop declares `webhook(as = ErpShipments,
provider = "erp", destination = 0x5750_4f11, operation = 1, purpose = ERP_SYNC)`
and `sequence(subject(number), seq = seq)` on its shipment action. Mount the
generated provider on the signed ingress. The provider verifies the exact
body before admission. Its durable cursor survives undo of the business
change. Add `staged = PRICE_INTAKES` to the webhook for a reviewed intake.

**Two plugins, because admission is per plugin.** A manifest declares one
admission mode. The `erp-sync` plugin is `Direct`: it serves the sync lane
and owns the `erp` shipment provider. The `erp-pricing` plugin is
`StagingBranch` with `require_quorum`: it may enter and read `MAIN` but
never commit there, and its `erp-price` events land only on intakes.
Install each from bytes its publisher signed:

```rust
let signed = PluginManifest::new(erp_sync_manifest("erp-sync", key.verifying_key()))?
    .sign_pq(&publisher)?;
let manifest = PluginManifest::verify_pq(&signed, publisher.verifying_key(), &[])?;
let installed = desk.install(manifest)?;
```

**Signed sections and lifecycle.** Give the manifest a positive `version`.
For a typed declaration, add `PluginSection::new("solver.resources", &limits)?`
to `spec.sections` before signing. Pass `&[SectionSchema::of::<Limits>("solver.resources")]`
as the last argument to `verify_pq`. Its `VerifiedPluginManifest` result
supports installation, upgrade and `sections()`. Read a section with
`section.decode::<Limits>()?`. Use a `WorthBinaryValue` for `Limits`.
The host chooses the trusted publisher and accepted schemas. An empty
schema list admits only manifests without sections. The v2 signature domain
refuses v1 envelopes, including ones without extensions.

Drain or stop workers before replacing a plugin. Use `PluginHost::upgrade`
with the same id and publisher and a higher
signed version. For a suspended plugin, have its publisher sign the
suspended record with `sign_recovery`, then pass that signature and
publisher key to `PluginHost::recover` on the owner home. Each change
issues a fresh workload and principal. Existing feature forks retain inherited
manifest grants capped by the new declaration. Inert forks and quarantine
intakes receive no replacement grants. Rebind workers and mounts, and
dispatch new jobs for the returned principal. Reissue any delegations
explicitly. If provisioning stops in `Installing`, call `PluginHost::resume`.
Read transitions with `PluginHost::audit` from 1 through the current
`sequence()`. Each manifest's `signed_bytes()` can be verified again.

To rebuild a catalog after reopening the owner home, call
`PluginHost::visit_installations(&home, page_size, |p| catalog.push(p))?`
with a `std::num::NonZeroU8` page size and an empty catalog. One read-only
snapshot yields each current installation once, including installing and
suspended plugins. The page size counts audit records too. The host skips
them and continues scanning. Use the catalog only after the call succeeds.
While a writer holds the directory, use `HomeBuilder::open_read_only` and call
`PluginHost::visit_isolated_installations(&snapshot, page_size, |p| catalog.push(p))?`.
The same rules apply. Reopen the snapshot to see later changes. Only the
writable home can open a session to act as an active plugin.

**Two front doors.** `buyer_server` mounts the provider's `/auth` and
OAuth routes and admits browser-session tokens. `integration_server`
mounts `/jobs/complete`, `/webhooks/erp` and `/webhooks/erp-price`, plus an
order listing that admits only a token from one of this home's plugin
workloads:

```rust
let audience = PluginHost::audience(self.home());
let tokens = self.sso().identity().authenticator(TokenPolicy::HybridPqOnly, &audience);
let defaults = HttpLimits::default();
let limits = HttpLimits {
    max_body_bytes: defaults.max_body_bytes.max(routes.required_body_bytes()),
    ..defaults
};
WorthHttpServer::new(self.home().clone(), routes, tokens, limits)
```

The remote plugin (`ErpConnector`) asks `/oauth/token` for its token with
a client assertion its own hybrid key signs. It completes each PQ-signed
lease with a `JobCompletion` body and signs every event it relays. A
stalled attempt's late completion answers `409` and lands nothing. A
repeat of the live one answers `replayed`.

**Monotonic shipments.** `ErpShipments` uses `OutOfOrderPolicy::IgnoreStale`
keyed by order. A late event is `Superseded`, and a redelivery is
`Deduplicated`. Both still hold after an undo on `MAIN`, because the inbox
and its cursor are not the order's history.

**Price changes beyond 5% go through review.** `requires_buyer_review`
holds when a quote moves more than 500 basis points from the approved
price. `ErpConnector::price_change` relays only such a change, to
`/webhooks/erp-price`, where it opens an intake. A smaller move is absorbed
by the supplier, and nothing is relayed. `MAIN` declares a branch policy
whose gate lands a line only in `LINES` and only at
`approved_unit_price_cents`. A line inserted in any other scope, such as
the `ORDERS` scope the sync plugin writes, is refused with `wrong_scope`.
The desk sets the initial approval when the buyer drafts the line.
To change it, the buyer submits `AcceptPrice`, which declares
`basis = reviewed` and
`fresh_auth(max_age_secs = 300, single_use)`.
`DraftOrder` writes a line only for a holder of a `LINES` write grant,
which the sync plugin never has. `RevisePrice` moves the price alone, so
even the buyer's own revision on `MAIN` is refused by the gate until the
buyer has stepped up to accept that price. A merge of an
unaccepted price is refused by the gate even with an approval. Show the
buyer the order on the pinned revision and save the review token, operation
ID, line and price before submission. The plan binds the line, price and reviewed head.

```rust
use worth_query_ops::OpsSessionExt;

let shown = buyer.durable_shown()?;
show_order(shown.pin(), BOLTS)?;
save_request(shown.review_token()?, operation_id, BOLTS, quoted)?;
let line = line_ref(BOLTS.0, BOLTS.1);
let acceptance = AcceptPrice { line, price: quoted };
let key = IdempotencyKey::unbounded(operation_id);
let plan = buyer.plan((shown.head(), key, acceptance))?;
let proof = browser.step_up(&buyer_door, desk.issuer(), &plan)?;
buyer.execute(&plan, Some(&proof))?;
let review = desk.review(&lead, intake)?;
let approval = desk.approve(&buyer, &review)?;
desk.land(&lead, review, Some(&approval))?;           // a distinct lander
```

On a lost reply, use `buyer.decode_reviewed_head(&token)?` (via `worth_query_ops::OpsSessionExt`) and the same
operation ID, line and price with fresh authorization. A matching retry succeeds. A different price conflicts. A new acceptance
on a moved head requires a new review.

The intake is deleted when it lands. A stepped-up buyer revision on `MAIN`
meanwhile shows up as a conflict in the review. To require a distinct approver,
extend `MAIN`'s current protection: `g.protection(MAIN)?.require_distinct_approver()`.
Replacing it with `BranchProtection::open()` drops the declared policy, and
the price gate with it.

**Kill switch and forks.** `PluginHost::suspend` ends everything the
plugin held at once: its token (`401`), an open `PluginSession`, a lease in
hand (`403`), an accepted delivery (`Rejected { Authority }`), new tokens
and new dispatches. The sibling plugin and the buyer carry on. An
environment fork dispatches nothing and refuses production's leases. A
lease from another home is refused both ways, even when the homes share a
lease key. An environment branch dispatches no sync.

**Certify.** The workshop's `AdmissionPluginBench` exercises the desk and a
staged sync variant on its certification relay. The seven provider checks
and six admission checks all pass. On protected `MAIN`, staging and a
landing without quorum leave the head unchanged. A distinct reviewer's
approval lets the lead land the intake. A zombie variant that writes through
its own session fails the zombie check alone. A plugin without webhooks,
delegated jobs or an effect driver of its own implements
`WorkloadAdmissionBench` instead: `check_workload_admission_plugin` runs the
four admission checks that apply, an expired lease and a cancellation, and
reports the rest as `NotApplicable`.
