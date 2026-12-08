import Lean

-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/shared_column.rs:309-319 sha256:3c9f5781aee7c6aa0b31523a9e1442587ea8c00824ffff4275d13f72080adf85
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/shared_column/node.rs:231-282 sha256:69fd6b30c4aad2c6068081660d94f951365a66bbb743348d1e8e060a36a9b53f
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/shared_column/value_delta.rs:25-116 sha256:41120b3ed7986b598b6d7e1dc7db6d52f3309d9c1ff1203aa2003725ba172970
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/shared_column/allocation_delta.rs:11-122 sha256:9e2897879944d0f65445952b0630a89cbd537091e9672478cb51a3cffd0e4fcc
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/record_arena/arena/allocation_delta.rs:34-89 sha256:c19d5db75b11d2f1c9ae2b092e0ca43599f9d60e232a8ca419921d1fe77e8cb9
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/shared_column/selection.rs:4-94 sha256:98c1dd8848ac9f64f356ea5af0fb19af49be20a8d53b5726848bb40faa77b2da
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/shared_column.rs:369-378 sha256:be9c5af59f320cf5ea99cfc5b1fc289f86fcc7031a6081d60c0f4b62128f8453
namespace ColumnPageReuse

inductive Column (α : Type) where
  | absent
  | page (entries : Nat → Option α)
  | branch (children : Nat → Column α)

def selectPage : Column α → List Nat → Option (Nat → Option α)
  | .page entries, [] => some entries
  | .branch children, index :: rest => selectPage (children index) rest
  | _, _ => none

def readPage (page : Option (Nat → Option α)) (size index offset : Nat)
    (fallback : Option α) : Option α :=
  if index < size then (page.bind fun entries => entries offset).or fallback else none

def readColumn (column : Column α) (path : List Nat) (size index offset : Nat)
    (fallback : Option α) : Option α :=
  if index < size then
    ((selectPage column path).bind fun entries => entries offset).or fallback
  else none

theorem selected_page_preserves_value (column : Column α) (path : List Nat)
    (size index offset : Nat) (fallback : Option α) :
    readPage (selectPage column path) size index offset fallback =
      readColumn column path size index offset fallback := rfl

theorem comparing_pages_preserves_decision [DecidableEq α]
    (current previous : Column α) (path : List Nat) (size priorSize index offset : Nat)
    (fallback priorFallback : Option α) :
    decide (readPage (selectPage current path) size index offset fallback ≠
      readPage (selectPage previous path) priorSize index offset priorFallback) =
    decide (readColumn current path size index offset fallback ≠
      readColumn previous path priorSize index offset priorFallback) := rfl

/-- Count branch descents and cell reads for n comparable offsets on one page. -/
def repeatedSteps (depth n : Nat) : Nat := n * (depth + 1)
def retainedSteps (depth n : Nat) : Nat := depth + n

theorem reuse_saves_repeated_descents (depth additional : Nat) :
    repeatedSteps depth (additional + 1) =
      retainedSteps depth (additional + 1) + additional * depth := by
  simp only [repeatedSteps, retainedSteps, Nat.add_mul, Nat.mul_add, Nat.mul_one,
    Nat.one_mul]
  omega

example : readPage (none : Option (Nat → Option Nat)) 42 41 9 (some 2) = some 2 := by decide
example : readPage (none : Option (Nat → Option Nat)) 42 42 10 (some 2) = none := by decide

/-- Align a shorter root by occupying child zero at each missing level. -/
def embed : Nat → Column α → Column α
  | 0, root => root
  | height + 1, root =>
      .branch fun digit => if digit = 0 then embed height root else .absent

def follow : Column α → List Nat → Column α
  | root, [] => root
  | .branch children, digit :: rest => follow (children digit) rest
  | _, _ :: _ => .absent

theorem follow_absent (path : List Nat) : follow (.absent : Column α) path = .absent := by
  cases path <;> rfl

/-- Retaining a node at a prefix selects the same descendant as a fresh lookup. -/
theorem follow_append (root : Column α) (prefixPath suffixPath : List Nat) :
    follow root (prefixPath ++ suffixPath) = follow (follow root prefixPath) suffixPath := by
  induction prefixPath generalizing root with
  | nil => simp [follow]
  | cons digit rest ih =>
      cases root with
      | absent => simp [follow, follow_absent]
      | page entries => simp [follow, follow_absent]
      | branch children => exact ih (children digit)

theorem embedded_first_child (root : Column α) (height : Nat) (path : List Nat) :
    follow (embed (height + 1) root) (0 :: path) = follow (embed height root) path := by
  simp [embed, follow]

theorem embedded_other_child (root : Column α) (height digit : Nat) (path : List Nat)
    (nonzero : digit ≠ 0) :
    follow (embed (height + 1) root) (digit :: path) = .absent := by
  simp [embed, follow, nonzero, follow_absent]

/-- At a changed parent, visiting n children takes one descent per child.
    Restarting at the root pays the entire parent path for each child. -/
theorem carried_parent_steps (parentDepth childCount : Nat) :
    childCount * (parentDepth + 1) = childCount + childCount * parentDepth := by
  simp only [Nat.mul_add, Nat.mul_one]
  omega


/-- Each child index below the selected digit denotes a complete unchanged
    sibling. The selected digit recurses through only its prefix. -/
theorem verified_branch_prefix (previous appended : Nat → Column α) (digit child : Nat)
    (path : List Nat) (covered : child ≤ digit)
    (left : ∀ i, i < digit → previous i = appended i)
    (selected : follow (previous digit) path = follow (appended digit) path) :
    follow (.branch previous) (child :: path) = follow (.branch appended) (child :: path) := by
  rcases Nat.lt_or_eq_of_le covered with before | equal
  · simp [follow, left child before]
  · simpa [follow, equal] using selected

/-- Within the one selected page, every occupied prefix cell is compared. -/
theorem verified_page_prefix (previous appended : Nat → Option α) (offset limit : Nat)
    (within : offset < limit) (same : ∀ row, row < limit → previous row = appended row) :
    readPage (some previous) limit offset offset none =
      readPage (some appended) limit offset offset none := by
  simp [readPage, within, same offset within]

theorem one_append_keeps_selected_value (previous appended : Nat → Option α)
    (row limit : Nat) (inRange : row ≤ limit)
    (same : ∀ cell, cell < limit → previous cell = appended cell) :
    appended row = (if row < limit then previous row else appended limit) := by
  rcases Nat.lt_or_eq_of_le inRange with before | equal
  · simp [before, same row before]
  · simp [equal]

/-- The prefix check visits one branch per level and at most one page. -/
def prefixComparisons (height : Nat) : Nat :=
  height * 32 + 32

theorem append_prefix_bound (height : Nat) : prefixComparisons height = 32 * (height + 1) := by
  simp [prefixComparisons, Nat.mul_add]
  omega

/-- Checking only the selected cell would let an unrelated change through. -/
example : (fun i : Nat => if i == 0 then 9 else 3) 0 ≠
    (fun i : Nat => if i == 0 then 1 else 3) 0 := by decide

/-- A changed page contributes its backing plus any separately owned entries.
    Scalar header columns have no such entries. The Extra column contributes
    entries through its partition-wide deduplication collector. -/
def pageAllocations (node : Nat) (entries : List α) (allocation : α → Option Nat) : List Nat :=
  node :: entries.filterMap allocation

theorem inline_entries_contribute_only_node (node : Nat) (entries : List α)
    (allocation : α → Option Nat) (inlineOnly : ∀ entry ∈ entries, allocation entry = none) :
    pageAllocations node entries allocation = [node] := by
  induction entries with
  | nil => rfl
  | cons entry rest ih =>
      have first := inlineOnly entry (by simp)
      have remaining : ∀ value ∈ rest, allocation value = none := by
        intro value membership
        exact inlineOnly value (by simp [membership])
      simpa [pageAllocations, first] using ih remaining

def entryReads (visitValues : Bool) (pageEntries : Nat) : Nat :=
  if visitValues then pageEntries else 0

theorem node_walk_reads_no_leaf_entries (pageEntries : Nat) :
    entryReads false pageEntries = 0 := rfl

theorem skipping_owned_value_mutant :
    pageAllocations 7 [2] some ≠ [7] := by decide

end ColumnPageReuse
