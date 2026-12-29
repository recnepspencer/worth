/-
Why the writer fence may admit a prepared commit by comparing two numbers
per range it read, and still be exact.

`worth_relational` records, for every key range a transaction read, the
range's row count and newest stamp. At commit it admits the prepared delta
without re-running the action exactly when every range still has the same
count and newest stamp (the verified kernel `admit_commit`). That is only
sound because every write stamps its row with a stamp newer than every
stamp already present: a range whose count and newest stamp did not move
holds exactly the rows, at exactly the versions, it held when it was read.

The model is a key space of rows, each carrying the stamp of the commit
that last wrote it, and a clock no stamp exceeds. A put restamps or inserts
one row at a fresh stamp; a delete removes one. `summary_exact` proves the
claim above for any sequence of commits; dropping the newest stamp from the
summary, or reusing a stamp, makes it false (see `mutants.py`).

Conformance: `fenceVector` lists, from one fixed initial state, a range the
transaction read, one intervening commit and whether the summary still
matches. The worth-relational suite
(`crates/worth-home/tests/suite/formal_vectors.rs`) replays every row through
`Home::begin`/`Tx::cluster_rows`/`Home::commit` and requires the production fence
to admit or refuse exactly as listed.
-/

/- Assumptions & Code-Path Map
System guarantee: an unchanged (count, newest stamp) summary of every range a
transaction read implies the range holds exactly the rows and versions it
held when read (`summary_exact`), so the writer fence admits only commits a
re-run would also produce.

Measured reads: crates/worth-relational/src/commit/group.rs::Projection::changes
and crates/worth-relational/src/commit/fence.rs preserve each read's before images,
including after rollback. probes_hold compares the base pair. The two list
partitions below express these source and write fences. No membership equality
follows from a pair alone. GroupFloor composes the lemma with publication.
Authorization and branch continuity are separate admission conditions, abstracted
here.
Assumptions:
  A1 Every write stamps its row newer than every stamp present: commit
     stamping in crates/worth-relational/src/commit/apply.rs and
     crates/worth-relational/src/commit/root.rs (killed as "reusing a stamp" by
     `mutants.py`).
  A2 The fence compares count and newest stamp per read range: the verified
     kernel `admit_commit` (crates/worth-relational/src/kernel/admission.rs)
     called through crates/worth-relational/src/commit/fence.rs.
  A3 Environment: the clock never runs backwards within a home (stamps come
     from the commit sequence).
  Reachability: `fenceVector` has both admitted and refused rows, replayed
  through `Home::begin`/`Tx::cluster_rows`/`Home::commit` by
  crates/worth-home/tests/suite/formal_vectors.rs.

Modeled Rust paths: crates/worth-relational/src/kernel/admission.rs
  (admit_commit), crates/worth-relational/src/commit/fence.rs,
  crates/worth-relational/src/commit/tx.rs (read ranges),
  crates/worth-home/src/session.rs (Home::commit).

Unmodeled Rust paths: rewind fencing after undo/redo (Quint
  relational/SemanticGitVerify.qnt), derived and index maintenance on commit,
  merges, persistence and recovery of the stamp clock.

Rust witnesses:
  crates/worth-home/tests/suite/formal_vectors.rs::the_writer_fence_matches_the_lean_commit_exactness_vector
-/

import GroupSum

namespace CommitExactness

structure Row where
  key : Nat
  stamp : Nat
  deriving DecidableEq, Repr

structure State where
  rows : List Row
  /-- The newest stamp issued; every row's stamp is at most this. -/
  clock : Nat

inductive Op where
  | put (key : Nat)
  | delete (key : Nat)

def apply (s : State) : Op → State
  | .put k => ⟨⟨k, s.clock + 1⟩ :: s.rows.filter (fun r => r.key != k), s.clock + 1⟩
  | .delete k => ⟨s.rows.filter (fun r => r.key != k), s.clock + 1⟩

def run (s : State) : List Op → State
  | [] => s
  | op :: ops => run (apply s op) ops

def inRange (lo hi : Nat) (r : Row) : Bool := lo ≤ r.key && r.key < hi

def slice (s : State) (lo hi : Nat) : List Row := s.rows.filter (inRange lo hi)

def newest (rows : List Row) : Nat := rows.foldr (fun r m => max r.stamp m) 0

/-- What the fence records for a range: its row count and newest stamp. -/
def summary (s : State) (lo hi : Nat) : Nat × Nat :=
  ((slice s lo hi).length, newest (slice s lo hi))

/-- Keys are unique and every stamp is real (positive) and already issued. -/
structure WF (s : State) : Prop where
  keys : (s.rows.map Row.key).Nodup
  stamps : ∀ r ∈ s.rows, 0 < r.stamp ∧ r.stamp ≤ s.clock

theorem newest_ge {rows : List Row} {r : Row} (mem : r ∈ rows) : r.stamp ≤ newest rows := by
  induction rows with
  | nil => simp at mem
  | cons x xs ih =>
    simp only [newest, List.foldr_cons] at *
    rcases List.mem_cons.mp mem with rfl | mem
    · exact Nat.le_max_left _ _
    · exact Nat.le_trans (ih mem) (Nat.le_max_right _ _)

theorem newest_le {rows : List Row} {bound : Nat} (all : ∀ r ∈ rows, r.stamp ≤ bound) :
    newest rows ≤ bound := by
  induction rows with
  | nil => simp [newest]
  | cons x xs ih =>
    simp only [newest, List.foldr_cons] at *
    exact Nat.max_le.mpr ⟨all x (by simp), ih (fun r mem => all r (by simp [mem]))⟩

theorem nodup_keys_filter {rows : List Row} (p : Row → Bool) (keys : (rows.map Row.key).Nodup) :
    ((rows.filter p).map Row.key).Nodup := by
  induction rows with
  | nil => simp
  | cons x xs ih =>
    simp only [List.map_cons, List.nodup_cons] at keys
    by_cases hp : p x = true
    · simp only [List.filter_cons, hp, ite_true, List.map_cons, List.nodup_cons]
      refine ⟨fun mem => keys.1 ?_, ih keys.2⟩
      obtain ⟨r, rmem, eq⟩ := List.mem_map.mp mem
      exact List.mem_map.mpr ⟨r, (List.mem_filter.mp rmem).1, eq⟩
    · simp only [List.filter_cons, hp]
      exact ih keys.2

theorem wf_apply {s : State} (wf : WF s) (op : Op) : WF (apply s op) := by
  cases op with
  | put k =>
    refine ⟨?_, ?_⟩
    · simp only [apply, List.map_cons, List.nodup_cons]
      refine ⟨fun mem => ?_, nodup_keys_filter _ wf.keys⟩
      obtain ⟨r, rmem, eq⟩ := List.mem_map.mp mem
      have := (List.mem_filter.mp rmem).2
      simp [eq] at this
    · intro r mem
      simp only [apply, List.mem_cons] at mem
      rcases mem with rfl | mem
      · exact ⟨Nat.succ_pos _, Nat.le_refl _⟩
      · have := wf.stamps r (List.mem_filter.mp mem).1
        exact ⟨this.1, Nat.le_succ_of_le this.2⟩
  | delete k =>
    refine ⟨nodup_keys_filter _ wf.keys, fun r mem => ?_⟩
    have := wf.stamps r (List.mem_filter.mp mem).1
    exact ⟨this.1, Nat.le_succ_of_le this.2⟩

theorem clock_mono (s : State) (ops : List Op) : s.clock ≤ (run s ops).clock := by
  induction ops generalizing s with
  | nil => exact Nat.le_refl _
  | cons op ops ih =>
    have := ih (apply s op)
    cases op <;> simp only [run, apply] at * <;> omega

/-- A row present after the commits either was present, untouched, before
them, or was written by one of them at a stamp newer than every earlier one. -/
theorem survivor (s : State) (ops : List Op) :
    ∀ r ∈ (run s ops).rows, r ∈ s.rows ∨ s.clock < r.stamp := by
  induction ops generalizing s with
  | nil => intro r mem; exact Or.inl mem
  | cons op ops ih =>
    intro r mem
    rcases ih (apply s op) r mem with old | fresh
    · cases op with
      | put k =>
        simp only [apply, List.mem_cons] at old
        rcases old with rfl | old
        · exact Or.inr (Nat.lt_succ_self _)
        · exact Or.inl (List.mem_filter.mp old).1
      | delete k => exact Or.inl (List.mem_filter.mp old).1
    · cases op <;> simp only [apply] at fresh <;> exact Or.inr (by omega)

theorem wf_run {s : State} (wf : WF s) (ops : List Op) : WF (run s ops) := by
  induction ops generalizing s with
  | nil => exact wf
  | cons op ops ih => exact ih (wf_apply wf op)

theorem nodup_of_keys : ∀ {rows : List Row}, (rows.map Row.key).Nodup → rows.Nodup
  | [], _ => List.nodup_nil
  | a :: t, keys => by
    simp only [List.map_cons, List.nodup_cons] at keys
    refine List.nodup_cons.mpr ⟨fun mem => keys.1 (List.mem_map.mpr ⟨a, mem, rfl⟩), nodup_of_keys keys.2⟩

/-- A duplicate-free list inside another is no longer than it. -/
theorem length_le_of_subset : ∀ {l₁ l₂ : List Row}, l₁.Nodup → (∀ x ∈ l₁, x ∈ l₂) →
    l₁.length ≤ l₂.length
  | [], _, _, _ => Nat.zero_le _
  | a :: t, l₂, nd, sub => by
    have ⟨fresh, nt⟩ := List.nodup_cons.mp nd
    have mem : a ∈ l₂ := sub a (by simp)
    have rest : ∀ y ∈ t, y ∈ l₂.erase a := fun y hy =>
      (List.mem_erase_of_ne (by rintro rfl; exact fresh hy)).mpr (sub y (by simp [hy]))
    have := length_le_of_subset nt rest
    rw [List.length_erase_of_mem mem] at this
    have := List.length_pos_of_mem mem
    simp only [List.length_cons]
    omega

/-- A duplicate-free list inside another of the same length holds all of it. -/
theorem superset_of_length {l₁ l₂ : List Row} (nd : l₁.Nodup) (sub : ∀ x ∈ l₁, x ∈ l₂)
    (same : l₁.length = l₂.length) : ∀ x ∈ l₂, x ∈ l₁ := by
  intro x hx
  by_cases hn : x ∈ l₁
  · exact hn
  · have rest : ∀ y ∈ l₁, y ∈ l₂.erase x := fun y hy =>
      (List.mem_erase_of_ne (by rintro rfl; exact hn hy)).mpr (sub y hy)
    have := length_le_of_subset nd rest
    rw [List.length_erase_of_mem hx] at this
    have := List.length_pos_of_mem hx
    omega

/-- **Commit exactness.** After any commits, a range whose count and newest
stamp are unchanged holds exactly the rows, at exactly the stamps, it held. -/
theorem summary_exact {s : State} (wf : WF s) (ops : List Op) (lo hi : Nat)
    (same : summary (run s ops) lo hi = summary s lo hi) :
    ∀ r, r ∈ slice (run s ops) lo hi ↔ r ∈ slice s lo hi := by
  have wft := wf_run wf ops
  simp only [summary, Prod.mk.injEq] at same
  obtain ⟨count, top⟩ := same
  -- Every row of the later slice is an untouched row of the earlier one.
  have sub : ∀ r ∈ slice (run s ops) lo hi, r ∈ slice s lo hi := by
    intro r mem
    have ⟨rmem, range⟩ := List.mem_filter.mp mem
    rcases survivor s ops r rmem with old | fresh
    · exact List.mem_filter.mpr ⟨old, range⟩
    · have later := newest_ge mem
      have earlier : newest (slice s lo hi) ≤ s.clock :=
        newest_le (fun x xm => (wf.stamps x (List.mem_filter.mp xm).1).2)
      omega
  have nd_t : (slice (run s ops) lo hi).Nodup := nodup_of_keys (nodup_keys_filter _ wft.keys)
  intro r
  exact ⟨sub r, superset_of_length nd_t sub count r⟩

/-- The fence's decision for one read range, as the kernel makes it. -/
def admits (s : State) (op : Op) (lo hi : Nat) : Bool :=
  summary (apply s op) lo hi == summary s lo hi

/-- An admitted commit read exactly what it would read if re-run now. -/
theorem admitted_read_is_current {s : State} (wf : WF s) (op : Op) (lo hi : Nat)
    (admitted : admits s op lo hi = true) :
    ∀ r, r ∈ slice (apply s op) lo hi ↔ r ∈ slice s lo hi := by
  have := summary_exact wf [op] lo hi (by simpa [admits, run] using admitted)
  simpa [run] using this

/-! The conformance vector. Keys are `cluster * 100 + slot`; a read range
is one whole cluster. -/

/-- Rows 0, 1, 2 in cluster 0 and 100, 101 in cluster 1. -/
def initial : State := run ⟨[], 0⟩ [.put 0, .put 1, .put 2, .put 100, .put 101]

def decodeOp (kind key : Nat) : Op := if kind = 0 then .put key else .delete key

/-- One row: `[cluster read, op kind (0 put, 1 delete), op key, admitted]`. -/
def fenceRow (row : List Nat) : Bool :=
  match row with
  | [cluster, kind, key, verdict] =>
    admits initial (decodeOp kind key) (cluster * 100) (cluster * 100 + 100) == (verdict == 1)
  | _ => false

def rowsWithin (width : Nat) : Nat → List Nat → List (List Nat)
  | 0, _ => []
  | fuel + 1, flat => if flat.isEmpty then [] else flat.take width :: rowsWithin width fuel (flat.drop width)

def rows (width : Nat) (flat : List Nat) : List (List Nat) :=
  rowsWithin width flat.length flat

def fenceVector : Array Nat :=
  #[0, 0, 1, 0,
    0, 0, 101, 1,
    0, 1, 2, 0,
    0, 1, 100, 1,
    0, 0, 5, 0,
    1, 0, 7, 1,
    1, 0, 150, 0,
    1, 1, 101, 0,
    1, 0, 100, 0,
    0, 1, 101, 1]

theorem fence_vector_conforms : (rows 4 fenceVector.toList).all fenceRow = true := by decide

theorem initial_is_well_formed : WF initial := by
  refine ⟨by decide, ?_⟩
  intro r mem
  simp [initial, run, apply] at mem
  rcases mem with rfl | rfl | rfl | rfl | rfl <;> decide

end CommitExactness

namespace GroupSum

theorem source_perm {xs ys : List Row} (p : xs.Perm ys) (o : Id) (b : Int) :
    source xs o b = source ys o b := by
  rw [← single_projection, ← single_projection]
  exact sum_permutation ((p.map project).filter (inside o b))

theorem source_split (xs ys : List Row) (o : Id) (b : Int) :
    source (xs ++ ys) o b = ((source xs o b).1 + (source ys o b).1,
      (source xs o b).2 + (source ys o b).2) := by
  simp [source, List.filter_append, List.sum_append]

-- old denotes precisely the touched before images. The two untouched
-- partitions need not have the same identities or individual amounts.
theorem prefix_preservation (base current old left right fresh : List Row) (o : Id) (b : Int)
    (start : base.Perm (old ++ left)) (land : current.Perm (old ++ right))
    (probe : source base o b = source current o b) :
    source (fresh ++ left) o b = source (fresh ++ right) o b := by
  rw [source_perm start, source_perm land, source_split, source_split] at probe
  rw [source_split, source_split]
  simp only [Prod.mk.injEq] at *
  constructor <;> omega

structure PrefixRead where
  old : List Row
  left : List Row
  right : List Row
  fresh : List Row
  owner : Id
  bucket : Int

def Held (base current : List Row) (r : PrefixRead) : Prop :=
  base.Perm (r.old ++ r.left) ∧ current.Perm (r.old ++ r.right) ∧
  source base r.owner r.bucket = source current r.owner r.bucket

def Preserved (r : PrefixRead) : Prop :=
  source (r.fresh ++ r.left) r.owner r.bucket = source (r.fresh ++ r.right) r.owner r.bucket

-- Writes, a caught refusal and restoring a net-zero edit each leave
-- accumulated observations intact. A read records its own prefix.
inductive PrefixEvent where
  | read (r : PrefixRead)
  | edit | caught | restore

def recorded : List PrefixEvent → List PrefixRead
  | [] => []
  | .read r :: tail => r :: recorded tail
  | .edit :: tail | .caught :: tail | .restore :: tail => recorded tail

theorem published_reads_hold (base current : List Row) (events : List PrefixEvent)
    (admitted : ∀ r ∈ recorded events, Held base current r) :
    ∀ r ∈ recorded events, Preserved r := by
  induction events with
  | nil => simp [recorded]
  | cons event tail ih =>
    cases event with
    | read r =>
      simp only [recorded, List.forall_mem_cons] at admitted ⊢
      exact ⟨prefix_preservation _ _ _ _ _ _ _ _ admitted.1.1 admitted.1.2.1 admitted.1.2.2,
        ih admitted.2⟩
    | edit | caught | restore => exact ih admitted

def member (id : Id) (amount : Int64) (bucket : Int := 7) : Row :=
  ⟨id, 1, bucket, amount, 0, 0⟩

theorem compensating_members :
    source [member 1 100, member 2 0] 1 7 = source [member 1 70, member 2 30] 1 7 ∧
    source [member 1 100 8, member 2 0] 1 7 ≠ source [member 1 70 8, member 2 30] 1 7 := by
  decide

end GroupSum
