/-
Relational–signal composition: the three laws `worth-signal` relies on once
its row sources are the store's own paged tree rather than a private copy.

1. Single-tree range-stamp soundness. A range dependency keeps only the
   count and newest stamp of the rows it scanned, read from the one shared
   tree. When a commit stamps every row it writes with a stamp newer than
   anything already in the tree, an unchanged count and newest stamp over a
   range mean no row in the range was written or removed.
2. Fail-closed storage errors. A settlement journals each output it
   replaces; a failed row read unwinds the journal. A refused settlement
   leaves every output as it was, any failed read refuses it, and a
   settlement that succeeds computed every output from the rows as stored:
   a failure is never read as an absent row.
3. Fork isolation. Forked branches share pages; a write copies the page
   first when the other branch still names it, as `Arc::make_mut` does.
   Writes on one branch never change what the other reads, and the writer
   reads its own writes.

Each law ends in a conformance vector that the Rust suites parse from this
file and replay through the production graph
(`crates/worth-signal/tests/suite/composition_vectors.rs`) and through the
composed relational stack: a signal graph over a paged tree in a
`worth-store` store, and derived settlement and forks of a home on real
media (`courts/cad-graph-court/tests/suite/relational_signal_vectors/home_settlement.rs`
and `courts/cad-graph-court/tests/suite/relational_signal_vectors/paged_range_checks.rs`).
-/

/- Assumptions & Code-Path Map
System guarantee: range stamps over the one shared tree are sound, storage
errors fail closed, and forks are isolated (the three laws above).

Assumptions:
  A1 Every commit stamps rows newer than all present (as in
     relational/CommitExactness.lean; crates/worth-relational/src/commit/).
  A2 A settlement journals each replaced output and unwinds on a failed read
     (crates/worth-signal/src/graph/apply.rs).
  A3 A write copies a page the other branch still names, as `Arc::make_mut`
     does (worth-ptree copy-on-write nodes).
  Reachability: each law ends in a conformance vector replayed by
  crates/worth-signal/tests/suite/composition_vectors.rs and the two courts above.

Modeled Rust paths: crates/worth-signal/src/graph/apply.rs (settlement),
  crates/worth-relational/src/commit/ (stamping), worth-ptree copy-on-write.

Unmodeled Rust paths: merges of forked branches (Quint
  relational/SemanticGitVerify.qnt), async obligations, recovery of a
  settlement across a crash.

Rust witnesses:
  crates/worth-signal/tests/suite/composition_vectors.rs::fork_vector_replays_as_isolated_branches
  crates/worth-signal/tests/suite/composition_vectors.rs::range_vector_replays_through_scans_of_the_shared_tree
  crates/worth-signal/tests/suite/composition_vectors.rs::fault_vector_replays_as_fail_closed_settlements
  courts/cad-graph-court/tests/suite/relational_signal_vectors/home_settlement.rs::fault_vector_replays_as_fail_closed_derived_settlements_on_damaged_pages
  courts/cad-graph-court/tests/suite/relational_signal_vectors/home_settlement.rs::fork_vector_replays_as_isolated_branches_of_one_home
  courts/cad-graph-court/tests/suite/relational_signal_vectors/paged_range_checks.rs::range_vector_replays_through_a_signal_graph_over_store_pages
-/

namespace RelationalSignalComposition

/-! ## 1. Single-tree range-stamp soundness -/

/-- A row snapshot: the stamp of the row at each key, `none` where absent. -/
abbrev Rows := Nat → Option Nat

def maxOpt : Option Nat → Option Nat → Option Nat
  | none, b => b
  | some a, none => some a
  | some a, some b => some (max a b)

/-- How many rows lie at keys `lo, …, lo + n - 1`. -/
def count (r : Rows) (lo : Nat) : Nat → Nat
  | 0 => 0
  | n + 1 => count r lo n + (if (r (lo + n)).isSome then 1 else 0)

/-- The newest stamp among the rows at keys `lo, …, lo + n - 1`. -/
def newest (r : Rows) (lo : Nat) : Nat → Option Nat
  | 0 => none
  | n + 1 => maxOpt (newest r lo n) (r (lo + n))

/-- One commit: the rows it writes, stamped `stamp`, and the rows it removes. -/
structure Commit where
  stamp : Nat
  written : Nat → Bool
  removed : Nat → Bool

def Commit.apply (c : Commit) (r : Rows) : Rows := fun k =>
  if c.written k then some c.stamp else if c.removed k then none else r k

/-- Every row of the snapshot predates stamp `s`: commits are stamped in
increasing order, so a commit's rows are newer than any row it finds. -/
def Predates (r : Rows) (s : Nat) : Prop := ∀ k v, r k = some v → v < s

theorem maxOpt_lt {a b : Option Nat} {s v : Nat}
    (ha : ∀ x, a = some x → x < s) (hb : ∀ x, b = some x → x < s)
    (h : maxOpt a b = some v) : v < s := by
  cases a with
  | none => exact hb v (by simpa [maxOpt] using h)
  | some x =>
    have hx := ha x rfl
    cases b with
    | none => simp [maxOpt] at h; omega
    | some y =>
      have hy := hb y rfl
      simp only [maxOpt, Option.some.injEq, Nat.max_def] at h
      split at h <;> omega

theorem newest_lt {r : Rows} {s lo : Nat} (predates : Predates r s) :
    ∀ n v, newest r lo n = some v → v < s := by
  intro n
  induction n with
  | zero => intro v h; simp [newest] at h
  | succ n ih =>
    intro v h
    exact maxOpt_lt ih (fun x hx => predates _ _ hx) h

theorem maxOpt_ge_left {a b : Option Nat} {s x : Nat} (ha : a = some x) (hx : s ≤ x) :
    ∃ v, maxOpt a b = some v ∧ s ≤ v := by
  subst ha
  cases b <;> simp [maxOpt]
  · exact hx
  · omega

theorem maxOpt_ge_right {a : Option Nat} {s : Nat} :
    ∃ v, maxOpt a (some s) = some v ∧ s ≤ v := by
  cases a <;> simp [maxOpt]
  omega

/-- A write anywhere in the range makes the range's newest stamp the
commit's stamp or newer. -/
theorem newest_after_write {r : Rows} {c : Commit} {lo : Nat} :
    ∀ n, (∃ i, i < n ∧ c.written (lo + i) = true) →
      ∃ v, newest (c.apply r) lo n = some v ∧ c.stamp ≤ v := by
  intro n
  induction n with
  | zero => intro ⟨i, hi, _⟩; omega
  | succ n ih =>
    intro ⟨i, hi, hw⟩
    by_cases last : i = n
    · subst last
      have : c.apply r (lo + i) = some c.stamp := by simp [Commit.apply, hw]
      simp only [newest, this]
      exact maxOpt_ge_right
    · obtain ⟨v, hv, hs⟩ := ih ⟨i, by omega, hw⟩
      simp only [newest]
      exact maxOpt_ge_left hv hs

/-- `r'` holds, at each key of the range, either nothing or what `r` holds. -/
def Within (r' r : Rows) (lo n : Nat) : Prop :=
  ∀ i, i < n → r' (lo + i) = none ∨ r' (lo + i) = r (lo + i)

theorem count_le {r' r : Rows} {lo : Nat} :
    ∀ n, Within r' r lo n → count r' lo n ≤ count r lo n := by
  intro n
  induction n with
  | zero => intro _; simp [count]
  | succ n ih =>
    intro w
    have rest := ih (fun i hi => w i (by omega))
    simp only [count]
    rcases w n (by omega) with h | h <;> simp [h] <;> (try split) <;> omega

theorem count_lt {r' r : Rows} {lo : Nat} :
    ∀ n, Within r' r lo n → (∃ i, i < n ∧ r' (lo + i) ≠ r (lo + i)) →
      count r' lo n < count r lo n := by
  intro n
  induction n with
  | zero => intro _ ⟨i, hi, _⟩; omega
  | succ n ih =>
    intro w ⟨i, hi, hne⟩
    have within : Within r' r lo n := fun j hj => w j (by omega)
    simp only [count]
    by_cases last : i = n
    · subst last
      have le := count_le i within
      rcases w i (by omega) with h | h
      · have : (r (lo + i)).isSome = true := by
          cases hr : r (lo + i) with
          | none => exact absurd (h.trans hr.symm) hne
          | some _ => rfl
        simp [h, this]
        omega
      · exact absurd h hne
    · have lt := ih within ⟨i, by omega, hne⟩
      rcases w n (by omega) with h | h <;> simp [h] <;> (try split) <;> omega

/-- **Theorem 1 (single-tree range-stamp soundness).** If the commit's stamp
is newer than every row of the snapshot it edits, an unchanged count and
newest stamp over a range of the one shared tree mean every row of the
range is exactly as it was. -/
theorem range_stamp_sound {old : Rows} {c : Commit} {lo n : Nat}
    (predates : Predates old c.stamp)
    (sameCount : count (c.apply old) lo n = count old lo n)
    (sameNewest : newest (c.apply old) lo n = newest old lo n) :
    ∀ i, i < n → c.apply old (lo + i) = old (lo + i) := by
  intro i hi
  by_cases wrote : ∃ j, j < n ∧ c.written (lo + j) = true
  · obtain ⟨v, hv, hs⟩ := newest_after_write (r := old) n wrote
    rw [sameNewest] at hv
    have := newest_lt predates n v hv
    omega
  · have none_written : ∀ j, j < n → c.written (lo + j) = false := by
      intro j hj
      cases h : c.written (lo + j)
      · rfl
      · exact absurd ⟨j, hj, h⟩ wrote
    have within : Within (c.apply old) old lo n := by
      intro j hj
      simp only [Commit.apply, none_written j hj]
      cases c.removed (lo + j) <;> simp
    apply Classical.byContradiction
    intro hne
    have := count_lt n within ⟨i, hi, hne⟩
    omega

/-- The domain hypothesis is needed: a commit stamped no newer than a row it
finds can rewrite a range without moving its summary. -/
theorem range_stamp_needs_newer_commits :
    let old : Rows := fun k => if k = 0 then some 5 else none
    let c : Commit := ⟨5, fun k => k = 0, fun _ => false⟩
    count (c.apply old) 0 1 = count old 0 1 ∧
      newest (c.apply old) 0 1 = newest old 0 1 ∧
      ¬ Predates old c.stamp := by
  refine ⟨rfl, rfl, ?_⟩
  intro h
  have := h 0 5 rfl
  simp at this

/-- One range-check case: rows at keys `0 … 19` stamped 1 except the absent
keys, a commit at stamp 2 writing and removing keys, and the range
`lo … lo + n - 1`; `moved` is whether the range's summary moved. -/
structure RangeCase where
  absent : List Nat
  written : List Nat
  removed : List Nat
  lo : Nat
  n : Nat
  moved : Bool

def RangeCase.old (t : RangeCase) : Rows := fun k =>
  if k < 20 ∧ !(t.absent.contains k) then some 1 else none

def RangeCase.commit (t : RangeCase) : Commit :=
  ⟨2, fun k => t.written.contains k, fun k => t.removed.contains k⟩

def RangeCase.summaryMoved (t : RangeCase) : Bool :=
  let new := t.commit.apply t.old
  !(count new t.lo t.n == count t.old t.lo t.n && newest new t.lo t.n == newest t.old t.lo t.n)

def RangeCase.contentMoved (t : RangeCase) : Bool :=
  (List.range t.n).any fun i => t.commit.apply t.old (t.lo + i) != t.old (t.lo + i)

def rangeVector : List RangeCase := [
  ⟨[], [3], [], 0, 5, true⟩,
  ⟨[], [3], [], 5, 5, false⟩,
  ⟨[], [], [7], 5, 5, true⟩,
  ⟨[7], [], [7], 5, 5, false⟩,
  ⟨[7], [7], [], 5, 5, true⟩,
  ⟨[], [12], [12], 10, 5, true⟩,
  ⟨[], [25], [], 0, 20, false⟩,
  ⟨[2, 3], [], [4], 0, 10, true⟩,
  ⟨[], [19], [0], 1, 18, false⟩
]

/-- Every case's expected verdict is the model's, and the summary moves
exactly when the range's content does. -/
theorem range_vector_conforms :
    rangeVector.all (fun t => t.moved == t.summaryMoved && t.moved == t.contentMoved) = true := by
  decide

/-! ## 2. Fail-closed storage errors -/

/-- A row read: the row's value, or a storage failure. -/
inductive Read where
  | ok (value : Nat)
  | failed

/-- The stored rows by key, and the keys whose pages fail to load. -/
structure Store where
  value : Nat → Nat
  failing : Nat → Bool

def Store.read (st : Store) (k : Nat) : Read :=
  if st.failing k then .failed else .ok (st.value k)

/-- Settled outputs by node. -/
abbrev Outputs := Nat → Nat

def set (o : Outputs) (i v : Nat) : Outputs := fun j => if j = i then v else o j

/-- Replaced outputs, newest first: a node and the output it had. -/
abbrev Journal := List (Nat × Nat)

def unwind : Journal → Outputs → Outputs
  | [], o => o
  | (i, v) :: rest, o => unwind rest (set o i v)

/-- Settles each `(node, key)` in order, the node computing `f` of the row at
`key`, journaling the output it replaces; a failed read unwinds the journal.
Returns whether the settlement succeeded and the outputs it leaves. -/
def settle (st : Store) (f : Nat → Nat) : List (Nat × Nat) → Outputs → Journal → Bool × Outputs
  | [], o, _ => (true, o)
  | (i, k) :: rest, o, j =>
    match st.read k with
    | .failed => (false, unwind j o)
    | .ok v => settle st f rest (set o i (f v)) ((i, o i) :: j)

/-- The same nodes settled with every read answering from the stored rows. -/
def settleUnfaulted (st : Store) (f : Nat → Nat) (nodes : List (Nat × Nat)) (o : Outputs) : Outputs :=
  nodes.foldl (fun o node => set o node.1 (f (st.value node.2))) o

theorem set_restore (o : Outputs) (i v : Nat) : set (set o i v) i (o i) = o := by
  funext j
  simp only [set]
  split <;> simp_all

theorem refused_unwinds {st : Store} {f : Nat → Nat} :
    ∀ nodes o j, (settle st f nodes o j).1 = false → (settle st f nodes o j).2 = unwind j o := by
  intro nodes
  induction nodes with
  | nil => intro o j h; simp [settle] at h
  | cons node rest ih =>
    intro o j h
    obtain ⟨i, k⟩ := node
    simp only [settle] at h ⊢
    cases hr : st.read k with
    | failed => rfl
    | ok v =>
      rw [hr] at h
      rw [ih _ _ h]
      simp only [unwind, set_restore]

/-- **Theorem 2a (non-corruption).** A refused settlement leaves every
output exactly as it was before the call. -/
theorem refused_settlement_keeps_outputs {st : Store} {f : Nat → Nat}
    {nodes : List (Nat × Nat)} {o : Outputs}
    (refused : (settle st f nodes o []).1 = false) :
    (settle st f nodes o []).2 = o :=
  refused_unwinds nodes o [] refused

/-- **Theorem 2b (fail-closed).** A failed read of any settled node refuses
the settlement: it is never taken for an absent row. -/
theorem failed_read_refuses {st : Store} {f : Nat → Nat} :
    ∀ nodes o j, (∃ node, node ∈ nodes ∧ st.failing node.2 = true) →
      (settle st f nodes o j).1 = false := by
  intro nodes
  induction nodes with
  | nil => intro o j ⟨_, h, _⟩; simp at h
  | cons node rest ih =>
    intro o j ⟨bad, mem, fails⟩
    obtain ⟨i, k⟩ := node
    simp only [settle]
    cases hr : st.read k with
    | failed => rfl
    | ok v =>
      simp only
      apply ih
      rcases List.mem_cons.mp mem with h | h
      · subst h
        simp [Store.read, fails] at hr
      · exact ⟨bad, h, fails⟩

/-- **Theorem 2c (no derived state from a failure).** A settlement that
succeeds leaves exactly the outputs computed from the rows as stored. -/
theorem accepted_settlement_reads_the_rows {st : Store} {f : Nat → Nat} :
    ∀ nodes o j, (settle st f nodes o j).1 = true →
      (settle st f nodes o j).2 = settleUnfaulted st f nodes o := by
  intro nodes
  induction nodes with
  | nil => intro o j _; rfl
  | cons node rest ih =>
    intro o j h
    obtain ⟨i, k⟩ := node
    simp only [settle] at h ⊢
    cases hr : st.read k with
    | failed => rw [hr] at h; simp at h
    | ok v =>
      rw [hr] at h
      have : st.value k = v := by
        simp only [Store.read] at hr
        split at hr <;> simp_all
      simp only [settleUnfaulted, List.foldl_cons, this]
      exact ih _ _ h

/-- One fault case over readers of keys 100, 200, 300 and 400, each output
`2 * row + 1`, all rows first holding 1: a commit writes `writes`, the pages
of `failing` keys fail to load, and the settlement of the written readers
ends `accepted` with `outputs`. -/
structure FaultCase where
  writes : List (Nat × Nat)
  failing : List Nat
  accepted : Bool
  outputs : List Nat

def readers : List Nat := [100, 200, 300, 400]

def output (v : Nat) : Nat := 2 * v + 1

def FaultCase.store (t : FaultCase) : Store :=
  ⟨fun k => (t.writes.find? (·.1 == k)).map (·.2) |>.getD 1, fun k => t.failing.contains k⟩

/-- The written readers, as `(node, key)` in node order. -/
def FaultCase.dirty (t : FaultCase) : List (Nat × Nat) :=
  ((List.range readers.length).zip readers).filter fun node => t.writes.any (·.1 == node.2)

def FaultCase.result (t : FaultCase) : Bool × List Nat :=
  let settled := settle t.store output t.dirty (fun _ => output 1) []
  (settled.1, (List.range readers.length).map settled.2)

def faultVector : List FaultCase := [
  ⟨[(200, 5)], [], true, [3, 11, 3, 3]⟩,
  ⟨[(200, 5)], [200], false, [3, 3, 3, 3]⟩,
  ⟨[(100, 4), (300, 6)], [300], false, [3, 3, 3, 3]⟩,
  ⟨[(100, 4), (300, 6)], [200], true, [9, 3, 13, 3]⟩,
  ⟨[(100, 2), (200, 3), (300, 4), (400, 5)], [400], false, [3, 3, 3, 3]⟩,
  ⟨[(400, 0)], [100, 200, 300], true, [3, 3, 3, 1]⟩
]

theorem fault_vector_conforms :
    faultVector.all (fun t => t.result == (t.accepted, t.outputs)) = true := by
  decide

/-! ## 3. Fork isolation -/

/-- Pages by id, each mapping offsets to values, and the next unused id. -/
structure Heap where
  page : Nat → Nat → Nat
  next : Nat

/-- A branch's page table: the id of the page holding each of its pages. -/
abbrev Table := Nat → Nat

def Heap.read (h : Heap) (t : Table) (p o : Nat) : Nat := h.page (t p) o

/-- Whether any of the first `pages` pages of `a` is page `id`. -/
def names (a : Table) (pages id : Nat) : Bool := (List.range pages).any fun q => a q == id

/-- Writes `v` at offset `o` of page `p` of branch `b`. A page the other
branch `a` still names is copied to a fresh id first; an unshared page is
written in place. -/
def write (a : Table) (pages : Nat) (s : Heap × Table) (p o v : Nat) : Heap × Table :=
  let (h, b) := s
  if names a pages (b p) then
    let copy := fun o' => if o' = o then v else h.page (b p) o'
    (⟨fun id => if id = h.next then copy else h.page id, h.next + 1⟩,
      fun q => if q = p then h.next else b q)
  else
    (⟨fun id => if id = b p then (fun o' => if o' = o then v else h.page id o') else h.page id,
        h.next⟩, b)

def writes (a : Table) (pages : Nat) (s : Heap × Table) (ws : List (Nat × Nat × Nat)) :
    Heap × Table :=
  ws.foldl (fun s w => write a pages s w.1 w.2.1 w.2.2) s

/-- Every page `a` names was allocated before `h.next`. -/
def Fresh (h : Heap) (a : Table) (pages : Nat) : Prop := ∀ q, q < pages → a q < h.next

theorem names_false {a : Table} {pages id : Nat} (h : names a pages id = false) :
    ∀ q, q < pages → a q ≠ id := by
  intro q hq heq
  have : names a pages id = true := by
    simp only [names, List.any_eq_true, List.mem_range, beq_iff_eq]
    exact ⟨q, hq, heq⟩
  simp_all

theorem write_isolated {a : Table} {pages : Nat} {s : Heap × Table} {p o v : Nat}
    (fresh : Fresh s.1 a pages) :
    Fresh (write a pages s p o v).1 a pages ∧
      ∀ q o', q < pages → (write a pages s p o v).1.read a q o' = s.1.read a q o' := by
  obtain ⟨h, b⟩ := s
  change Fresh h a pages at fresh
  simp only [write]
  split
  · refine ⟨fun q hq => ?_, fun q o' hq => ?_⟩
    · have := fresh q hq
      show a q < h.next + 1
      omega
    · have : a q ≠ h.next := Nat.ne_of_lt (fresh q hq)
      simp [Heap.read, this]
  · rename_i shared
    have apart := names_false (by simpa using shared)
    refine ⟨fresh, fun q o' hq => ?_⟩
    simp [Heap.read, apart q hq]

/-- **Theorem 3 (fork isolation).** However many writes branch `b` makes
after forking from `a`, `a` reads exactly what it read before. -/
theorem fork_isolation {a : Table} {pages : Nat} :
    ∀ (ws : List (Nat × Nat × Nat)) (s : Heap × Table), Fresh s.1 a pages →
      ∀ q o, q < pages → (writes a pages s ws).1.read a q o = s.1.read a q o := by
  intro ws
  induction ws with
  | nil => intro s _ q o _; rfl
  | cons w rest ih =>
    intro s fresh q o hq
    obtain ⟨still, same⟩ := write_isolated (p := w.1) (o := w.2.1) (v := w.2.2) fresh
    simp only [writes, List.foldl_cons] at ih ⊢
    rw [ih _ still q o hq, same q o hq]

/-- The writer reads its own write. -/
theorem write_visible {a : Table} {pages : Nat} {s : Heap × Table} {p o v : Nat} :
    let s' := write a pages s p o v
    s'.1.read s'.2 p o = v := by
  obtain ⟨h, b⟩ := s
  simp only [write]
  split <;> simp [Heap.read]

/-- A fork of a branch with `pages` pages: both name the same pages. -/
def fork (h : Heap) (a : Table) : Heap × Table := (h, a)

/-- One fork case: pages `0 … 3` of 4 offsets, page `p` holding
`10 * p + offset`; the fork writes `ws`, then the original reads `before`
and the fork reads `after` at every page and offset in order. -/
structure ForkCase where
  ws : List (Nat × Nat × Nat)
  before : List Nat
  after : List Nat

def forkHeap : Heap := ⟨fun id o => 10 * id + o, 4⟩

def addresses : List (Nat × Nat) :=
  (List.range 4).flatMap fun p => (List.range 4).map fun o => (p, o)

def ForkCase.result (t : ForkCase) : List Nat × List Nat :=
  let s := writes id 4 (fork forkHeap id) t.ws
  (addresses.map fun (p, o) => s.1.read id p o, addresses.map fun (p, o) => s.1.read s.2 p o)

def forkVector : List ForkCase := [
  ⟨[(1, 2, 99)],
    [0, 1, 2, 3, 10, 11, 12, 13, 20, 21, 22, 23, 30, 31, 32, 33],
    [0, 1, 2, 3, 10, 11, 99, 13, 20, 21, 22, 23, 30, 31, 32, 33]⟩,
  ⟨[(0, 0, 7), (0, 3, 8), (3, 1, 9), (0, 0, 5)],
    [0, 1, 2, 3, 10, 11, 12, 13, 20, 21, 22, 23, 30, 31, 32, 33],
    [5, 1, 2, 8, 10, 11, 12, 13, 20, 21, 22, 23, 30, 9, 32, 33]⟩
]

theorem fork_vector_conforms :
    forkVector.all (fun t => t.result == (t.before, t.after)) = true := by
  decide

end RelationalSignalComposition
