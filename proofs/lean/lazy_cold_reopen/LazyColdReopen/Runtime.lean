-- proof-mirror: crates/worth-relational-storage/src/storage/residency/cell/slot_demand.rs:90-137 sha256:0fd22c6901147d27528213e66872daad0a64c0678210c021e4b8475ca84a1160
-- proof-mirror: crates/worth-relational-storage/src/storage/residency/cell/slot_cache.rs:1-52 sha256:bfaa9581f7faee624e37035e409e1cf5a0e91c77876c7e67888837b457bbc245
import LazyColdReopen.Model

/-!
# Lazy & Eager Runtime Transitions and Invariants (Issue #692)

Defines `LazyRuntime`, `EagerRuntime`, `lazyOpen` / `eagerOpen`, `lazyRead` /
`eagerRead`, puts & tombstone deletes (`lazyMutate`), unpinned LRU eviction &
cursor pinning, staged 3-phase checkpoint (`WriteColdPages` -> `PublishRoot` ->
`TruncateWal`), operational traces (`TraceOp`), and the core invariants
(`CacheUniqueKeys`, `DiskValid`, `WellFormed`, `Lockstep`).
-/
namespace LazyColdReopen

/-- Lazy cold-paged runtime state (Relational + Query). -/
structure LazyRuntime where
  cap : Nat
  disk : DiskHome
  boundRootEpoch : Nat
  resident : List CacheEntry
  hotOverlay : List (Nat × Option Nat)
  openColdFaults : Nat
  deriving DecidableEq, Repr

/-- Eager full-Home reference runtime state. -/
structure EagerRuntime where
  disk : DiskHome
  rootEpoch : Nat
  fullState : List (Nat × ReadResult)
  deriving DecidableEq, Repr

/-- Hydrate all cold pages into a full-Home map (eager open work). -/
def hydrateColdPages : List ColdPage → List (Nat × ReadResult)
  | [] => []
  | p :: rest =>
    (p.pageId, if p.corrupt then .corruptColdPage else .found p.val) :: hydrateColdPages rest

/-- Apply WAL frames on top of a hydrated full-Home map. -/
def applyWalToFull (acc : List (Nat × ReadResult)) : List WalFrame → List (Nat × ReadResult)
  | [] => acc
  | f :: rest =>
    let res := match f.op with | .put v => .found v | .del => .missing
    applyWalToFull (putAssoc acc f.key res) rest

/-- Lazy `open_directory`: verify root, reject middle WAL corruption, truncate
    terminal torn WAL frame, replay uncovered WAL into `hotOverlay`, fault 0 cold pages. -/
def lazyOpen (cap : Nat) (disk : DiskHome) : OpenResult LazyRuntime :=
  if disk.rootCorrupt then
    .corruptRoot
  else
    match sanitizeWal disk.walTail with
    | none => .corruptWal
    | some validWal =>
      let cleanDisk : DiskHome := { disk with walTail := validWal, staged := none }
      .ok {
        cap := cap
        disk := cleanDisk
        boundRootEpoch := cleanDisk.rootEpoch
        resident := []
        hotOverlay := replayWal cleanDisk.coveredWalLsn validWal
        openColdFaults := 0
      }

/-- Eager reference `open_directory` over the exact same root + WAL sanitization. -/
def eagerOpen (disk : DiskHome) : OpenResult EagerRuntime :=
  if disk.rootCorrupt then
    .corruptRoot
  else
    match sanitizeWal disk.walTail with
    | none => .corruptWal
    | some validWal =>
      let cleanDisk : DiskHome := { disk with walTail := validWal, staged := none }
      .ok {
        disk := cleanDisk
        rootEpoch := cleanDisk.rootEpoch
        fullState := applyWalToFull (hydrateColdPages cleanDisk.currentColdPages)
          (uncoveredWal cleanDisk.coveredWalLsn validWal)
      }

/-- Lazy point read: consult `hotOverlay` (tombstones return `.missing` without
    cold fall-through), then content-addressed `resident[(boundRootEpoch, k)]`,
    else fault from `currentColdPages` (fail-closed on corrupt page or full-pinned budget). -/
def lazyRead (rt : LazyRuntime) (k : Nat) : LazyRuntime × ReadResult :=
  match lookupAssoc rt.hotOverlay k with
  | some (some v) => (rt, .found v)
  | some none => (rt, .missing)
  | none =>
    match lookupCache rt.resident { rootEpoch := rt.boundRootEpoch, pageId := k } with
    | some e => ({ rt with resident := promoteResident rt.resident e }, .found e.val)
    | none =>
      match lookupCold rt.disk.currentColdPages k with
      | none => (rt, .missing)
      | some p =>
        if p.corrupt then
          (rt, .corruptColdPage)
        else
          match admitResident rt.cap rt.resident { rootEpoch := rt.boundRootEpoch, pageId := k } p.val with
          | some res' => ({ rt with resident := res' }, .found p.val)
          | none => (rt, .budgetRefused)

/-- Eager reference point read. -/
def eagerRead (er : EagerRuntime) (k : Nat) : ReadResult :=
  match lookupAssoc er.fullState k with
  | some r => r
  | none => .missing

/-- Append a clean WAL frame (put or delete) with monotonic LSN. -/
def lazyMutate (rt : LazyRuntime) (k : Nat) (op : WalOp) : LazyRuntime :=
  let frame : WalFrame := { lsn := rt.disk.nextWalLsn, key := k, op := op, status := .clean }
  { rt with
    disk := { rt.disk with
      walTail := rt.disk.walTail ++ [frame]
      nextWalLsn := rt.disk.nextWalLsn + 1 }
    hotOverlay := applyHotOp rt.hotOverlay frame }

def eagerMutate (er : EagerRuntime) (k : Nat) (op : WalOp) : EagerRuntime :=
  let frame : WalFrame := { lsn := er.disk.nextWalLsn, key := k, op := op, status := .clean }
  let res := match op with | .put v => .found v | .del => .missing
  { er with
    disk := { er.disk with
      walTail := er.disk.walTail ++ [frame]
      nextWalLsn := er.disk.nextWalLsn + 1 }
    fullState := putAssoc er.fullState k res }

/-- Explicit LRU eviction of one unpinned clean cold page (never touches `hotOverlay`). -/
def lazyEvictLru (rt : LazyRuntime) : LazyRuntime :=
  match evictOneUnpinnedLru rt.resident with
  | some res' => { rt with resident := res' }
  | none => rt

/-- Pin or unpin a resident page key (cursor borrow). -/
def lazySetPinned (rt : LazyRuntime) (ck : CacheKey) (flag : Bool) : LazyRuntime :=
  { rt with resident := setCachePinned rt.resident ck flag }

/-- Staged Checkpoint Phase 1: write copy-on-write cold pages into `nextEpochAlloc`
    without publishing the root yet (crashable window). -/
def diskWriteColdPages (d : DiskHome) : DiskHome :=
  match d.staged with
  | some _ => d
  | none =>
    let newEpoch := d.nextEpochAlloc
    let targetLsn := lastWalLsn d.coveredWalLsn d.walTail
    let overlay := replayWal d.coveredWalLsn d.walTail
    let nextCold := flushHotToCold d.currentColdPages overlay
    { d with
      coldRoots := putAssoc d.coldRoots newEpoch nextCold
      nextEpochAlloc := newEpoch + 1
      staged := some { epoch := newEpoch, coveredLsn := targetLsn } }

def lazyWriteColdPages (rt : LazyRuntime) : LazyRuntime :=
  { rt with disk := diskWriteColdPages rt.disk }

def eagerWriteColdPages (er : EagerRuntime) : EagerRuntime :=
  { er with disk := diskWriteColdPages er.disk }

/-- Staged Checkpoint Phase 2: atomically publish staged root and WAL coverage floor.
    WAL is NOT truncated yet; `resident` needs NO invalidation because keys carry `rootEpoch`. -/
def diskPublishRoot (d : DiskHome) : DiskHome :=
  match d.staged with
  | none => d
  | some st =>
    { d with
      rootEpoch := st.epoch
      coveredWalLsn := st.coveredLsn
      staged := none
      checkpointHistory := d.rootEpoch :: d.checkpointHistory }

def lazyPublishRoot (rt : LazyRuntime) : LazyRuntime :=
  let nextDisk := diskPublishRoot rt.disk
  { rt with
    disk := nextDisk
    boundRootEpoch := nextDisk.rootEpoch
    hotOverlay := replayWal nextDisk.coveredWalLsn nextDisk.walTail }

def eagerPublishRoot (er : EagerRuntime) : EagerRuntime :=
  let nextDisk := diskPublishRoot er.disk
  { disk := nextDisk
    rootEpoch := nextDisk.rootEpoch
    fullState := applyWalToFull (hydrateColdPages nextDisk.currentColdPages)
      (uncoveredWal nextDisk.coveredWalLsn nextDisk.walTail) }

/-- Staged Checkpoint Phase 3: truncate WAL frames covered by `coveredWalLsn`. -/
def diskTruncateWal (d : DiskHome) : DiskHome :=
  { d with walTail := uncoveredWal d.coveredWalLsn d.walTail }

def lazyTruncateWal (rt : LazyRuntime) : LazyRuntime :=
  { rt with disk := diskTruncateWal rt.disk }

def eagerTruncateWal (er : EagerRuntime) : EagerRuntime :=
  { er with disk := diskTruncateWal er.disk }

/-- Runtime operations for trace-level induction (including staged checkpoint crash windows). -/
inductive TraceOp where
  | read (k : Nat)
  | write (k v : Nat)
  | delete (k : Nat)
  | evictLru
  | pin (ck : CacheKey)
  | unpin (ck : CacheKey)
  | writeColdPages
  | publishRoot
  | truncateWal
  | crashAndReopen
  deriving DecidableEq, Repr

def lazyStep (rt : LazyRuntime) : TraceOp → LazyRuntime
  | .read k => (lazyRead rt k).1
  | .write k v => lazyMutate rt k (.put v)
  | .delete k => lazyMutate rt k .del
  | .evictLru => lazyEvictLru rt
  | .pin ck => lazySetPinned rt ck true
  | .unpin ck => lazySetPinned rt ck false
  | .writeColdPages => lazyWriteColdPages rt
  | .publishRoot => lazyPublishRoot rt
  | .truncateWal => lazyTruncateWal rt
  | .crashAndReopen =>
    match lazyOpen rt.cap rt.disk with
    | .ok rt' => rt'
    | _ => rt

def eagerStep (er : EagerRuntime) : TraceOp → EagerRuntime
  | .read _ => er
  | .write k v => eagerMutate er k (.put v)
  | .delete k => eagerMutate er k .del
  | .evictLru => er
  | .pin _ => er
  | .unpin _ => er
  | .writeColdPages => eagerWriteColdPages er
  | .publishRoot => eagerPublishRoot er
  | .truncateWal => eagerTruncateWal er
  | .crashAndReopen =>
    match eagerOpen er.disk with
    | .ok er' => er'
    | _ => er

def lazyRun (rt : LazyRuntime) : List TraceOp → LazyRuntime
  | [] => rt
  | op :: ops => lazyRun (lazyStep rt op) ops

def eagerRun (er : EagerRuntime) : List TraceOp → EagerRuntime
  | [] => er
  | op :: ops => eagerRun (eagerStep er op) ops

/-- All keys in `resident` are distinct (ensures length-preserving promotion). -/
def CacheUniqueKeys : List CacheEntry → Prop
  | [] => True
  | e :: rest => lookupCache rest e.key = none ∧ CacheUniqueKeys rest

/-- Structural invariant on `DiskHome` for monotonic LSNs and valid staged checkpoints. -/
structure DiskValid (d : DiskHome) : Prop where
  rootClean : d.rootCorrupt = false
  walClean : allClean d.walTail = true
  lsnsBelowNext : ∀ f ∈ d.walTail, f.lsn < d.nextWalLsn
  floorBelowNext : d.coveredWalLsn < d.nextWalLsn
  nextEpochFresh : ∀ ep pages, (ep, pages) ∈ d.coldRoots → ep < d.nextEpochAlloc
  rootEpochLtAlloc : d.rootEpoch < d.nextEpochAlloc
  stagedValid : ∀ st, d.staged = some st →
    d.coveredWalLsn ≤ st.coveredLsn ∧
    st.coveredLsn < d.nextWalLsn ∧
    st.epoch ≠ d.rootEpoch ∧
    lookupAssoc d.coldRoots st.epoch =
      some (flushHotToCold d.currentColdPages
        (replayWal d.coveredWalLsn (d.walTail.filter (fun f => decide (f.lsn ≤ st.coveredLsn))))) ∧
    (∀ f1 f2 xs ys zs, d.walTail = xs ++ [f1] ++ ys ++ [f2] ++ zs →
      st.coveredLsn < f1.lsn → st.coveredLsn < f2.lsn)

/-- Core structural invariant of a valid open `LazyRuntime`. -/
structure WellFormed (rt : LazyRuntime) : Prop where
  diskValid : DiskValid rt.disk
  residentBounded : rt.resident.length ≤ rt.cap
  residentUnique : CacheUniqueKeys rt.resident
  cacheMatchesCold : ∀ e, lookupCache rt.resident e.key = some e →
    ∃ pages, lookupAssoc rt.disk.coldRoots e.key.rootEpoch = some pages ∧
      coldReadResult pages e.key.pageId = .found e.val
  hotMatchesWal : rt.hotOverlay = replayWal rt.disk.coveredWalLsn rt.disk.walTail
  rootAligned : rt.boundRootEpoch = rt.disk.rootEpoch
  zeroOpenFaults : rt.openColdFaults = 0

/-- Lockstep agreement invariant between `LazyRuntime` and `EagerRuntime`. -/
structure Lockstep (rt : LazyRuntime) (er : EagerRuntime) : Prop where
  wf : WellFormed rt
  sameDisk : rt.disk = er.disk
  eagerRoot : er.rootEpoch = er.disk.rootEpoch
  eagerMatchesDisk : ∀ k, eagerRead er k =
    match lookupAssoc (replayWal er.disk.coveredWalLsn er.disk.walTail) k with
    | some (some v) => .found v
    | some none => .missing
    | none => coldReadResult er.disk.currentColdPages k

end LazyColdReopen
