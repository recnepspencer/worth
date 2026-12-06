-- proof-mirror: crates/worth-relational-contracts/src/indexes/data/entry_map.rs:137-142 sha256:27f38f8fa625bc67f904d3be79acacff1a88a902fa866d037093d12a6f882107
-- proof-mirror: crates/worth-relational-contracts/src/indexes/data/entry_map/row_tree.rs:212-220 sha256:f9b19beaaf8f0c402beff4f7755b2e726f1080dd6717658f13cb2996ed397483
-- proof-mirror: crates/worth-relational-contracts/src/indexes/data/entry_map/row_tree.rs:51-179 sha256:7c9a4e53ece551b6d3247af069e8e3adda93ed2d8b5326356ef41b9d8f2e3a03
-- proof-mirror: crates/worth-relational-publication/src/visibility/materialization/read_records/reader/pinned_read/owned_child_lookup.rs:131-139 sha256:c286b056755c13d8f6f58071fc13f802ee28d6a999bdfb04daea065ed250847e
import Lean

namespace DerivedIndexRows

inductive Tree where
  | empty
  | node (left right : Tree)

def height : Tree → Nat
  | .empty => 0
  | .node left right => 1 + max (height left) (height right)

def size : Tree → Nat
  | .empty => 0
  | .node left right => 1 + size left + size right

def balanced : Tree → Prop
  | .empty => True
  | .node left right =>
    balanced left ∧ balanced right ∧
    height left ≤ height right + 1 ∧ height right ≤ height left + 1

/-- Each comparison descends to only one child or finishes at the row. -/
def seekVisits : Tree → List Ordering → Nat
  | .empty, _ => 0
  | .node _ _, [] => 1
  | .node left right, order :: remaining =>
    1 + match order with
      | .gt => seekVisits left remaining
      | .eq => 0
      | .lt => seekVisits right remaining

theorem seek_visits_at_most_height (tree : Tree) (orders : List Ordering) :
    seekVisits tree orders ≤ height tree := by
  induction tree generalizing orders with
  | empty => simp [seekVisits, height]
  | node left right leftBound rightBound =>
    cases orders with
    | nil => simp [seekVisits, height]
    | cons order rest =>
      cases order
      · simp [seekVisits, height]
        exact Nat.le_trans (rightBound rest) (Nat.le_max_right ..)
      · simp [seekVisits, height]
      · simp [seekVisits, height]
        exact Nat.le_trans (leftBound rest) (Nat.le_max_left ..)

theorem balanced_size_lower_bound (k : Nat) (tree : Tree)
    (balance : balanced tree) (deep : 2 * k ≤ height tree) :
    2 ^ k ≤ size tree + 1 := by
  induction k generalizing tree with
  | zero => simp
  | succ k ih =>
    cases tree with
    | empty => simp [height] at deep
    | node left right =>
      obtain ⟨leftBalanced, rightBalanced, leftClose, rightClose⟩ := balance
      simp only [height] at deep
      have leftDeep : 2 * k ≤ height left := by omega
      have rightDeep : 2 * k ≤ height right := by omega
      have leftSize := ih left leftBalanced leftDeep
      have rightSize := ih right rightBalanced rightDeep
      rw [Nat.pow_succ]
      simp only [size]
      omega

theorem seek_is_logarithmic (tree : Tree) (orders : List Ordering) (balance : balanced tree) :
    seekVisits tree orders ≤ 2 * (size tree + 1).log2 + 1 := by
  have lower := balanced_size_lower_bound (height tree / 2) tree balance (by omega)
  have positive : size tree + 1 ≠ 0 := by omega
  have logBound := (Nat.le_log2 positive).2 lower
  have visits := seek_visits_at_most_height tree orders
  omega

end DerivedIndexRows

namespace DerivedIndexRows

open Lean

partial def decodeTree (value : Json) : Except String Tree := do
  if value == .null then return .empty
  let #[left, right] ← value.getArr? | throw "invalid tree node"
  return .node (← decodeTree left) (← decodeTree right)

def decodeOrder : String → Except String Ordering
  | "lt" => .ok .lt
  | "eq" => .ok .eq
  | "gt" => .ok .gt
  | _ => .error "invalid comparison"

def verifyTrace (trace : Json) : Except String Unit := do
  let tree ← decodeTree (← trace.getObjVal? "tree")
  let recordedHeight ← (← trace.getObjVal? "height").getNat?
  let recordedSize ← (← trace.getObjVal? "size").getNat?
  if height tree != recordedHeight || size tree != recordedSize then
    throw "production bucket disagrees with tree metrics"
  let seeks ← (← trace.getObjVal? "seeks").getArr?
  for seek in seeks do
    let orders ← seek.getArr?
    let decoded ← orders.toList.mapM fun order => do decodeOrder (← order.getStr?)
    if seekVisits tree decoded != decoded.length then
      throw "production comparison trace disagrees with tree descent"
    if decoded.length > 2 * (size tree + 1).log2 + 1 then
      throw "production seek exceeded the logarithmic bound"

#eval show IO Unit from do
  if let some directory ← IO.getEnv "WORTH_DST_TRACE_DIR" then
    let trace ← IO.FS.readFile (System.FilePath.mk directory / "derived_index_row_seeks.json")
    match Json.parse trace >>= verifyTrace with
    | .ok () => IO.println "Production row seek conformance passed"
    | .error cause => throw (IO.userError cause)

end DerivedIndexRows
