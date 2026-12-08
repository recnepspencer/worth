import Lean

-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/shared_column.rs:321-331 sha256:3c9f5781aee7c6aa0b31523a9e1442587ea8c00824ffff4275d13f72080adf85
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/shared_column/value_delta.rs:38-53 sha256:f5c7eccd6366f82da398e227667433868d3e8532303ea78748f4dfb93193ef9c
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/shared_column/allocation_delta.rs:75-100 sha256:f37d21d16c492f082a0a28516a7d012665531fe62ca0466f819e097817d468af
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

end ColumnPageReuse
