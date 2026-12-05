/-
32-way persistent column: one copy-on-write path per first write, whose
length is independent of the live row count up to 32,768 rows.

Mirrors
  crates/worth-relational-storage/src/storage/substrate/shared_column/
    fanout.rs     `BRANCH_BITS`, `BRANCH_LEN`, `pages_below`, `span`,
                  `height_for_pages`, `branch_index`
                                        -> `Geometry`, `prod`, `pagesBelow`, `span`,
                                           `heightForPages`, `branchIndex`
    node.rs       `ColumnNode::{get, detach, set}`
                                        -> `get`, `set` (one step per detached node)
  crates/worth-relational-storage/src/storage/substrate/shared_column.rs
                  `SharedColumn::push_using` growth test
                                        -> `pushHeight`, `grow`
                  `SharedColumn::set_shared_in` (root install + one path)
                                        -> `set`

`Node` abstracts the column tree to what addressing reads: a page maps an
in-page offset to an optional carrier, a branch maps a child slot to a child.
`set` is `detach` + `set` along the selected path; its `steps` counts the
nodes that path detaches or allocates, each of which is one node
reservation and one node/array copy in Rust. `binary` runs the same model
code with the replaced 2-way geometry.
-/

-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/shared_column/fanout.rs:9-39 sha256:6de16d77fe8be0be1df4be253514c882b48bb6ed050b117b6d73ee3dc5a08451
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/shared_column/node.rs:111-212 sha256:b5a7b7f4ae108fe4a155c7047b5c879d6a76a6a543f5818315a89516daee8888
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/shared_column.rs:200-216 sha256:1c2a6a06e6c2d6d929c20fd9d594a7faaf1aa4ac6a54d934e4969687a67e2a87
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/shared_column.rs:268-285 sha256:1ae9fc745263c84051bd36ec8a9aa19503fc86be96cb50c6ddf08205796c6a55

namespace SharedColumnFanout

/-! ## Geometry -/

structure Geometry where
  pageLen : Nat
  branchBits : Nat
  deriving Repr

/-- `PAGE_LEN = 32`, `BRANCH_BITS = 5`. -/
def prod : Geometry := ⟨32, 5⟩
/-- Mutant: the replaced binary radix tree. -/
def binary : Geometry := ⟨32, 1⟩

def Geometry.branchLen (g : Geometry) : Nat := 2 ^ g.branchBits
/-- `pages_below` (Rust saturates past `usize`; the model is unbounded). -/
def Geometry.pagesBelow (g : Geometry) (h : Nat) : Nat := 2 ^ (g.branchBits * h)
def Geometry.span (g : Geometry) (h : Nat) : Nat := g.pageLen * g.pagesBelow h

/-- `branch_index`: shift the page ordinal, then mask one digit. -/
def Geometry.branchIndex (g : Geometry) (index height : Nat) : Nat :=
  ((index / g.pageLen) >>> (g.branchBits * (height - 1))) &&& (g.branchLen - 1)

/-- `height_for_pages`: the first height whose root addresses `pages`. -/
def Geometry.heightFrom (g : Geometry) (pages : Nat) : Nat → Nat → Nat
  | 0, h => h
  | fuel + 1, h => if pages ≤ g.pagesBelow h then h else g.heightFrom pages fuel (h + 1)

def Geometry.heightForPages (g : Geometry) (pages : Nat) : Nat := g.heightFrom pages pages 0

theorem pagesBelow_eq_pow (g : Geometry) (h : Nat) : g.pagesBelow h = g.branchLen ^ h := by
  simp [Geometry.pagesBelow, Geometry.branchLen, Nat.pow_mul]

theorem branchLen_pos (g : Geometry) : 0 < g.branchLen := Nat.two_pow_pos _

theorem pagesBelow_pos (g : Geometry) (h : Nat) : 0 < g.pagesBelow h := Nat.two_pow_pos _

/-- The shift-and-mask is the `h`-th base-`branchLen` digit of the page ordinal. -/
theorem branchIndex_eq_digit (g : Geometry) (index h : Nat) :
    g.branchIndex index (h + 1) = index / g.pageLen / g.pagesBelow h % g.branchLen := by
  simp [Geometry.branchIndex, Geometry.branchLen, Geometry.pagesBelow,
    Nat.shiftRight_eq_div_pow, Nat.and_two_pow_sub_one_eq_mod]

theorem branchIndex_lt (g : Geometry) (index h : Nat) :
    g.branchIndex index (h + 1) < g.branchLen := by
  rw [branchIndex_eq_digit]; exact Nat.mod_lt _ (branchLen_pos g)

/-! ## Addressing -/

/-- What a root of height `h` can distinguish: the in-page offset and the page
ordinal modulo the pages it addresses. -/
def key (g : Geometry) (h index : Nat) : Nat × Nat :=
  (index % g.pageLen, index / g.pageLen % g.pagesBelow h)

theorem split_inj {P x y x' y' : Nat} (hP : 0 < P) (hx : x < P) (hx' : x' < P)
    (h : x + P * y = x' + P * y') : x = x' ∧ y = y' := by
  have h1 := congrArg (· % P) h
  have h2 := congrArg (· / P) h
  simp only [Nat.add_mul_mod_self_left, Nat.mod_eq_of_lt hx, Nat.mod_eq_of_lt hx'] at h1
  simp only [Nat.add_mul_div_left _ _ hP, Nat.div_eq_of_lt hx, Nat.div_eq_of_lt hx'] at h2
  exact ⟨h1, by omega⟩

/-- A root one level higher distinguishes exactly one more digit. -/
theorem key_succ (g : Geometry) (h i j : Nat) :
    key g (h + 1) i = key g (h + 1) j ↔
      key g h i = key g h j ∧ g.branchIndex i (h + 1) = g.branchIndex j (h + 1) := by
  simp only [key, branchIndex_eq_digit, pagesBelow_eq_pow, Prod.mk.injEq]
  rw [Nat.mod_pow_succ, Nat.mod_pow_succ]
  have hB := Nat.pow_pos (n := h) (branchLen_pos g)
  constructor
  · rintro ⟨ho, hp⟩
    have := split_inj hB (Nat.mod_lt _ hB) (Nat.mod_lt _ hB) hp
    exact ⟨⟨ho, this.1⟩, this.2⟩
  · rintro ⟨⟨ho, hl⟩, hd⟩
    exact ⟨ho, by rw [hl, hd]⟩

/-- Within the root's span, addressing is the flat index: distinct indices
never share a carrier. -/
theorem key_inj (g : Geometry) (hP : 0 < g.pageLen) {h i j : Nat}
    (hi : i < g.span h) (hj : j < g.span h) : key g h i = key g h j ↔ i = j := by
  have hdi : i / g.pageLen < g.pagesBelow h :=
    (Nat.div_lt_iff_lt_mul hP).2 (by simpa [Geometry.span, Nat.mul_comm] using hi)
  have hdj : j / g.pageLen < g.pagesBelow h :=
    (Nat.div_lt_iff_lt_mul hP).2 (by simpa [Geometry.span, Nat.mul_comm] using hj)
  simp only [key, Prod.mk.injEq, Nat.mod_eq_of_lt hdi, Nat.mod_eq_of_lt hdj]
  constructor
  · rintro ⟨ho, hd⟩
    rw [← Nat.div_add_mod i g.pageLen, ← Nat.div_add_mod j g.pageLen, ho, hd]
  · rintro rfl; exact ⟨rfl, rfl⟩

/-! ## Persistent tree and one copy-on-write path -/

inductive Node (α : Type) where
  | empty
  | page (values : Nat → Option α)
  | branch (children : Nat → Node α)

structure TimeM (α : Type) where
  val : α
  steps : Nat

variable {α : Type}

def pageValues : Node α → Nat → Option α
  | .page v => v
  | _ => fun _ => none

def children : Node α → Nat → Node α
  | .branch k => k
  | _ => fun _ => .empty

def update {β : Type} (f : Nat → β) (d : Nat) (b : β) : Nat → β :=
  fun e => if e = d then b else f e

/-- `ColumnNode::get`; a node of the wrong kind for its height reads nothing. -/
def get (g : Geometry) : Nat → Node α → Nat → Option α
  | 0, .page v, i => v (i % g.pageLen)
  | h + 1, .branch k, i => get g h (k (g.branchIndex i (h + 1))) i
  | _, _, _ => none

/-- `detach` + `set`: each level detaches its node (or allocates a missing
one) and descends into exactly one selected child. -/
def set (g : Geometry) : Nat → Node α → Nat → α → TimeM (Node α)
  | 0, n, i, a => ⟨.page (update (pageValues n) (i % g.pageLen) (some a)), 1⟩
  | h + 1, n, i, a =>
    let d := g.branchIndex i (h + 1)
    let c := set g h (children n d) i a
    ⟨.branch (update (children n) d c.val), c.steps + 1⟩

theorem get_empty (g : Geometry) (h i : Nat) : get g h (Node.empty : Node α) i = none := by
  cases h <;> rfl

theorem get_zero (g : Geometry) (n : Node α) (j : Nat) :
    get g 0 n j = pageValues n (j % g.pageLen) := by
  cases n <;> rfl

theorem get_succ (g : Geometry) (h : Nat) (n : Node α) (j : Nat) :
    get g (h + 1) n j = get g h (children n (g.branchIndex j (h + 1))) j := by
  cases n <;> simp [get, children, get_empty]

/-- Exact TimeM bound: one first write detaches `height + 1` nodes, whatever
the column holds and however many rows it has. -/
theorem set_steps (g : Geometry) (h : Nat) (n : Node α) (i : Nat) (a : α) :
    (set g h n i a).steps = h + 1 := by
  induction h generalizing n with
  | zero => rfl
  | succ h ih => simp [set, ih]

/-- The write is visible exactly at the carriers its root cannot tell apart
from `i`; every other carrier reads as before. -/
theorem get_set (g : Geometry) (h : Nat) (n : Node α) (i j : Nat) (a : α) :
    get g h (set g h n i a).val j =
      if key g h i = key g h j then some a else get g h n j := by
  induction h generalizing n with
  | zero =>
    simp only [set, get_zero, key, Geometry.pagesBelow, Nat.mul_zero,
      Nat.pow_zero, Nat.mod_one, Prod.mk.injEq, and_true]
    by_cases hk : i % g.pageLen = j % g.pageLen
    · simp [pageValues, update, hk]
    · simp [pageValues, update, hk, Ne.symm hk]
  | succ h ih =>
    rw [get_succ g h n j]
    simp only [set, get, update]
    by_cases hd : g.branchIndex j (h + 1) = g.branchIndex i (h + 1)
    · simp only [hd, ite_true, ih, key_succ]
      simp
    · simp only [hd, ite_false, key_succ]
      simp [Ne.symm hd]

/-- Functional equivalence: inside the root's span, `set` is the flat-sequence
update `xs[i] := a`. -/
theorem set_is_flat_update (g : Geometry) (hP : 0 < g.pageLen) {h i j : Nat}
    (hi : i < g.span h) (hj : j < g.span h) (n : Node α) (a : α) :
    get g h (set g h n i a).val j = if i = j then some a else get g h n j := by
  simp only [get_set, key_inj g hP hi hj]

/-! ## Growth keeps every write addressable -/

/-- `allocated_branch(self.root.clone())`: the old root becomes child 0. -/
def grow (root : Node α) : Node α := .branch (update (fun _ => .empty) 0 root)

theorem get_grow (g : Geometry) (hP : 0 < g.pageLen) {h j : Nat} (hj : j < g.span h)
    (root : Node α) : get g (h + 1) (grow root) j = get g h root j := by
  have hdj : j / g.pageLen < g.pagesBelow h :=
    (Nat.div_lt_iff_lt_mul hP).2 (by simpa [Geometry.span, Nat.mul_comm] using hj)
  have hzero : g.branchIndex j (h + 1) = 0 := by
    rw [branchIndex_eq_digit, Nat.div_eq_of_lt hdj, Nat.zero_mod]
  simp [get, grow, update, hzero]

/-- `push_using`'s height for appending at `len`. -/
def pushHeight (g : Geometry) (len h : Nat) : Nat :=
  if len / g.pageLen = g.pagesBelow h then h + 1 else h

/-- Fail-closed growth: from any column with `len ≤ span h`, the appended
index is addressable, so it never aliases an existing carrier. -/
theorem push_target_addressable (g : Geometry) (hP : 0 < g.pageLen) (hb : 0 < g.branchBits)
    {len h : Nat} (hlen : len ≤ g.span h) : len < g.span (pushHeight g len h) := by
  have hm := Nat.div_add_mod len g.pageLen
  have hr := Nat.mod_lt len hP
  have hB : 2 ≤ g.branchLen := by
    have := Nat.pow_le_pow_right (show 0 < 2 by decide) hb
    simpa [Geometry.branchLen] using this
  have hpb := pagesBelow_pos g h
  unfold pushHeight
  split
  · rename_i heq
    simp only [Geometry.span, pagesBelow_eq_pow, Nat.pow_succ] at *
    have : g.pageLen * (g.branchLen ^ h + 1) ≤ g.pageLen * (g.branchLen ^ h * g.branchLen) :=
      Nat.mul_le_mul_left _ (by
        have := Nat.mul_le_mul_left (g.branchLen ^ h) hB
        omega)
    have hlt : len < g.pageLen * (g.branchLen ^ h + 1) := by
      rw [Nat.mul_add, Nat.mul_one, ← heq]; omega
    omega
  · rename_i hne
    have hle : len / g.pageLen ≤ g.pagesBelow h :=
      (Nat.div_le_iff_le_mul_add_pred hP).2 (by
        simp only [Geometry.span] at hlen
        have := Nat.mul_comm g.pageLen (g.pagesBelow h); omega)
    have hlt : len / g.pageLen < g.pagesBelow h := Nat.lt_of_le_of_ne hle hne
    have := (Nat.div_lt_iff_lt_mul hP).1 hlt
    simp only [Geometry.span]; rw [Nat.mul_comm]; exact this

/-- Mutant: appending at `span h` without growing aliases index 0 and
overwrites it. -/
theorem mutant_no_grow_aliases (g : Geometry) (hP : 0 < g.pageLen) (h : Nat)
    (n : Node α) (a : α) : get g h (set g h n (g.span h) a).val 0 = some a := by
  rw [get_set]
  have hk : key g h (g.span h) = key g h 0 := by
    simp [key, Geometry.span, Nat.mul_mod_right, Nat.mul_div_cancel_left _ hP, Nat.mod_self]
  simp [hk]

/-! ## Height, hence path length, is row-count independent -/

theorem heightFrom_le_add (g : Geometry) (pages : Nat) :
    ∀ fuel h, g.heightFrom pages fuel h ≤ h + fuel := by
  intro fuel
  induction fuel with
  | zero => intro h; simp [Geometry.heightFrom]
  | succ fuel ih =>
    intro h; simp only [Geometry.heightFrom]; split
    · omega
    · have := ih (h + 1); omega

theorem heightFrom_le (g : Geometry) (pages k : Nat) (hk : pages ≤ g.pagesBelow k) :
    ∀ fuel h, h ≤ k → k - h ≤ fuel → g.heightFrom pages fuel h ≤ k := by
  intro fuel
  induction fuel with
  | zero => intro h hh hf; simp [Geometry.heightFrom]; omega
  | succ fuel ih =>
    intro h hh hf; simp only [Geometry.heightFrom]; split
    · exact hh
    · rename_i hn
      have : h ≠ k := fun e => hn (e ▸ hk)
      exact ih (h + 1) (by omega) (by omega)

/-- Any row count the height-`k` root addresses gets height at most `k`. -/
theorem heightForPages_le (g : Geometry) {pages k : Nat} (hk : pages ≤ g.pagesBelow k) :
    g.heightForPages pages ≤ k := by
  unfold Geometry.heightForPages
  by_cases hkp : k ≤ pages
  · exact heightFrom_le g pages k hk pages 0 (Nat.zero_le _) (by omega)
  · have := heightFrom_le_add g pages pages 0; omega

/-- The headline bound: up to 1,024 pages (32,768 rows) every first write to a
32-way column detaches at most three nodes. -/
theorem path_copy_at_most_three (pages : Nat) (hp : pages ≤ 1024) (n : Node α) (i : Nat)
    (a : α) : (set prod (prod.heightForPages pages) n i a).steps ≤ 3 := by
  rw [set_steps]
  have := heightForPages_le prod (k := 2) (by simpa [Geometry.pagesBelow, prod] using hp)
  omega

/-! ## Vectors: the commit fixture's column shapes -/

/-- 1k-row fixture (~47 pages) and 10k-row fixture (~469 pages): same 32-way
path, three nodes. -/
theorem fanout_fixture_heights :
    prod.heightForPages 47 = 2 ∧ prod.heightForPages 469 = 2 ∧
      prod.heightForPages 938 = 2 ∧ prod.heightForPages 1024 = 2 := by
  decide

/-- The replaced binary tree: seven nodes per first write at 1k rows, ten at
10k; the copy cost grew with the row count. -/
theorem mutant_binary_path_grows_with_rows (n : Node α) (i : Nat) (a : α) :
    (set binary (binary.heightForPages 47) n i a).steps = 7 ∧
      (set binary (binary.heightForPages 469) n i a).steps = 10 := by
  rw [set_steps, set_steps]
  have h1 : binary.heightForPages 47 = 6 := by decide
  have h2 : binary.heightForPages 469 = 9 := by decide
  simp [h1, h2]

end SharedColumnFanout
