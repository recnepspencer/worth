/-!
# Lazy Cold-Paged Relational/Query Reopen Core Types & Pure Operations (Issue #692)

Defines the durable disk structures, WAL framing (`FrameStatus`, `WalOp`,
`sanitizeWal` matching Store `torn_tail.rs`), content-addressed
`ResidentPageCache` (`CacheKey = (rootEpoch, pageId)`, pinned cursor slots,
unpinned LRU eviction), and pure overlay/flush operations.

Note: `#610` owns sealed index root stamping against Store's durable basis;
this model intentionally omits any nominal `sealedIndexRoot` stub.
-/
namespace LazyColdReopen

/-- Integrity classification of one WAL frame (matching Store `torn_tail.rs`). -/
inductive FrameStatus where
  | clean
  | torn
  | corrupt
  deriving DecidableEq, Repr

/-- Mutation payload of one WAL frame: live put or tombstone delete. -/
inductive WalOp where
  | put (val : Nat)
  | del
  deriving DecidableEq, Repr

/-- One WAL tail frame carrying a monotonic `lsn`. -/
structure WalFrame where
  lsn : Nat
  key : Nat
  op : WalOp
  status : FrameStatus := .clean
  deriving DecidableEq, Repr

/-- One immutable checkpointed cold page stored on disk. -/
structure ColdPage where
  pageId : Nat
  val : Nat
  corrupt : Bool := false
  deriving DecidableEq, Repr

/-- Uncommitted Phase-1 checkpoint descriptor written before `PublishRoot`. -/
structure StagedCheckpoint where
  epoch : Nat
  coveredLsn : Nat
  deriving DecidableEq, Repr

/-- Durable on-disk state of a Home. -/
structure DiskHome where
  rootEpoch : Nat
  coveredWalLsn : Nat
  nextEpochAlloc : Nat
  nextWalLsn : Nat
  rootCorrupt : Bool
  coldRoots : List (Nat × List ColdPage)
  staged : Option StagedCheckpoint
  branchCount : Nat
  checkpointHistory : List Nat
  walTail : List WalFrame
  deriving DecidableEq, Repr

/-- Content-addressed immutable cache key `(rootEpoch, pageId)`. -/
structure CacheKey where
  rootEpoch : Nat
  pageId : Nat
  deriving DecidableEq, Repr

/-- One entry in `ResidentPageCache`, optionally pinned by a borrowed cursor. -/
structure CacheEntry where
  key : CacheKey
  val : Nat
  pinned : Bool := false
  deriving DecidableEq, Repr

/-- Fail-closed outcome of `open_directory`. -/
inductive OpenResult (α : Type) where
  | ok (state : α)
  | corruptRoot
  | corruptWal
  deriving DecidableEq, Repr

/-- Outcome of a point read. -/
inductive ReadResult where
  | found (v : Nat)
  | missing
  | corruptColdPage
  | budgetRefused
  deriving DecidableEq, Repr

/-- Associative lookup (head-most entry wins). -/
def lookupAssoc {κ α : Type} [DecidableEq κ] : List (κ × α) → κ → Option α
  | [], _ => none
  | (k', v) :: rest, k => if k' = k then some v else lookupAssoc rest k

/-- Remove all occurrences of key `k` from an associative list. -/
def eraseAssoc {κ α : Type} [DecidableEq κ] : List (κ × α) → κ → List (κ × α)
  | [], _ => []
  | (k', v) :: rest, k =>
    if k' = k then eraseAssoc rest k else (k', v) :: eraseAssoc rest k

/-- Insert/replace `(k, v)` at the front of an associative list. -/
def putAssoc {κ α : Type} [DecidableEq κ] (xs : List (κ × α)) (k : κ) (v : α) : List (κ × α) :=
  (k, v) :: eraseAssoc xs k

/-- Cold pages belonging to the currently published `rootEpoch`. -/
def DiskHome.currentColdPages (d : DiskHome) : List ColdPage :=
  (lookupAssoc d.coldRoots d.rootEpoch).getD []

/-- Lookup a cold page by `pageId`. -/
def lookupCold : List ColdPage → Nat → Option ColdPage
  | [], _ => none
  | p :: rest, k => if p.pageId = k then some p else lookupCold rest k

/-- Convert a cold page lookup into a `ReadResult` (fail-closed on corruption). -/
def coldReadResult (pages : List ColdPage) (k : Nat) : ReadResult :=
  match lookupCold pages k with
  | none => .missing
  | some p => if p.corrupt then .corruptColdPage else .found p.val

/-- Whether every frame in a WAL list has `status = .clean`. -/
def allClean : List WalFrame → Bool
  | [] => true
  | f :: rest => (f.status == .clean) && allClean rest

/-- Store `torn_tail.rs` WAL validation and terminal-tail truncation:
    - a single terminal `.torn` frame is truncated to the valid prefix;
    - any `.corrupt` frame or non-terminal `.torn` frame returns `none` (fail closed). -/
def sanitizeWal : List WalFrame → Option (List WalFrame)
  | [] => some []
  | [f] =>
    match f.status with
    | .clean => some [f]
    | .torn => some []
    | .corrupt => none
  | f :: g :: rest =>
    match f.status with
    | .clean =>
      match sanitizeWal (g :: rest) with
      | none => none
      | some tail => some (f :: tail)
    | .torn => none
    | .corrupt => none

/-- Frames strictly above the published WAL coverage floor `floor`. -/
def uncoveredWal (floor : Nat) (wal : List WalFrame) : List WalFrame :=
  wal.filter (fun f => floor < f.lsn)

/-- Highest LSN present in `wal`, or `floor` when empty. -/
def lastWalLsn (floor : Nat) : List WalFrame → Nat
  | [] => floor
  | f :: rest => lastWalLsn (max floor f.lsn) rest

/-- Apply one WAL operation to `hotOverlay` (`some v` = live put, `none` = tombstone). -/
def applyHotOp (acc : List (Nat × Option Nat)) (f : WalFrame) : List (Nat × Option Nat) :=
  match f.op with
  | .put v => putAssoc acc f.key (some v)
  | .del => putAssoc acc f.key none

/-- Replay a list of WAL frames in stream order into `hotOverlay`. -/
def replayWalGo (acc : List (Nat × Option Nat)) : List WalFrame → List (Nat × Option Nat)
  | [] => acc
  | f :: rest => replayWalGo (applyHotOp acc f) rest

/-- Replay only uncovered WAL frames (`lsn > floor`) into `hotOverlay`. -/
def replayWal (floor : Nat) (wal : List WalFrame) : List (Nat × Option Nat) :=
  replayWalGo [] (uncoveredWal floor wal)

/-- Flush `hotOverlay` into copy-on-write cold pages (tombstones delete cold entries). -/
def flushHotToCold (pages : List ColdPage) : List (Nat × Option Nat) → List ColdPage
  | [] => pages
  | (k, some v) :: rest =>
    let tailPages := flushHotToCold pages rest
    { pageId := k, val := v, corrupt := false } :: tailPages.filter (fun p => p.pageId != k)
  | (k, none) :: rest =>
    let tailPages := flushHotToCold pages rest
    tailPages.filter (fun p => p.pageId != k)

/-- Lookup a content-addressed cache entry by `CacheKey`. -/
def lookupCache : List CacheEntry → CacheKey → Option CacheEntry
  | [], _ => none
  | e :: rest, ck => if e.key = ck then some e else lookupCache rest ck

/-- Erase all entries matching `ck` from the resident cache. -/
def eraseCache : List CacheEntry → CacheKey → List CacheEntry
  | [], _ => []
  | e :: rest, ck => if e.key = ck then eraseCache rest ck else e :: eraseCache rest ck

/-- Number of currently pinned (cursor-borrowed) resident cache slots. -/
def pinnedCount (cache : List CacheEntry) : Nat :=
  (cache.filter (fun e => e.pinned)).length

/-- Evict the tail-most (LRU) unpinned resident cache entry; returns `none` iff
    all resident entries are pinned. -/
def evictOneUnpinnedLru : List CacheEntry → Option (List CacheEntry)
  | [] => none
  | e :: rest =>
    match evictOneUnpinnedLru rest with
    | some rest' => some (e :: rest')
    | none => if e.pinned then none else some rest

/-- Promote an existing entry `e` to MRU without changing cache length or pinned flags. -/
def promoteResident (cache : List CacheEntry) (e : CacheEntry) : List CacheEntry :=
  e :: eraseCache cache e.key

/-- Admit a clean faulted cold page under `cap`, evicting LRU unpinned if full,
    or returning `none` (budget refusal) when `cap < pinnedCount + 1`. -/
def admitResident (cap : Nat) (cache : List CacheEntry) (ck : CacheKey) (v : Nat) :
    Option (List CacheEntry) :=
  if cap = 0 then
    none
  else if cache.length < cap then
    some ({ key := ck, val := v, pinned := false } :: cache)
  else
    match evictOneUnpinnedLru cache with
    | some trimmed => some ({ key := ck, val := v, pinned := false } :: trimmed)
    | none => none

/-- Toggle the cursor-pin flag on a resident cache key. -/
def setCachePinned (cache : List CacheEntry) (ck : CacheKey) (flag : Bool) : List CacheEntry :=
  cache.map (fun e => if e.key = ck then { e with pinned := flag } else e)

end LazyColdReopen
