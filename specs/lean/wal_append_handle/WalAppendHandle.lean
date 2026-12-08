/-
Cached WAL append handle and reused managed-mutation workers.

Mirrors
  workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/
    artifact_tree/append_handle.rs   `take`, `restore`, `invalidate`, `invalidate_related`,
                                     `seal`, `keys_related`            -> `lookup`, `admission`
    artifact_tree/artifact_append.rs `append_artifact_exact_at` and the
                                     `append_payload_exact_at` it shares
                                     with the sealed WAL frame append -> `stepC` (`append`)
    artifact_tree/publication_effect/execution/file_synchronization.rs
                                     `synchronize_file_observed`      -> `stepC` (`sync`)
    media_owner.rs                   `begin_mutation` / `begin_namespace_mutation` (close
                                     whatever is cached), `begin_artifact_mutation` /
                                     `begin_artifact_namespace_mutation` (close a handle
                                     related to a named path), `invalidate_mutation_authority`
                                     (seals the cache), `begin_artifact_append_mutation` -> `admission`
  workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/lifecycle/
    managed_work/worker_pool.rs      `dispatch`, `park`               -> `dispatch`, `finish`
    managed_work/worker.rs           `WorkerSettlement::drop`       -> `panicJob`
  workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/
    allocation/batch_reservation.rs `reserve_batch`                 -> `BatchCapacity.reserve`

Media. A path is the list of components of a coordination key below the
artifact tree root; it names a file identity, and a file has a length. A
remove or rename of a path also moves every name below it, so a directory
operation is the same operation on a shorter path. The uncached reference
(`stepR`) opens the directory and the file, duplicates the handle and queries
its identity on every append and sync. The cached step (`stepC`) keeps the
handle of the last completed append: an append or sync hitting it skips all
four, a sync of any other artifact opens its own and leaves the slot alone.
An admitted mutation that names paths (remove, rename, truncate, create)
closes the handle first (`admission`) only when one of its paths is related to
the cached path (equal, or one names a directory above the other): its effect
cannot change the file an unrelated path names. A mutation admitted without
paths, a failed or indeterminate append, lost ownership and close always
close it first.

Rust compares keys by `keys_related`, which over-approximates `related`: any
key holding a non-ASCII byte or `~` (a possible 8.3 short name) is related to
every key, and ASCII case is ignored, so two spellings of one file on a
case-insensitive or short-name filesystem are always related.

  * `stepC_inv`: the slot only ever holds the file its path currently names;
  * `run_equiv`: cached and uncached runs write the same bytes to the same
    file identities at the same offsets and leave the same filesystem;
  * `effect_frame`: a mutation leaves the name of every path unrelated to all
    of its paths unchanged;
  * `mutation_sees_no_open_handle`, `related_mutation_empties_slot`,
    `unscoped_ops_empty_slot`: every effect reaches the filesystem with no
    handle open on a path related to one it names, so no stale handle is
    written and no open handle blocks a delete or rename;
  * `unrelated_path_preserves_handle`, `unrelated_mutation_keeps_append_warm`,
    `sync_keeps_handle`: a mutation of unrelated paths, and a sync of any
    artifact, keep the handle, and the next append of the cached path opens
    nothing;
  * `warm_append_cost`, `warm_run_cost`, `cold_then_warm_cost`: a warm append
    performs 0 directory opens, 0 file opens and 0 handle duplications;
    one cold append then any number of warm sequential appends cost exactly
    one of each;
  * `vectorTrace_opens`, `vectorTrace_slot`, `vectorTrace_writes`: the decided
    trace the Rust court `append_handle_reproduces_the_lean_model_vectors`
    replays.

Workers. `parked = free + queued`: a job is queued only when a parked worker
is free to take it, so no job waits behind a running one.

  * `dispatch_inv`, `pickup_inv`, `finish_inv`, `stop_inv`: the invariant;
  * `finish_bounded`: at most `maxParked` workers stay parked;
  * `warm_mutation_spawns_nothing`, `warm_mutations_spawn_nothing`: a warm
    pool runs any number of sequential mutations with 0 thread spawns;
  * `stopped_pool_drains`: after stop, finishing every running job and
    releasing every parked worker leaves no thread.
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/artifact_tree/append_handle.rs:73-197 sha256:68fca0c2b3430b8a3e83787cf846b2b286be9fae5c14f43b094c5d2d1b21d86f
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/artifact_tree/artifact_append.rs:77-149 sha256:2c81334a9168352142e82687bd42f25310e679922fdaea21da5c9d6dac406139
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/artifact_tree/publication_effect/execution/file_synchronization.rs:40-79 sha256:1c29bf2db0ea92ab8ed08934f9b490e44cbc41cdd1f9ff9e38cd7e606cbdbfc0
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/media_owner.rs:107-138 sha256:7e177751a7e6ef04c49b6ff21456e82c27858d74377f3db4f2f60a13a87a91af
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/media_owner.rs:273-297 sha256:2439a4afe13c295aef5b3dafe40cf21906424d137b83f77f403ea85040e05595
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/media_owner/artifact_reservations.rs:12-57 sha256:309bec20453bf87e468762ac3da48cfd2fb055920789c0f178bf1829ca7f2b04
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/lifecycle/managed_work/worker_pool.rs:45-146 sha256:2b57003f3f71d3f62308d336ac08b9215b9e54283031eee5e2de0a45f4167795
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/lifecycle/managed_work.rs:153-191 sha256:4740ade838cf301f3affc73293217f70955b32359dc593f413ab5777e451cf85
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/lifecycle/managed_work.rs:194-212 sha256:9899866c6d705c949e1c86d92bf368cad31f6fda2d375c99b2c3771a92fff100
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/lifecycle/managed_work/worker.rs:6-53 sha256:f3517f3ce396803e4a519b8cb9ce42a80c2a47bc11ddb824ad4dfa3962d8721b
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/lifecycle/managed_work/worker.rs:79-107 sha256:8ab27dda99e50e5f07bbefcd8e016e5bb5c7a1ce31963703aa89f18204339eb0
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/allocation/batch_reservation.rs:7-63 sha256:f5c136119a61a26cb6d8d9f0bd9b8e70a2d3a13a60805c7a56a41f66144fccc8
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/allocation.rs:338-347 sha256:cfc16f20911f70d3462e2a04443abc9d120b2770cc14577293d3bc3c272794c7
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/reservation.rs:89-102 sha256:ae8ac3bb535cf400bba100d0482693249ecf310c8f9ab2862a30bc337cf2a82e
namespace WalAppendHandle

/-! ## Media -/

/-- The components of a coordination key below the artifact tree root. -/
abbrev Path := List Nat

/-- `isPrefix k q`: `k` is `q` or names a directory above it. -/
def isPrefix : Path → Path → Bool
  | [], _ => true
  | _ :: _, [] => false
  | a :: as, b :: bs => a == b && isPrefix as bs

/-- `keys_related`: one path is the other or names a directory above it. -/
def related (k q : Path) : Bool := isPrefix k q || isPrefix q k

theorem isPrefix_refl : ∀ p : Path, isPrefix p p = true
  | [] => rfl
  | a :: as => by simp [isPrefix, isPrefix_refl as]

theorem related_self (p : Path) : related p p = true := by simp [related, isPrefix_refl]

structure Fs where
  name : Path → Option Nat
  len : Nat → Nat

structure Cached where
  path : Path
  file : Nat

structure Cost where
  dirOpens : Nat
  fileOpens : Nat
  dups : Nat
  deriving DecidableEq, Repr

def Cost.open1 (c : Cost) : Cost := ⟨c.dirOpens + 1, c.fileOpens + 1, c.dups + 1⟩

/-- One write: file identity, offset, byte count. -/
abbrev Write := Nat × Nat × Nat

inductive Op where
  | append (path : Path) (offset bytes : Nat)
  | sync (path : Path)
  /-- Removes the file or directory `path` names, with every name below it. -/
  | remove (path : Path)
  /-- Moves the file or directory `src` names, with every name below it, over `dst`. -/
  | rename (src dst : Path)
  | truncate (path : Path) (keep : Nat)
  | create (path : Path) (file : Nat)
  /-- A failed or indeterminate append: `landed` bytes may be written. -/
  | ioError (path : Path) (landed : Nat)
  /-- A mutation admitted without paths, with any effect. -/
  | unscoped (eff : Fs → Fs)
  | close

def setName (fs : Fs) (path : Path) (file : Option Nat) : Fs :=
  { fs with name := fun q => if q = path then file else fs.name q }

def setLen (fs : Fs) (file n : Nat) : Fs :=
  { fs with len := fun g => if g = file then n else fs.len g }

/-- Every name at or below `p` goes. -/
def removeTree (fs : Fs) (p : Path) : Fs :=
  { fs with name := fun q => if isPrefix p q then none else fs.name q }

/-- Names at or below `d` become those at or below `s`; those at or below `s` go. -/
def renameTree (fs : Fs) (s d : Path) : Fs :=
  { fs with name := fun q =>
    if isPrefix d q then fs.name (s ++ q.drop d.length)
    else if isPrefix s q then none
    else fs.name q }

/-- The filesystem effect of every operation other than append and sync. -/
def effect (fs : Fs) : Op → Fs
  | .remove p => removeTree fs p
  | .rename s d => renameTree fs s d
  | .truncate p k => match fs.name p with
    | some f => setLen fs f (min k (fs.len f))
    | none => fs
  | .create p f => setLen (setName fs p (some f)) f 0
  | .ioError p k => match fs.name p with
    | some f => setLen fs f (fs.len f + k)
    | none => fs
  | .unscoped eff => eff fs
  | _ => fs

/-- The paths a mutation is admitted with; `none` closes whatever is cached. -/
def scope : Op → Option (List Path)
  | .remove p => some [p]
  | .rename s d => some [s, d]
  | .truncate p _ => some [p]
  | .create p _ => some [p]
  | _ => none

/-- `slot` lists the cached handles, least recently used first. -/
structure St where
  fs : Fs
  slot : Option Cached
  cost : Cost
  writes : List Write

/-- `invalidate`: the epoch advances and the cached file closes. -/
def invalidate (s : St) : St := { s with slot := none }

/-- The cached handle survives admission only when every named path is unrelated to it. -/
def keeps (s : St) (op : Op) : Bool :=
  match s.slot, scope op with
  | some c, some ks => ks.all (fun k => !related k c.path)
  | _, _ => false

/-- `begin_*_mutation`: close the handle unless `keeps` (`invalidate_related`);
a mutation without paths always closes it (`invalidate`). -/
def admission (s : St) (op : Op) : St := if keeps s op then s else invalidate s

/-- Admission first, then the effect. -/
def mutate (s : St) (op : Op) : St :=
  let s' := admission s op
  { s' with fs := effect s'.fs op }

/-- `take` + cold open: a hit costs nothing; a miss opens and charges. -/
def lookup (s : St) (p : Path) : Option Nat × Cost :=
  match s.slot with
  | some c => if c.path = p then (some c.file, s.cost) else (s.fs.name p, s.cost.open1)
  | none => (s.fs.name p, s.cost.open1)

/-- The handle left cached when `p`'s is taken and not returned. -/
def untaken (s : St) (p : Path) : Option Cached :=
  match s.slot with
  | some c => if c.path = p then none else some c
  | none => none

/-- A completed append caches its handle; a failed one closes the handle it
took. A synchronization never changes what is cached: a hit returns the
handle it took, a miss closes the one it opened. -/
def stepC (s : St) : Op → St
  | .append p o b =>
    match lookup s p with
    | (some f, cost) =>
      if s.fs.len f = o then
        { fs := setLen s.fs f (o + b), slot := some ⟨p, f⟩, cost := cost,
          writes := s.writes ++ [(f, o, b)] }
      else { s with slot := untaken s p, cost := cost }
    | (none, cost) => { s with slot := untaken s p, cost := cost }
  | .sync p => { s with cost := (lookup s p).2 }
  | op => mutate s op

/-- Open per operation: the behaviour before the cache. -/
structure RSt where
  fs : Fs
  writes : List Write

def stepR (r : RSt) : Op → RSt
  | .append p o b =>
    match r.fs.name p with
    | some f =>
      if r.fs.len f = o then { fs := setLen r.fs f (o + b), writes := r.writes ++ [(f, o, b)] }
      else r
    | none => r
  | .sync _ => r
  | op => { r with fs := effect r.fs op }

def runC (s : St) : List Op → St
  | [] => s
  | op :: ops => runC (stepC s op) ops

def runR (r : RSt) : List Op → RSt
  | [] => r
  | op :: ops => runR (stepR r op) ops

/-- The slot holds only the file its path names now. -/
def Inv (s : St) : Prop := ∀ c, s.slot = some c → s.fs.name c.path = some c.file

theorem lookup_file (s : St) (p : Path) (h : Inv s) : (lookup s p).1 = s.fs.name p := by
  unfold lookup
  cases hs : s.slot with
  | none => rfl
  | some c =>
    by_cases hp : c.path = p
    · simp only [hp, ↓reduceIte]; rw [← hp]; exact (h c hs).symm
    · simp [hp]

theorem untaken_sub (s : St) (p : Path) (c : Cached) (h : untaken s p = some c) :
    s.slot = some c := by
  unfold untaken at h
  cases hs : s.slot with
  | none => rw [hs] at h; simp at h
  | some d =>
    rw [hs] at h
    by_cases hp : d.path = p
    · simp [hp] at h
    · simpa [hp] using h

theorem setLen_name (fs : Fs) (f n : Nat) : (setLen fs f n).name = fs.name := rfl

/-- A mutation leaves the name of every path unrelated to all its paths unchanged. -/
theorem effect_frame (fs : Fs) (op : Op) (ks : List Path) (q : Path)
    (hs : scope op = some ks) (hq : ks.all (fun k => !related k q) = true) :
    (effect fs op).name q = fs.name q := by
  cases op with
  | remove p =>
    simp only [scope, Option.some.injEq] at hs; subst hs
    simp only [List.all_cons, List.all_nil, Bool.and_true, Bool.not_eq_true', related,
      Bool.or_eq_false_iff] at hq
    simp [effect, removeTree, hq.1]
  | rename src dst =>
    simp only [scope, Option.some.injEq] at hs; subst hs
    simp only [List.all_cons, List.all_nil, Bool.and_true, Bool.and_eq_true, Bool.not_eq_true',
      related, Bool.or_eq_false_iff] at hq
    simp [effect, renameTree, hq.1.1, hq.2.1]
  | truncate p k =>
    simp only [effect]
    cases fs.name p <;> rfl
  | create p f =>
    simp only [scope, Option.some.injEq] at hs; subst hs
    simp only [List.all_cons, List.all_nil, Bool.and_true, Bool.not_eq_true'] at hq
    have hne : q ≠ p := by
      intro he; subst he; rw [related_self] at hq; exact absurd hq (by decide)
    simp [effect, setLen, setName, hne]
  | append _ _ _ | sync _ | ioError _ _ | unscoped _ | close => simp [scope] at hs

theorem admission_fs (s : St) (op : Op) : (admission s op).fs = s.fs := by
  unfold admission; split <;> rfl

theorem admission_writes (s : St) (op : Op) : (admission s op).writes = s.writes := by
  unfold admission; split <;> rfl

theorem admission_cost (s : St) (op : Op) : (admission s op).cost = s.cost := by
  unfold admission; split <;> rfl

/-- A handle open when an effect lands is unrelated to every path it names;
a mutation without paths lands with nothing open. -/
theorem mutation_sees_no_open_handle (s : St) (op : Op) (c : Cached)
    (hc : (admission s op).slot = some c) :
    ∃ ks, scope op = some ks ∧ ks.all (fun k => !related k c.path) = true := by
  unfold admission at hc
  by_cases hk : keeps s op
  · simp only [hk, ↓reduceIte] at hc
    unfold keeps at hk
    rw [hc] at hk
    cases hsc : scope op with
    | none => rw [hsc] at hk; simp at hk
    | some ks => rw [hsc] at hk; exact ⟨ks, rfl, hk⟩
  · simp [hk, invalidate] at hc

theorem mutate_inv (s : St) (op : Op) (h : Inv s) : Inv (mutate s op) := by
  intro c hc
  simp only [mutate] at hc ⊢
  obtain ⟨ks, hsc, hu⟩ := mutation_sees_no_open_handle s op c hc
  rw [effect_frame _ op ks c.path hsc hu, admission_fs]
  unfold admission at hc
  split at hc
  · exact h c hc
  · simp [invalidate] at hc

theorem stepC_inv (s : St) (op : Op) (h : Inv s) : Inv (stepC s op) := by
  cases op with
  | append p o b =>
    have hl := lookup_file s p h
    simp only [stepC]
    revert hl
    cases lookup s p with
    | mk file cost =>
      cases file with
      | none => intro _ c hc; exact h c (untaken_sub s p c hc)
      | some f =>
        intro hl
        by_cases ho : s.fs.len f = o
        · simp only [ho, ↓reduceIte]
          intro c hc
          simp only [Option.some.injEq] at hc
          subst hc
          simpa [setLen] using hl.symm
        · simp only [ho, ↓reduceIte]
          intro c hc; exact h c (untaken_sub s p c hc)
  | sync p => exact h
  | remove _ | rename _ _ | truncate _ _ | create _ _ | ioError _ _ | unscoped _ | close =>
    exact mutate_inv s _ h

/-- Cached and uncached steps agree on the filesystem and the writes. -/
theorem step_equiv (s : St) (op : Op) (h : Inv s) :
    (stepC s op).fs = (stepR ⟨s.fs, s.writes⟩ op).fs ∧
    (stepC s op).writes = (stepR ⟨s.fs, s.writes⟩ op).writes := by
  cases op with
  | append p o b =>
    have hl := lookup_file s p h
    simp only [stepC, stepR]
    revert hl
    cases lookup s p with
    | mk file cost =>
      intro hl
      simp only at hl
      rw [← hl]
      cases file with
      | none => exact ⟨rfl, rfl⟩
      | some f => by_cases ho : s.fs.len f = o <;> simp [ho]
  | sync p => exact ⟨rfl, rfl⟩
  | remove _ | rename _ _ | truncate _ _ | create _ _ | ioError _ _ | unscoped _ | close =>
    exact ⟨by simp [stepC, stepR, mutate, admission_fs], by simp [stepC, stepR, mutate, admission_writes]⟩

theorem run_equiv (ops : List Op) (s : St) (h : Inv s) :
    (runC s ops).fs = (runR ⟨s.fs, s.writes⟩ ops).fs ∧
    (runC s ops).writes = (runR ⟨s.fs, s.writes⟩ ops).writes := by
  induction ops generalizing s with
  | nil => exact ⟨rfl, rfl⟩
  | cons op ops ih =>
    have ⟨hf, hw⟩ := step_equiv s op h
    have := ih (stepC s op) (stepC_inv s op h)
    simp only [runC, runR]
    rw [hf, hw] at this
    exact this

/-- From an empty slot (open, recovery, reopen) the runs agree. -/
theorem cold_run_equiv (ops : List Op) (fs : Fs) (cost : Cost) (w : List Write) :
    (runC ⟨fs, none, cost, w⟩ ops).fs = (runR ⟨fs, w⟩ ops).fs ∧
    (runC ⟨fs, none, cost, w⟩ ops).writes = (runR ⟨fs, w⟩ ops).writes :=
  run_equiv ops _ (fun c hc => by simp at hc)

/-- Every write of a cached run goes to the file its path names at that step. -/
theorem append_targets_current_file (s : St) (p : Path) (o b : Nat) (h : Inv s)
    (w : Write) (hw : (stepC s (.append p o b)).writes = s.writes ++ [w]) :
    s.fs.name p = some w.1 := by
  have hl := lookup_file s p h
  simp only [stepC] at hw
  revert hw hl
  cases lookup s p with
  | mk file cost =>
    cases file with
    | none => intro hw; simp at hw
    | some f =>
      intro hw hl
      by_cases ho : s.fs.len f = o
      · simp only [ho, ↓reduceIte, List.append_cancel_left_eq, List.cons.injEq, and_true] at hw
        subst hw; exact hl.symm
      · simp [ho] at hw

/-- A mutation naming a path related to the cached one closes it first. -/
theorem related_mutation_empties_slot (s : St) (op : Op) (c : Cached) (ks : List Path)
    (k : Path) (hs : s.slot = some c) (hsc : scope op = some ks) (hk : k ∈ ks)
    (hr : related k c.path = true) : (admission s op).slot = none := by
  have hnk : keeps s op = false := by
    simp only [keeps, hs, hsc]
    cases hall : ks.all (fun k => !related k c.path) with
    | false => rfl
    | true =>
      have := List.all_eq_true.mp hall k hk
      simp [hr] at this
  simp [admission, hnk, invalidate]

/-- Mutations admitted without paths, failed appends and close close the handle. -/
theorem unscoped_ops_empty_slot (s : St) (op : Op) (h : scope op = none) :
    (admission s op).slot = none := by
  have hnk : keeps s op = false := by
    unfold keeps; cases s.slot <;> simp [h]
  simp [admission, hnk, invalidate]

/-- A mutation of paths unrelated to the cached one keeps it open at no cost. -/
theorem unrelated_path_preserves_handle (s : St) (op : Op) (c : Cached) (ks : List Path)
    (hs : s.slot = some c) (hsc : scope op = some ks)
    (hu : ks.all (fun k => !related k c.path) = true) :
    (stepC s op).slot = some c ∧ (stepC s op).cost = s.cost ∧
      (stepC s op).fs.name c.path = s.fs.name c.path := by
  have hk : keeps s op = true := by simp only [keeps, hs, hsc]; exact hu
  have hm : stepC s op = mutate s op := by
    cases op <;> simp [scope] at hsc <;> rfl
  rw [hm]
  refine ⟨by simp [mutate, admission, hk, hs], by simp [mutate, admission_cost], ?_⟩
  simp only [mutate]
  rw [effect_frame _ op ks c.path hsc hu, admission_fs]

/-- A synchronization, of the cached artifact or any other, never changes
what is cached: a checkpoint synchronizing other artifacts keeps the
segment's handle. -/
theorem sync_keeps_handle (s : St) (p : Path) : (stepC s (.sync p)).slot = s.slot := rfl

/-- A failed or denied append closes the handle it took and keeps any other. -/
theorem failed_append_closes_taken_handle (s : St) (p : Path) (o b : Nat)
    (h : (stepC s (.append p o b)).writes = s.writes) :
    (stepC s (.append p o b)).slot = untaken s p := by
  simp only [stepC] at h ⊢
  revert h
  cases lookup s p with
  | mk file cost =>
    cases file with
    | none => intro _; rfl
    | some f =>
      by_cases ho : s.fs.len f = o
      · simp [ho]
      · simp [ho]

/-- A warm append opens nothing, duplicates nothing and queries no identity. -/
theorem warm_append_cost (s : St) (p : Path) (f o b : Nat) (hs : s.slot = some ⟨p, f⟩)
    (hl : s.fs.len f = o) :
    (stepC s (.append p o b)).cost = s.cost ∧ (stepC s (.append p o b)).slot = some ⟨p, f⟩ ∧
    (stepC s (.append p o b)).fs.len f = o + b := by
  simp [stepC, lookup, hs, hl, setLen]

/-- After a mutation of unrelated paths the next append of the cached path is warm. -/
theorem unrelated_mutation_keeps_append_warm (s : St) (op : Op) (c : Cached) (ks : List Path)
    (o b : Nat) (hs : s.slot = some c) (hsc : scope op = some ks)
    (hu : ks.all (fun k => !related k c.path) = true) (hl : (stepC s op).fs.len c.file = o) :
    (stepC (stepC s op) (.append c.path o b)).cost = s.cost := by
  obtain ⟨hslot, hcost, _⟩ := unrelated_path_preserves_handle s op c ks hs hsc hu
  rw [← hcost]
  exact (warm_append_cost (stepC s op) c.path c.file o b hslot hl).1

/-- `n` sequential appends of sizes `bs` starting at offset `o`. -/
def seqAppends (p : Path) (o : Nat) : List Nat → List Op
  | [] => []
  | b :: bs => .append p o b :: seqAppends p (o + b) bs

theorem warm_run_cost (bs : List Nat) (s : St) (p : Path) (f o : Nat)
    (hs : s.slot = some ⟨p, f⟩) (hl : s.fs.len f = o) :
    (runC s (seqAppends p o bs)).cost = s.cost := by
  induction bs generalizing s o with
  | nil => rfl
  | cons b bs ih =>
    have ⟨hc, hslot, hlen⟩ := warm_append_cost s p f o b hs hl
    simp only [seqAppends, runC]
    rw [ih (stepC s (.append p o b)) (o + b) hslot hlen, hc]

/-- One cold append, then any warm sequential appends: one open of each kind. -/
theorem cold_then_warm_cost (bs : List Nat) (s : St) (p : Path) (f o b : Nat)
    (hs : s.slot = none) (hn : s.fs.name p = some f) (hl : s.fs.len f = o) :
    (runC s (seqAppends p o (b :: bs))).cost = s.cost.open1 := by
  have hstep : stepC s (.append p o b) =
      { fs := setLen s.fs f (o + b), slot := some ⟨p, f⟩, cost := s.cost.open1,
        writes := s.writes ++ [(f, o, b)] } := by
    simp [stepC, lookup, hs, hn, hl]
  simp only [seqAppends, runC, hstep]
  exact warm_run_cost bs _ p f (o + b) rfl (by simp [setLen])

/-! ### Decided vector: the Rust court replays this trace. -/

/-- `families/wal/00000001.wal`, its sibling segment and a data file elsewhere. -/
def segment : Path := [1, 1]
def sibling : Path := [1, 2]
def dataFile : Path := [2, 1]

/-- The segment names file 7 holding its 4-byte head. -/
def vectorFs : Fs :=
  ⟨fun p => if p = segment then some 7 else none, fun g => if g = 7 then 4 else 0⟩

def vectorTrace : List Op :=
  [.append segment 4 8, .append segment 12 8, .sync segment, .create sibling 8,
   .append segment 20 8, .create dataFile 9, .sync dataFile, .append segment 28 8,
   .truncate segment 12, .append segment 12 8, .append segment 20 8, .append segment 99 8,
   .append segment 28 8, .remove sibling, .append segment 36 8, .sync dataFile, .remove segment]

def vectorEnd : St := runC ⟨vectorFs, none, ⟨0, 0, 0⟩, []⟩ vectorTrace

theorem vectorTrace_opens : vectorEnd.cost.fileOpens = 5 := by decide

theorem vectorTrace_slot : vectorEnd.slot.isNone = true := by decide

theorem vectorTrace_writes : vectorEnd.writes.length = 8 := by decide

/-! ## Reused managed-mutation workers -/

namespace WorkerReuse

/-- `parked = free + queued`; `running` workers each run one job. -/
structure Pool where
  parked : Nat
  free : Nat
  queued : Nat
  running : Nat
  spawns : Nat
  stopping : Bool
  limit : Nat
  exited : Nat
  joined : Nat

def Pool.Inv (p : Pool) : Prop := p.parked = p.free + p.queued ∧ p.parked ≤ p.limit

/-- `dispatch`: a free parked worker takes the job, else a new worker runs it. -/
def dispatch (prior : Pool) : Pool :=
  let p := { prior with exited := 0, joined := prior.joined + prior.exited }
  if p.stopping = false ∧ p.free > 0 then { p with free := p.free - 1, queued := p.queued + 1 }
  else { p with running := p.running + 1, spawns := p.spawns + 1 }

/-- A parked worker wakes and takes one queued job. -/
def pickup (p : Pool) : Pool :=
  if p.queued > 0 then
    { p with parked := p.parked - 1, queued := p.queued - 1, running := p.running + 1 }
  else p

/-- `park`: a finished worker parks unless stopping or the bound is full. -/
def finish (p : Pool) : Pool :=
  if p.stopping = false ∧ p.free + p.queued < p.limit then
    { p with running := p.running - 1, parked := p.parked + 1, free := p.free + 1 }
  else { p with running := p.running - 1, exited := p.exited + 1 }

/-- `stop`: every free parked worker exits; queued jobs still run. -/
def stop (p : Pool) : Pool :=
  { p with stopping := true, parked := p.queued, free := 0, exited := p.exited + p.free }

theorem dispatch_inv (p : Pool) (h : p.Inv) : (dispatch p).Inv := by
  unfold dispatch Pool.Inv at *; dsimp; split <;> simp_all <;> omega

theorem pickup_inv (p : Pool) (h : p.Inv) : (pickup p).Inv := by
  unfold pickup Pool.Inv at *; split <;> simp_all <;> omega

theorem finish_inv (p : Pool) (h : p.Inv) : (finish p).Inv := by
  unfold finish Pool.Inv at *; split <;> simp_all <;> omega

theorem stop_inv (p : Pool) (h : p.Inv) : (stop p).Inv := by
  unfold stop Pool.Inv at *; simp_all; omega

/-- A queued job always has a parked worker to take it. -/
theorem queued_has_worker (p : Pool) (h : p.Inv) : p.queued ≤ p.parked := by
  unfold Pool.Inv at h; omega

theorem finish_bounded (p : Pool) (h : p.Inv) : (finish p).parked ≤ p.limit := by
  have invariant := (finish_inv p h).2
  unfold finish at invariant ⊢
  split <;> simp_all

/-- One mutation on a warm pool: dispatch, wake, run, park. -/
def mutation (p : Pool) : Pool := finish (pickup (dispatch p))

theorem warm_mutation_spawns_nothing (p : Pool) (h : p.Inv) (hs : p.stopping = false)
    (hf : p.free ≥ 1) (hq : p.queued = 0) :
    (mutation p).spawns = p.spawns ∧ (mutation p).free = p.free ∧ (mutation p).queued = 0 ∧
    (mutation p).stopping = false ∧ (mutation p).Inv := by
  obtain ⟨parked, free, queued, running, spawns, stopping, limit, exited, joined⟩ := p
  simp only [Pool.Inv] at h hf hq hs ⊢
  subst hq hs
  have hfree : free - 1 < limit := by omega
  simp [mutation, dispatch, pickup, finish, hfree,
    show free > 0 by omega]
  omega

/-- `n` steps of `f`. -/
def iter (f : Pool → Pool) : Nat → Pool → Pool
  | 0, p => p
  | n + 1, p => iter f n (f p)

theorem warm_mutations_spawn_nothing (n : Nat) (p : Pool) (h : p.Inv) (hs : p.stopping = false)
    (hf : p.free ≥ 1) (hq : p.queued = 0) : (iter mutation n p).spawns = p.spawns := by
  induction n generalizing p with
  | zero => rfl
  | succ n ih =>
    have ⟨hsp, hfr, hqu, hst, hinv⟩ := warm_mutation_spawns_nothing p h hs hf hq
    simp only [iter]
    rw [ih (mutation p) hinv hst (by omega) hqu, hsp]

theorem iter_pickup (k : Nat) (q : Pool) (hk : k ≤ q.queued) (hp : k ≤ q.parked) :
    iter pickup k q =
      { q with parked := q.parked - k, queued := q.queued - k, running := q.running + k } := by
  induction k generalizing q with
  | zero => simp [iter]
  | succ k ih =>
    have hq : q.queued > 0 := by omega
    simp only [iter, pickup, hq, ↓reduceIte]
    rw [ih _ (by simp; omega) (by simp; omega)]
    congr 1 <;> (try dsimp only) <;> omega

theorem iter_finish_stopping (k : Nat) (q : Pool) (hs : q.stopping = true) :
    iter finish k q = { q with running := q.running - k, exited := q.exited + k } := by
  induction k generalizing q with
  | zero => simp [iter]
  | succ k ih =>
    simp only [iter, finish, hs, Bool.true_eq_false, false_and, ↓reduceIte]
    rw [ih]
    · congr 1 <;> (try dsimp only) <;> omega
    · rfl

/-- After stop, queued jobs are taken and every running job finishes: no
worker is parked or running, so joining every worker returns. -/
theorem stopped_pool_drains (p : Pool) :
    (iter finish (p.running + p.queued) (iter pickup p.queued (stop p))).parked = 0 ∧
    (iter finish (p.running + p.queued) (iter pickup p.queued (stop p))).running = 0 := by
  rw [iter_pickup p.queued (stop p) (by simp [stop]) (by simp [stop]),
    iter_finish_stopping _ _ (by simp [stop])]
  simp [stop]

/-- Dispatch owns the handle table. Exits already announced at dispatch are all
joined, including on the branch that reuses a parked worker. -/
theorem exited_handles_reaped_on_dispatch (p : Pool) :
    (dispatch p).exited = 0 ∧ (dispatch p).joined = p.joined + p.exited := by
  unfold dispatch
  dsimp
  split <;> simp

inductive TerminalFact
  | completed | provenNoEffect | workerPanicked
  deriving DecidableEq

/-- Execution can retain a physical fact before the worker publishes it. -/
structure Attempt where
  retained : Option TerminalFact
  visible : Option TerminalFact

def panicJob (p : Pool) (a : Attempt) : Pool × Attempt :=
  let fact := a.retained.getD .workerPanicked
  ({ p with running := p.running - 1, exited := p.exited + 1 },
   match a.visible with
   | some _ => a
   | none => ⟨some fact, some fact⟩)

theorem panicked_job_terminates_attempt (p : Pool) (a : Attempt)
    (pending : a.visible = none) :
    (panicJob p a).2.visible = some (a.retained.getD .workerPanicked) ∧
    (panicJob p a).1.exited = p.exited + 1 := by
  simp [panicJob, pending]

theorem panicked_job_preserves_visible_fact (p : Pool) (a : Attempt) (fact : TerminalFact)
    (published : a.visible = some fact) : (panicJob p a).2 = a := by
  simp [panicJob, published]

end WorkerReuse

namespace BatchCapacity

structure RangeIndex where
  occupied : Nat
  capacity : Nat

/-- The allocator's single locked transition admits exact claims only after
it budgets every requested extent and every tail left in a newly opened arena. -/
def reserve (s : RangeIndex) (extents tails : Nat) : Option RangeIndex :=
  if s.occupied + extents + tails ≤ s.capacity then
    some { s with occupied := s.occupied + extents + tails }
  else none

theorem reservation_sound (s next : RangeIndex) (extents tails : Nat)
    (accepted : reserve s extents tails = some next) :
    extents + tails ≤ s.capacity - s.occupied ∧ next.occupied ≤ next.capacity := by
  unfold reserve at accepted
  split at accepted
  · injection accepted with eq
    subst next
    dsimp
    omega
  · simp at accepted

theorem zero_headroom_refuses_extents (s : RangeIndex) (extents tails : Nat)
    (full : s.capacity ≤ s.occupied) (positive : 0 < extents) :
    reserve s extents tails = none := by
  have refused : ¬ s.occupied + extents + tails ≤ s.capacity := by omega
  simp [reserve, refused]

end BatchCapacity

end WalAppendHandle
