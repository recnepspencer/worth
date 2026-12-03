/-
Cached WAL append handle and reused managed-mutation workers.

Mirrors
  workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/
    artifact_tree/append_handle.rs   `take`, `restore`, `invalidate`, `seal` -> `lookup`, slot updates
    artifact_tree/artifact_append.rs `append_artifact_exact_at`       -> `stepC` (`append`)
    artifact_tree/publication_effect/execution/file_synchronization.rs
                                     `synchronize_file_observed`      -> `stepC` (`sync`)
    media_owner.rs                   `begin_mutation` / coordinated mutations (invalidate inside lock),
                                     `invalidate_mutation_authority` (seals cache),
                                     `begin_artifact_append_mutation` -> `mutate`
  workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/lifecycle/
    managed_work/worker_pool.rs      `dispatch`, `park`               -> `dispatch`, `finish`

Media. A path names a file identity; a file has a length. The uncached
reference (`stepR`) opens the directory and the file, duplicates the handle
and queries its identity on every append and sync. The cached step (`stepC`)
keeps the handle of the last completed append or sync: a hit on the same path
skips all four. Every other admitted mutation (remove, rename, truncate,
create), a failed or indeterminate append, lost ownership and close empty the
slot *before* their filesystem effect (`mutate`).

  * `stepC_inv`: the slot only ever holds the file its path currently names;
  * `run_equiv`: cached and uncached runs write the same bytes to the same
    file identities at the same offsets and leave the same filesystem;
  * `mutation_sees_no_open_handle`, `invalidating_ops_empty_slot`: every
    invalidating operation reaches the filesystem with nothing cached, so no
    stale handle is written and no open handle blocks a delete or rename;
  * `warm_append_cost`, `warm_run_cost`, `cold_then_warm_cost`: a warm append
    performs 0 directory opens, 0 file opens and 0 handle duplications;
    one cold append then any number of warm sequential appends cost exactly
    one of each;
  * `vectorTrace_opens`, `vectorTrace_slot`: the decided trace the Rust court
    `append_handle_reproduces_the_lean_model_vectors` replays.

Workers. `parked = free + queued`: a job is queued only when a parked worker
is free to take it, so no job waits behind a running one.

  * `dispatch_inv`, `pickup_inv`, `finish_inv`, `stop_inv`: the invariant;
  * `finish_bounded`: at most `maxParked` workers stay parked;
  * `warm_mutation_spawns_nothing`, `warm_mutations_spawn_nothing`: a warm
    pool runs any number of sequential mutations with 0 thread spawns;
  * `stopped_pool_drains`: after stop, finishing every running job and
    releasing every parked worker leaves no thread.
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/artifact_tree/append_handle.rs:61-116 sha256:05f1457100b3625fccd2d0a9ae6f3ce72818d718f2776f7e0a944343b3076d51
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/artifact_tree/artifact_append.rs:58-115 sha256:700bfe9dd02341b6a4882aaa8f8ec4ff43d378c7a4d326a38c1c8d6268e63098
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/artifact_tree/publication_effect/execution/file_synchronization.rs:39-70 sha256:f6436b2aefe5645727661476aaeccba3d6ae5e48519edddea6bf1e8ee462b420
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/media_owner.rs:105-136 sha256:b6912730564bc2c8bbb5c830e472ffe2913b48e082e5ab56ab7f997307a5bd99
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/media_owner.rs:310-368 sha256:70f1fc2fa108d67bc36b11abba7d1db83e39c553a5655b81dff578c944bc819b
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/lifecycle/managed_work/worker_pool.rs:46-99 sha256:f530aba992a15cf6533624041e81092d285aa8f3ca476a74eafa854a0fba37cf
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/lifecycle/managed_work.rs:148-183 sha256:a86b2971b8c5fff9d5e5e2bdbdd5bfb34d5fbd33ffe0eeace3b98804247d9689
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/lifecycle/managed_work.rs:186-204 sha256:a2df36eaeb30bcbae77ac191db7be54586764b7e4949b19b37af874bd892ca8d
namespace WalAppendHandle

/-! ## Media -/

structure Fs where
  name : Nat → Option Nat
  len : Nat → Nat

structure Cached where
  path : Nat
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
  | append (path offset bytes : Nat)
  | sync (path : Nat)
  | remove (path : Nat)
  | rename (src dst : Nat)
  | truncate (path keep : Nat)
  | create (path file : Nat)
  /-- A failed or indeterminate append: `landed` bytes may be written. -/
  | ioError (path landed : Nat)
  | close

def setName (fs : Fs) (path : Nat) (file : Option Nat) : Fs :=
  { fs with name := fun q => if q = path then file else fs.name q }

def setLen (fs : Fs) (file n : Nat) : Fs :=
  { fs with len := fun g => if g = file then n else fs.len g }

/-- The filesystem effect of every operation other than append and sync. -/
def effect (fs : Fs) : Op → Fs
  | .remove p => setName fs p none
  | .rename s d => setName (setName fs d (fs.name s)) s none
  | .truncate p k => match fs.name p with
    | some f => setLen fs f (min k (fs.len f))
    | none => fs
  | .create p f => setLen (setName fs p (some f)) f 0
  | .ioError p k => match fs.name p with
    | some f => setLen fs f (fs.len f + k)
    | none => fs
  | _ => fs

structure St where
  fs : Fs
  slot : Option Cached
  cost : Cost
  writes : List Write

/-- `invalidate`: the epoch advances and the cached file closes. -/
def invalidate (s : St) : St := { s with slot := none }

/-- `begin_mutation`: invalidate first, then the effect. -/
def mutate (s : St) (op : Op) : St :=
  let s' := invalidate s
  { s' with fs := effect s'.fs op }

/-- `take` + cold open: a hit costs nothing; a miss opens and charges. -/
def lookup (s : St) (p : Nat) : Option Nat × Cost :=
  match s.slot with
  | some c => if c.path = p then (some c.file, s.cost) else (s.fs.name p, s.cost.open1)
  | none => (s.fs.name p, s.cost.open1)

def stepC (s : St) : Op → St
  | .append p o b =>
    match lookup s p with
    | (some f, cost) =>
      if s.fs.len f = o then
        { fs := setLen s.fs f (o + b), slot := some ⟨p, f⟩, cost := cost,
          writes := s.writes ++ [(f, o, b)] }
      else { s with slot := none, cost := cost }
    | (none, cost) => { s with slot := none, cost := cost }
  | .sync p =>
    match lookup s p with
    | (some f, cost) => { s with slot := some ⟨p, f⟩, cost := cost }
    | (none, cost) => { s with slot := none, cost := cost }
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

theorem lookup_file (s : St) (p : Nat) (h : Inv s) : (lookup s p).1 = s.fs.name p := by
  unfold lookup
  cases hs : s.slot with
  | none => rfl
  | some c =>
    by_cases hp : c.path = p
    · simp only [hp, ↓reduceIte]; rw [← hp]; exact (h c hs).symm
    · simp [hp]

theorem setLen_name (fs : Fs) (f n : Nat) : (setLen fs f n).name = fs.name := rfl

theorem stepC_inv (s : St) (op : Op) (h : Inv s) : Inv (stepC s op) := by
  intro c hc
  cases op with
  | append p o b =>
    have hl := lookup_file s p h
    simp only [stepC] at hc ⊢
    revert hc hl
    cases lookup s p with
    | mk file cost =>
      cases file with
      | none => intro hc; simp at hc
      | some f =>
        intro hc hl
        by_cases ho : s.fs.len f = o
        · simp only [ho, ↓reduceIte, Option.some.injEq] at hc
          subst hc
          simpa [ho, setLen] using hl.symm
        · simp [ho] at hc
  | sync p =>
    have hl := lookup_file s p h
    simp only [stepC] at hc ⊢
    revert hc hl
    cases lookup s p with
    | mk file cost =>
      cases file with
      | none => intro hc; simp at hc
      | some f =>
        intro hc hl
        simp only [Option.some.injEq] at hc hl ⊢
        subst hc
        exact hl.symm
  | remove _ | rename _ _ | truncate _ _ | create _ _ | ioError _ _ | close =>
    simp [stepC, mutate, invalidate] at hc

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
  | sync p =>
    simp only [stepC, stepR]
    cases lookup s p with
    | mk file cost => cases file <;> exact ⟨rfl, rfl⟩
  | remove _ | rename _ _ | truncate _ _ | create _ _ | ioError _ _ | close =>
    exact ⟨rfl, rfl⟩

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
theorem append_targets_current_file (s : St) (p o b : Nat) (h : Inv s)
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

def invalidating : Op → Bool
  | .append .. | .sync _ => false
  | _ => true

/-- The state an invalidating effect reaches the filesystem in holds no handle. -/
theorem mutation_sees_no_open_handle (s : St) : (invalidate s).slot = none := rfl

theorem invalidating_ops_empty_slot (s : St) (op : Op) (h : invalidating op = true) :
    (stepC s op).slot = none := by
  cases op <;> simp_all [invalidating, stepC, mutate, invalidate]

theorem failed_append_empties_slot (s : St) (p o b : Nat)
    (h : (stepC s (.append p o b)).writes = s.writes) : (stepC s (.append p o b)).slot = none := by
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
theorem warm_append_cost (s : St) (p f o b : Nat) (hs : s.slot = some ⟨p, f⟩)
    (hl : s.fs.len f = o) :
    (stepC s (.append p o b)).cost = s.cost ∧ (stepC s (.append p o b)).slot = some ⟨p, f⟩ ∧
    (stepC s (.append p o b)).fs.len f = o + b := by
  simp [stepC, lookup, hs, hl, setLen]

/-- `n` sequential appends of sizes `bs` starting at offset `o`. -/
def seqAppends (p o : Nat) : List Nat → List Op
  | [] => []
  | b :: bs => .append p o b :: seqAppends p (o + b) bs

theorem warm_run_cost (bs : List Nat) (s : St) (p f o : Nat) (hs : s.slot = some ⟨p, f⟩)
    (hl : s.fs.len f = o) : (runC s (seqAppends p o bs)).cost = s.cost := by
  induction bs generalizing s o with
  | nil => rfl
  | cons b bs ih =>
    have ⟨hc, hslot, hlen⟩ := warm_append_cost s p f o b hs hl
    simp only [seqAppends, runC]
    rw [ih (stepC s (.append p o b)) (o + b) hslot hlen, hc]

/-- One cold append, then any warm sequential appends: one open of each kind. -/
theorem cold_then_warm_cost (bs : List Nat) (s : St) (p f o b : Nat) (hs : s.slot = none)
    (hn : s.fs.name p = some f) (hl : s.fs.len f = o) :
    (runC s (seqAppends p o (b :: bs))).cost = s.cost.open1 := by
  have hstep : stepC s (.append p o b) =
      { fs := setLen s.fs f (o + b), slot := some ⟨p, f⟩, cost := s.cost.open1,
        writes := s.writes ++ [(f, o, b)] } := by
    simp [stepC, lookup, hs, hn, hl]
  simp only [seqAppends, runC, hstep]
  exact warm_run_cost bs _ p f (o + b) rfl (by simp [setLen])

/-! ### Decided vector: the Rust court replays this trace. -/

/-- Path 1 names file 7 holding the 4-byte segment head. -/
def vectorFs : Fs := ⟨fun p => if p = 1 then some 7 else none, fun g => if g = 7 then 4 else 0⟩

def vectorTrace : List Op :=
  [.append 1 4 8, .append 1 12 8, .sync 1, .append 1 20 8, .truncate 1 12, .append 1 12 8,
   .append 1 20 8, .append 1 99 8, .append 1 28 8, .remove 1]

def vectorEnd : St := runC ⟨vectorFs, none, ⟨0, 0, 0⟩, []⟩ vectorTrace

theorem vectorTrace_opens : vectorEnd.cost.fileOpens = 3 := by decide

theorem vectorTrace_slot : vectorEnd.slot.isNone = true := by decide

theorem vectorTrace_writes : vectorEnd.writes.length = 6 := by decide

/-! ## Reused managed-mutation workers -/

def maxParked : Nat := 4

/-- `parked = free + queued`; `running` workers each run one job. -/
structure Pool where
  parked : Nat
  free : Nat
  queued : Nat
  running : Nat
  spawns : Nat
  stopping : Bool

def Pool.Inv (p : Pool) : Prop := p.parked = p.free + p.queued ∧ p.parked ≤ maxParked

/-- `dispatch`: a free parked worker takes the job, else a new worker runs it. -/
def dispatch (p : Pool) : Pool :=
  if p.stopping = false ∧ p.free > 0 then { p with free := p.free - 1, queued := p.queued + 1 }
  else { p with running := p.running + 1, spawns := p.spawns + 1 }

/-- A parked worker wakes and takes one queued job. -/
def pickup (p : Pool) : Pool :=
  if p.queued > 0 then
    { p with parked := p.parked - 1, queued := p.queued - 1, running := p.running + 1 }
  else p

/-- `park`: a finished worker parks unless stopping or the bound is full. -/
def finish (p : Pool) : Pool :=
  if p.stopping = false ∧ p.free + p.queued < maxParked then
    { p with running := p.running - 1, parked := p.parked + 1, free := p.free + 1 }
  else { p with running := p.running - 1 }

/-- `stop`: every free parked worker exits; queued jobs still run. -/
def stop (p : Pool) : Pool := { p with stopping := true, parked := p.queued, free := 0 }

theorem dispatch_inv (p : Pool) (h : p.Inv) : (dispatch p).Inv := by
  unfold dispatch Pool.Inv at *; split <;> simp_all <;> omega

theorem pickup_inv (p : Pool) (h : p.Inv) : (pickup p).Inv := by
  unfold pickup Pool.Inv at *; split <;> simp_all <;> omega

theorem finish_inv (p : Pool) (h : p.Inv) : (finish p).Inv := by
  unfold finish Pool.Inv at *; split <;> simp_all <;> omega

theorem stop_inv (p : Pool) (h : p.Inv) : (stop p).Inv := by
  unfold stop Pool.Inv at *; simp_all; omega

/-- A queued job always has a parked worker to take it. -/
theorem queued_has_worker (p : Pool) (h : p.Inv) : p.queued ≤ p.parked := by
  unfold Pool.Inv at h; omega

theorem finish_bounded (p : Pool) (h : p.Inv) : (finish p).parked ≤ maxParked :=
  (finish_inv p h).2

/-- One mutation on a warm pool: dispatch, wake, run, park. -/
def mutation (p : Pool) : Pool := finish (pickup (dispatch p))

theorem warm_mutation_spawns_nothing (p : Pool) (h : p.Inv) (hs : p.stopping = false)
    (hf : p.free ≥ 1) (hq : p.queued = 0) :
    (mutation p).spawns = p.spawns ∧ (mutation p).free = p.free ∧ (mutation p).queued = 0 ∧
    (mutation p).stopping = false ∧ (mutation p).Inv := by
  obtain ⟨parked, free, queued, running, spawns, stopping⟩ := p
  simp only [Pool.Inv, maxParked] at h hf hq hs ⊢
  subst hq hs
  have hfree : free - 1 < 4 := by omega
  simp [mutation, dispatch, pickup, finish, maxParked, hfree,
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
    iter finish k q = { q with running := q.running - k } := by
  induction k generalizing q with
  | zero => simp [iter]
  | succ k ih =>
    simp only [iter, finish, hs, Bool.true_eq_false, false_and, ↓reduceIte]
    rw [ih]
    · congr 1; dsimp only; omega
    · rfl

/-- After stop, queued jobs are taken and every running job finishes: no
worker is parked or running, so joining every worker returns. -/
theorem stopped_pool_drains (p : Pool) :
    (iter finish (p.running + p.queued) (iter pickup p.queued (stop p))).parked = 0 ∧
    (iter finish (p.running + p.queued) (iter pickup p.queued (stop p))).running = 0 := by
  rw [iter_pickup p.queued (stop p) (by simp [stop]) (by simp [stop]),
    iter_finish_stopping _ _ (by simp [stop])]
  simp [stop]

end WalAppendHandle
