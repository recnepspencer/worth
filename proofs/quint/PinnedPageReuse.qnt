// Assumptions & Code-Path Map
// System guarantee: a pinned reader reads exactly the bytes it opened on
// while later versions are written, checkpointed, retired, tail-truncated
// and put in reused or re-extended slots. A reference nothing pins reads its
// own bytes or is refused, never another page's. The newest version and the
// one the manifest names always read whole (Safe). Five slots, versions of a
// root over one leaf that a later version may share, two readers and one
// checkpoint at a time.
//
// Assumptions, each after the mutants that drop it:
// - IgnoresPins: a checkpoint protects every pinned root.
//   `is_root_protected` in crates/worth-store/src/kernel/pin_table.rs
// - PinsRootOnly: what a protected root links to is protected with it.
//   `reachable` in crates/worth-store/src/pages/collection.rs
// - UnpinsSharedRoot: a pin ends alone; another on the same root holds.
//   `forget_expired` in crates/worth-store/src/kernel/pin_table.rs
// - RetiresBeforePublishing: a slot is freed only after the manifest that
//   forgets it is published.
//   `published` in crates/worth-store/src/pages/node_store.rs
// - LinksRetiring: between plan and publication nothing new may name a page
//   the plan retires.
//   `linkable` in crates/worth-store/src/pages/node_store.rs
// - ReusesGeneration: every allocation of a slot takes a newer generation.
//   `allocate` in crates/worth-store/src/pages/table/allocation.rs
// - DropsGenFloor: truncating trailing free slots advances persisted
//   `min_new_generation` strictly above every trimmed generation so
//   post-crash extension never re-mints a retired `(slot, gen)`.
//   `finish` in crates/worth-store/src/pages/index_encode.rs
// - IndexesUnwritten: a page is in its slot before an index names it.
//   `write_index` in crates/worth-store/src/pages/node_store.rs
// - InstallsRetired: a read from the media enters the cache only if its page
//   is still live.
//   `read` in crates/worth-store/src/pages/node_store.rs
// Environment: `atomic_replace` publishes the manifest or leaves the old
// one, a page whose checksum holds has the bytes written, and a crash loses
// every reader, frame and unpublished plan.
//
// Modeled Rust paths:
// - crates/worth-store/src/pages/node_store.rs: write, read, pin_root,
//   checkpoint, write_index, published, abandoned, linkable;
// - crates/worth-store/src/pages/write_back.rs: write_back;
// - crates/worth-store/src/pages/table.rs: live, commit_published,
//   encode_index, open_index;
// - crates/worth-store/src/pages/table/allocation.rs: allocate;
// - crates/worth-store/src/pages/index_encode.rs: finish;
// - crates/worth-store/src/pages/collection.rs: reachable, retirement_plan;
// - crates/worth-store/src/pages/pins.rs: RootPin;
// - crates/worth-store/src/checkpoint.rs: checkpoint_inner.
// crates/worth-store/tests/suite/quint_traces/pinned_pages.rs records
// pinned_page_reuse.itf.json from a real store; PinnedPageReuseTrace
// replays it.
//
// Unmodeled Rust paths: the WAL half of a checkpoint
// (proofs/quint/store/UnifiedCheckpoint.qnt), the overlap guard and the plan
// validator (Verus, crates/worth-store/src/kernel/generation_guard.rs and
// crates/worth-store/src/kernel/reclamation.rs), budgets, shards and frame
// pins, which bound residency and never a page's life, links deeper than
// one, and blobs. Readers here live in the writer's process. A snapshot in
// another process keeps its replaced index, and the slots it names, by a
// shared file lock (`supersede` in
// crates/worth-store/src/pages/table/retained.rs), which
// crates/worth-store/tests/suite/snapshot_readers.rs exercises. A slot is
// retired, admitted and tail-truncated in one step here, as `published`
// does under one lock. Write-back may put any one page
// in its slot at any step, which covers every partial one. The home's
// decoded nodes and views are exercised by
// courts/dst-court/tests/suite/pinned_pages_dst.rs.
// Ghosts: saw, sawLeaf, crashes.
module PageEvents {
  // `slot` is the page an event names, or -1 for a version with a new leaf.
  type Event = { op: str, slot: int, reader: int }
  pure def on(op: str, slot: int): Event = { op: op, slot: slot, reader: 0 }
  pure def by(op: str, reader: int, slot: int): Event = { op: op, slot: slot, reader: reader }
  pure val checkpoint = [on("plan", 0), on("publish", 0)]

  // The first version, leaf 0 under root 1, is published, and a second one
  // shares its leaf.
  pure val published = [on("write", -1)].concat(checkpoint).append(on("write", 0))
  // A checkpoint of the second version is planned and not yet published.
  pure val planning = published.append(on("plan", 0))
  // Two readers on a version that a later one, with its own leaf, replaced.
  pure val replaced = [on("write", -1), by("pin", 1, 1), by("pin", 2, 1), on("write", -1)]
  // A reader of the first version left, and root 1 is free again. The other
  // still reads the second version.
  pure val reclaimed = [on("write", -1), by("pin", 1, 1), on("write", 0), by("pin", 2, 2), by("drop", 1, 0)]
    .concat(checkpoint).append(on("write", -1))
  // Root 1 was being read cold when a checkpoint retired it.
  pure val raced = [on("write", -1)].concat(checkpoint)
    .concat([on("evict", 1), on("load", 1), on("write", 0)]).concat(checkpoint)
  // Reader 1 holds a stale reference to tail root 2 after slot 2 is retired
  // and truncated when root 1 is replaced in slot 1 (over shared leaf 0).
  pure val truncated = [on("write", -1)].concat(checkpoint)
    .concat([on("write", 0), by("pin", 1, 2), by("drop", 1, 0)])
    .concat(checkpoint)
    .concat([on("write", 0)])
    .concat(checkpoint)
}

module PinnedPageReuse {
  import PageEvents.*

  // "none", or the one production rule this instance breaks.
  const defect: str
  // Events already taken when a check starts, so a bounded check can begin
  // in a deep reachable state.
  const LEAD: List[Event]

  type Ref = { slot: int, gen: int }
  // A table entry. `crc` stands for the bytes written, and `media` says they
  // are in the slot.
  type Page = { live: bool, gen: int, crc: int, child: Ref, media: bool }
  // A slot's bytes on the media, or its frame in the cache.
  type Bytes = { gen: int, value: int }
  // Durable `WRSTPIX2` page index: logical slot length, persisted generation
  // floor for extension past `slotCount`, and entries for `0 ..< slotCount`.
  type Index = { root: Ref, slotCount: int, minNewGen: int, pages: int -> Page }
  // `open` is the reader's own view of its pin and `held` the pin table's.
  // Its references stay with it after the pin ends.
  type Reader = { open: bool, held: bool, root: Ref, leaf: Ref, saw: int, sawLeaf: int }
  type St = {
    pages: int -> Page,
    slotCount: int,
    minNewGen: int,
    frames: int -> Bytes,
    slots: int -> Bytes,
    // What the published manifest names.
    index: Index,
    planned: bool,
    plan: Index,
    retiring: Set[int],
    // The newest version, the root of the next checkpoint.
    head: Ref,
    readers: int -> Reader,
    // A read that left the lock with these bytes of `loading`.
    loading: Ref,
    loaded: Bytes,
    written: int,
    crashes: int,
  }

  pure val SLOTS = 0.to(4)
  pure val MAX_SLOTS = 5
  pure val READERS = 1.to(2)
  pure val noRef: Ref = { slot: -1, gen: 0 }
  pure val noPage: Page = { live: false, gen: 0, crc: 0, child: noRef, media: false }
  pure val noBytes: Bytes = { gen: 0, value: 0 }
  pure val noIndex: Index = {
    root: noRef, slotCount: 0, minNewGen: 1, pages: SLOTS.mapBy(_ => noPage),
  }
  pure val nobody: Reader = { open: false, held: false, root: noRef, leaf: noRef, saw: 0, sawLeaf: 0 }

  // A store opened on the manifest `index` names; tail bytes past `slotCount`
  // are physically truncated from `slots.dat`.
  pure def opened(index: Index, slots: int -> Bytes): St = {
    pages: index.pages,
    slotCount: index.slotCount,
    minNewGen: index.minNewGen,
    frames: SLOTS.mapBy(_ => noBytes),
    slots: SLOTS.mapBy(k => if (k < index.slotCount) slots.get(k) else noBytes),
    index: index,
    planned: false, plan: noIndex, retiring: Set(), head: index.root,
    readers: READERS.mapBy(_ => nobody), loading: noRef, loaded: noBytes, written: 0, crashes: 0,
  }
  pure val empty = opened(noIndex, SLOTS.mapBy(_ => noBytes))

  pure def refOf(w: St, slot: int): Ref = { slot: slot, gen: w.pages.get(slot).gen }
  // `PageTable::live`.
  pure def isLive(w: St, page: Ref): bool =
    SLOTS.contains(page.slot) and page.slot < w.slotCount
      and w.pages.get(page.slot).live and w.pages.get(page.slot).gen == page.gen
  pure def linkable(w: St, page: Ref): bool =
    isLive(w, page) and (not(w.retiring.contains(page.slot)) or defect == "link-retiring")
  // The bytes `page` reads, or 0 when it is refused.
  pure def read(w: St, page: Ref): int =
    if (not(isLive(w, page))) 0
    else if (w.frames.get(page.slot).gen == page.gen) w.frames.get(page.slot).value
    else if (w.pages.get(page.slot).media and w.slots.get(page.slot).gen == page.gen)
      w.slots.get(page.slot).value
    else 0

  // The lowest free slot within `0 ..< slotCount`, or -1 when all are live.
  pure def interiorFree(w: St): int =
    SLOTS.filter(k => k < w.slotCount and not(w.pages.get(k).live))
      .fold(-1, (n, k) => if (n < 0 or k < n) k else n)
  pure def freeCapacity(w: St): int =
    SLOTS.filter(k => k < w.slotCount and not(w.pages.get(k).live)).size()
      + (MAX_SLOTS - w.slotCount)
  // `PageTable::allocate`: reuse lowest interior free slot at `prev + 1`,
  // or extend `slotCount` at `minNewGen`.
  pure def allocated(w: St, child: Ref): St = {
    val interior = interiorFree(w)
    val k = if (interior >= 0) interior else w.slotCount
    val nextCount = if (interior >= 0) w.slotCount else w.slotCount + 1
    val before = w.pages.get(k).gen
    val gen = if (interior >= 0)
        (if (defect == "same-generation" and before > 0) before else before + 1)
      else w.minNewGen
    { ...w, slotCount: nextCount, written: w.written + 1, head: { slot: k, gen: gen },
      pages: w.pages.set(k, { live: true, gen: gen, crc: w.written + 1, child: child, media: false }),
      frames: w.frames.set(k, { gen: gen, value: w.written + 1 }) }
  }
  // A version: a root over a new leaf, or over the live one in `leaf`.
  pure def write(w: St, leaf: int): St = {
    val shares = SLOTS.contains(leaf) and linkable(w, refOf(w, leaf))
      and w.pages.get(leaf).child == noRef
    val needs = if (leaf < 0) 2 else 1
    if (freeCapacity(w) < needs) w
    else if (shares) allocated(w, refOf(w, leaf))
    else if (leaf < 0) { val below = allocated(w, noRef) allocated(below, below.head) }
    else w
  }
  pure def pin(w: St, reader: int, slot: int): St = {
    if (not(SLOTS.contains(slot)) or w.readers.get(reader).open) w
    else {
      val page = w.pages.get(slot)
      if (not(linkable(w, refOf(w, slot))) or page.child == noRef) w
      else { ...w, readers: w.readers.set(reader, { open: true, held: true, root: refOf(w, slot),
        leaf: page.child, saw: page.crc, sawLeaf: w.pages.get(page.child.slot).crc }) }
    }
  }
  pure def drop(w: St, reader: int): St = {
    val mine = w.readers.get(reader)
    { ...w, readers: READERS.mapBy(i => {
      val r = w.readers.get(i)
      if (i == reader) { ...r, open: false, held: false }
      else if (defect == "unpin-root" and mine.open and r.root == mine.root) { ...r, held: false }
      else r
    }) }
  }

  // `write_back` of one page. The slots sync once, in `write_index`,
  // before an index names it; a crash keeps a page no durable index names
  // or loses it, and either way no reader can reach it.
  pure def writtenBack(w: St, slot: int): St =
    if (not(SLOTS.contains(slot)) or slot >= w.slotCount or w.retiring.contains(slot)) w
    else {
      val page = w.pages.get(slot)
      if (not(page.live) or page.media or w.frames.get(slot).gen != page.gen) w
      else { ...w, slots: w.slots.set(slot, w.frames.get(slot)),
        pages: w.pages.set(slot, { ...page, media: true }) }
    }
  pure def retired(w: St, retiring: Set[int]): St = { ...w, retiring: Set(),
    pages: SLOTS.mapBy(k => if (retiring.contains(k)) { ...w.pages.get(k), live: false } else w.pages.get(k)),
    frames: SLOTS.mapBy(k => if (retiring.contains(k)) noBytes else w.frames.get(k)) }
  // `PagesInner::checkpoint` + `IndexBuilder::finish`: plan, write back,
  // trim trailing free/retiring slots, advance `minNewGen`, and write index.
  pure def plan(w: St): St = if (w.planned or w.head == noRef) w else {
    val roots = Set(w.head).union(READERS.filter(i => w.readers.get(i).held and defect != "ignore-pins")
      .map(i => w.readers.get(i).root))
    val leaves = roots.filter(r => r == w.head or defect != "pin-root-only")
      .map(r => w.pages.get(r.slot).child)
    val reach = roots.union(leaves).map(r => r.slot)
    val retiring = SLOTS.filter(k => k < w.slotCount and w.pages.get(k).live and not(reach.contains(k)))
    val flushed = if (defect == "index-unwritten") w
      else SLOTS.fold({ ...w, retiring: retiring }, (v, k) => writtenBack(v, k))
    val rawPages = SLOTS.mapBy(k => {
      val page = w.pages.get(k)
      if (k >= w.slotCount) noPage
      else if (retiring.contains(k) or not(page.live)) { ...noPage, gen: page.gen }
      else { ...page, media: true }
    })
    val newSlotCount = SLOTS.filter(k => k < w.slotCount and rawPages.get(k).live)
      .fold(0, (n, k) => if (k + 1 > n) k + 1 else n)
    val newMinGen = if (defect == "drop-gen-floor") w.minNewGen
      else SLOTS.filter(k => k >= newSlotCount and k < w.slotCount)
        .fold(w.minNewGen, (m, k) => {
          val nextGen = rawPages.get(k).gen + 1
          if (nextGen > m) nextGen else m
        })
    val trimmedPages = SLOTS.mapBy(k => if (k < newSlotCount) rawPages.get(k) else noPage)
    val index = { root: w.head, slotCount: newSlotCount, minNewGen: newMinGen, pages: trimmedPages }
    val ready = { ...flushed, planned: true, plan: index, retiring: retiring }
    if (defect == "retire-early") retired(ready, retiring) else ready
  }
  // `PageTable::commit_published` + `media.truncate`: retain any concurrent
  // write past `plan.slotCount`; otherwise physically truncate `slots.dat`.
  pure def publish(w: St): St = if (not(w.planned)) w else {
    val newSlots = w.plan.slotCount
    val concurrentTail = SLOTS.exists(k =>
      k >= newSlots and k < w.slotCount and w.pages.get(k).live and not(w.retiring.contains(k)))
    val nextFloor = if (w.plan.minNewGen > w.minNewGen) w.plan.minNewGen else w.minNewGen
    val after = retired(w, w.retiring)
    if (concurrentTail)
      { ...after, minNewGen: nextFloor, planned: false, plan: noIndex, index: w.plan }
    else
      { ...after,
        slotCount: newSlots,
        minNewGen: nextFloor,
        pages: SLOTS.mapBy(k => if (k < newSlots) after.pages.get(k) else noPage),
        slots: SLOTS.mapBy(k => if (k < newSlots) after.slots.get(k) else noBytes),
        planned: false, plan: noIndex, index: w.plan }
  }
  pure def abandon(w: St): St = { ...w, planned: false, plan: noIndex, retiring: Set() }

  pure def evict(w: St, slot: int): St =
    if (SLOTS.contains(slot) and slot < w.slotCount and w.pages.get(slot).media)
      { ...w, frames: w.frames.set(slot, noBytes) }
    else w
  // The half of `read` before its media read returns. A slot reused while
  // the media is read fails the generation check, so the bytes taken here
  // are the only ones that can come back.
  pure def load(w: St, slot: int): St =
    if (not(SLOTS.contains(slot)) or slot >= w.slotCount or w.loading != noRef) w
    else if (not(w.pages.get(slot).live) or not(w.pages.get(slot).media) or w.frames.get(slot) != noBytes) w
    else { ...w, loading: refOf(w, slot), loaded: w.slots.get(slot) }
  pure def land(w: St): St = if (w.loading == noRef) w else {
    val done = { ...w, loading: noRef, loaded: noBytes }
    if (isLive(w, w.loading) or defect == "install-retired")
      { ...done, frames: w.frames.set(w.loading.slot, w.loaded) }
    else done
  }
  // The process dies, or the machine does, and the store opens again.
  pure def crash(w: St): St =
    { ...opened(w.index, w.slots), written: w.written, crashes: w.crashes + 1 }

  pure def advance(w: St, e: Event): St =
    if (e.op == "write") write(w, e.slot)
    else if (e.op == "pin" and READERS.contains(e.reader)) pin(w, e.reader, e.slot)
    else if (e.op == "drop" and READERS.contains(e.reader)) drop(w, e.reader)
    else if (e.op == "writeBack") writtenBack(w, e.slot)
    else if (e.op == "plan") plan(w)
    else if (e.op == "publish") publish(w)
    else if (e.op == "abandon") abandon(w)
    else if (e.op == "evict") evict(w, e.slot)
    else if (e.op == "load") load(w, e.slot)
    else if (e.op == "land") land(w)
    else if (e.op == "crash") crash(w)
    else w

  // Both pages of the version under `root` read the bytes written.
  pure def whole(w: St, root: Ref): bool = root == noRef or {
    val page = w.pages.get(root.slot)
    read(w, root) == page.crc and read(w, page.child) == w.pages.get(page.child.slot).crc
  }
  pure def pinnedReadsOwn(w: St): bool = READERS.forall(i => {
    val r = w.readers.get(i)
    r.open implies read(w, r.root) == r.saw and read(w, r.leaf) == r.sawLeaf
  })
  pure def neverAnothers(w: St): bool = READERS.forall(i => {
    val r = w.readers.get(i)
    Set(r.saw, 0).contains(read(w, r.root)) and Set(r.sawLeaf, 0).contains(read(w, r.leaf))
  })
  pure def recoverable(w: St): bool = whole(crash(w), w.index.root)
  pure def safe(w: St): bool = and {
    pinnedReadsOwn(w), neverAnothers(w), whole(w, w.head), recoverable(w),
  }

  var s: St
  action init = s' = LEAD.foldl(empty, (w, e) => advance(w, e))
  action step = {
    nondet op = Set("write", "pin", "drop", "writeBack", "plan", "publish", "abandon", "evict",
      "load", "land", "crash").oneOf()
    nondet slot = (-1).to(4).oneOf()
    nondet reader = READERS.oneOf()
    s' = advance(s, { op: op, slot: slot, reader: reader })
  }

  val Safe = safe(s)

  val reused = SLOTS.exists(k => k < s.slotCount and s.pages.get(k).live and s.pages.get(k).gen > 1)
  // A reader is still on an older version after a slot was reused.
  val witnessOutlived = reused and READERS.exists(i =>
    s.readers.get(i).open and s.readers.get(i).root != s.head)
  // A reference kept past its pin names a slot that holds a newer page.
  val witnessStale = READERS.exists(i => {
    val r = s.readers.get(i)
    r.root != noRef and r.root.slot < s.slotCount and s.pages.get(r.root.slot).live
      and s.pages.get(r.root.slot).gen > r.root.gen
  })
  // A crash opens on the version the manifest names, and one of its pages
  // is in a slot that was reused before the crash.
  val witnessRecovered = s.crashes == 1 and s.head != noRef and s.head == s.index.root
    and (s.head.gen > 1 or s.pages.get(s.head.slot).child.gen > 1)
  // Tail truncation advanced `minNewGen` and a later extension allocated above
  // the truncated tail at `minNewGen > 1`.
  val witnessTruncated = s.index.minNewGen > 1 and s.slotCount > s.index.slotCount
    and s.head != noRef and s.head.gen >= s.index.minNewGen
  // A page waits for its checkpoint to publish, and is refused to a writer.
  val witnessRetiring = s.planned and s.retiring.exists(k => not(linkable(s, refOf(s, k))))
  // A read comes back after its slot was given to another page.
  val witnessRaced = s.loading != noRef and s.loading.slot < s.slotCount
    and s.pages.get(s.loading.slot).live and s.pages.get(s.loading.slot).gen > s.loading.gen
}

module PinnedPages { import PinnedPageReuse(defect="none", LEAD=[]).* }
// The same rules, checked onward from deeper reachable states.
module AfterReplacing { import PageEvents.* import PinnedPageReuse(defect="none", LEAD=replaced).* }
module AfterPlanning { import PageEvents.* import PinnedPageReuse(defect="none", LEAD=planning).* }
module AfterReclaim { import PageEvents.* import PinnedPageReuse(defect="none", LEAD=reclaimed).* }
module AfterRace { import PageEvents.* import PinnedPageReuse(defect="none", LEAD=raced).* }
module AfterTruncation { import PageEvents.* import PinnedPageReuse(defect="none", LEAD=truncated).* }

module IgnoresPins { import PageEvents.* import PinnedPageReuse(defect="ignore-pins", LEAD=replaced).* }
module PinsRootOnly { import PageEvents.* import PinnedPageReuse(defect="pin-root-only", LEAD=replaced).* }
module IndexesUnwritten { import PinnedPageReuse(defect="index-unwritten", LEAD=[]).* }
module UnpinsSharedRoot { import PageEvents.* import PinnedPageReuse(defect="unpin-root", LEAD=replaced).* }
module RetiresBeforePublishing { import PageEvents.* import PinnedPageReuse(defect="retire-early", LEAD=planning).* }
module LinksRetiring { import PageEvents.* import PinnedPageReuse(defect="link-retiring", LEAD=planning).* }
module ReusesGeneration { import PageEvents.* import PinnedPageReuse(defect="same-generation", LEAD=reclaimed).* }
module DropsGenFloor { import PageEvents.* import PinnedPageReuse(defect="drop-gen-floor", LEAD=truncated).* }
module InstallsRetired { import PageEvents.* import PinnedPageReuse(defect="install-retired", LEAD=raced).* }

module PinnedPageReuseTrace {
  import PageEvents.*
  import PinnedPageReuse(defect="none", LEAD=[]) as Model

  // What each page read returned: its value, or 0 when it was refused, plus
  // the durable index's logical length and persisted generation floor.
  type State = {
    op: str, slot: int, reader: int, headSlot: int, headGen: int,
    indexSlots: int, minNewGen: int,
    root: int, leaf: int,
    root1: int, leaf1: int, root2: int, leaf2: int, arrived: int,
  }
  var model: Model::St
  var trace: State

  // The leaf under the live root `root`.
  pure def below(w: Model::St, root: Model::Ref): Model::Ref =
    if (root == Model::noRef) root else w.pages.get(root.slot).child
  pure def observe(before: Model::St, w: Model::St, o: Event): State = {
    op: o.op, slot: o.slot, reader: o.reader,
    headSlot: if (w.head == Model::noRef) 0 else w.head.slot, headGen: w.head.gen,
    indexSlots: w.index.slotCount, minNewGen: w.index.minNewGen,
    root: Model::read(w, w.head), leaf: Model::read(w, below(w, w.head)),
    root1: Model::read(w, w.readers.get(1).root), leaf1: Model::read(w, w.readers.get(1).leaf),
    root2: Model::read(w, w.readers.get(2).root), leaf2: Model::read(w, w.readers.get(2).leaf),
    arrived: if (o.op == "land" and Model::isLive(before, before.loading)) before.loaded.value else 0,
  }
  // The recorded store empties its cache before the read it holds back, and
  // a refused write or pin must change nothing.
  pure def taken(w: Model::St, o: Event): Model::St =
    if (o.op == "load") Model::advance(Model::evict(w, o.slot), o)
    else if (o.op == "refuse write") Model::advance(w, { ...o, op: "write" })
    else if (o.op == "refuse pin") Model::advance(w, { ...o, op: "pin" })
    else Model::advance(w, o)
  action start = all {
    model' = Model::empty,
    trace' = observe(Model::empty, Model::empty, on("open", -1)),
  }
  action init = start
  action step = all { model' = model, trace' = trace }
  action replay(o: State): bool = {
    val event = { op: o.op, slot: o.slot, reader: o.reader }
    val after = taken(model, event)
    all {
      (o.op == "refuse write" or o.op == "refuse pin") implies after == model,
      (o.op == "load") implies after.loading != Model::noRef,
      model' = after,
      trace' = observe(model, after, event),
    }
  }
  def matches(o: State): bool = trace == o and Model::safe(model)
}
