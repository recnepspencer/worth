/- Assumptions & Code-Path Map
System guarantee: for a fixed parent and role, the preimage determines the
whole discriminator (column_exact). Its typed payload has bounded size
(payload_bound). Any permutation of the parts persists the same successor
list (successors_independent). split_vector_conforms witnesses a high byte
beyond the first word and pins the entire child preimage. sibling_distinct
lifts column_exact through the explicit digest assumption. split_exact,
retire_exact and reachable_exact characterize reachable holders by path.
inverse_heads checks snapshot selection. merge_exact excludes losing subtrees
even with overlapping labels. no_inferred_singleton excludes automatic selection after
disclosure. history_conforms pins the scenario vectors. index_preserved proves
that releasing old claims and installing the winning claims keeps the
inverse relation exact. nearest_shared proves that a one-sided conflict
climbs precisely the missing chain. replay_clock distinguishes a new
retirement from a historical one on a single-parent landing.

Modeled Rust paths:
  crates/worth-schema/src/naming.rs NamingScheme::label frames the
  program, scheme, role namespace and fingerprint. Mutants omit a field or relax
  the column bound. crates/worth-relational/src/naming/name.rs Grammar::mint binds
  the 32-byte parent and length-framed column. Mutants drop the parent, remove the
  length or truncate the column. crates/worth-relational/src/naming/split.rs
  Naming::split sorts successors. Mutant keeps caller order.
  crates/worth-relational/src/naming/ops.rs Naming::retire_record removes a live
  holder. crates/worth-relational/src/naming/resolve.rs resolve_raw selects one
  sibling before descendants walks the subtree. Mutants match a later label or pick
  the first visible holder. crates/worth-home/src/git.rs Home::undo and Home::redo
  switch saved heads. Mutant stays put. crates/worth-relational/src/git/splits.rs
  settle_splits climbs single parents while a disputed record is absent from one
  side. Mutants stop early or pass a shared row. crates/worth-home/src/merging.rs
  Home::three_way_on and crates/worth-relational/src/naming/precedence.rs
  Record::replay_retirement set a new retirement to the predicted clock. Mutants
  copy the source clock or move an old retirement.
  crates/worth-relational/src/git/splits.rs choose_lineages visits the union of
  disputed paths and replaces their proposed writes from one side. Mutants visit
  one side only or retain losing claims. crates/worth-relational/src/git/holders.rs
  reconcile_holders releases old claims before installing the winners. Mutants skip
  a release or a claim. crates/worth-relational/src/git/splits.rs check_links tests
  the parity of the two ends of every changed link. links_preserved checks the
  local step from agreeing prior ends.
Assumptions: canonical worth_value::encode_column bytes and fixed-width
little-endian fields, including the schema digest and wire tag supplied by
worth-value. The digest is deterministic (represented by a Nat in sort order).
Identity after hashing assumes SHA-256 collision resistance. The host suite
typed_splits replays splitVector against a real Draft::split_entity and
observes historyVector, viewerVector, indexVector, overlapVector,
mergeVector, repeatVector and clockVector through host sessions.
A live parent, fresh distinct siblings and writable holders are inputs to
the split transition (Tx::split_entity and Naming::split_entity). The path
model uses symbolic label ids and holder ids. Visibility is an input. Root
occurrence and digest bytes are pinned as inputs, not modeled.
An inverse step means one undoable group with its redo tip still held.
The conflict and its parent chain are inputs. Each node records presence
on both heads (not live status). A collision enters at its parent.
The retirement model takes the merged retired cell and target state as
inputs. A joined history keeps its chosen cell. The fence supplies the
landing clock. Holder claims are those admitted by the collision rule.
Unchanged paths agree on both sides.
Unmodeled Rust paths: authorization, holder availability, commit fencing,
selection of merge bases, per-key conflicts, coalescing nested disputes,
external holder collisions, proof that stored rows implement paths,
recovery and SHA-256 itself.

Rust witnesses:
  crates/worth-query-open/tests/suite/typed_splits/identity.rs::full_column_and_parent_match_the_lean_child_preimage
  crates/worth-query-open/tests/suite/typed_splits/identity.rs::a_different_split_is_a_conflict_and_cannot_publish_mixed_children
  crates/worth-query-open/tests/suite/typed_splits/identity.rs::an_authored_label_selects_a_sibling_before_following_its_lineage
  crates/worth-query-open/tests/suite/typed_splits/identity.rs::overlapping_splits_are_one_choice_on_the_parent_holder
  crates/worth-query-open/tests/suite/typed_splits/identity/repeat.rs::a_changed_rejected_child_reopens_the_enclosing_split
  crates/worth-query-open/tests/suite/typed_splits/movements.rs::split_only_undo_and_redo_need_write_on_the_hidden_child
  crates/worth-query-open/tests/suite/typed_splits/movements/retirement.rs::cherry_picked_split_retires_once_at_the_target_clock
-/

namespace TypedSplit

abbrev Bytes := List Nat

def leBytes (width n : Nat) : Bytes :=
  (List.range width).map fun i => (n / 256 ^ i) % 256

def frame (xs : Bytes) : Bytes := leBytes 8 xs.length ++ xs

def context (program scheme roles ty : Bytes) (version tag revision schema : Nat) : Bytes :=
  frame program ++ frame scheme ++ frame roles ++ frame ty ++
  leBytes 2 version ++ leBytes 2 tag ++ leBytes 2 revision ++ leBytes 8 schema

def child (base parent ctx column : Bytes) : Bytes :=
  base ++ parent ++ [1] ++ frame ctx ++ frame column

theorem column_exact (base parent ctx a b : Bytes)
    (h : child base parent ctx a = child base parent ctx b) : a = b := by
  unfold child at h
  have eq := List.append_cancel_left h
  have tail := congrArg (List.drop 8) eq
  simp [frame, leBytes] at tail
  exact tail

def allowed (size : Nat) : Bool := decide (size ≤ 4096)

theorem payload_bound (base parent ctx col : Bytes) (h : allowed col.length = true) :
    (child base parent ctx col).length ≤ base.length + parent.length + ctx.length + 4113 := by
  simp [allowed] at h
  simp [child, frame, leBytes]
  omega

def successors (mint : Bytes → Nat) (xs : List Bytes) : List Nat :=
  (xs.map mint).mergeSort (fun a b => decide (a ≤ b))

theorem successors_independent (mint : Bytes → Nat) (xs ys : List Bytes)
    (permutation : xs.Perm ys) : successors mint xs = successors mint ys := by
  let cmp := fun a b : Nat => decide (a ≤ b)
  have sorted (l : List Nat) : (l.mergeSort cmp).Pairwise (fun a b => cmp a b) :=
    List.pairwise_mergeSort (le := cmp) (by simp [cmp]; omega) (by simp [cmp]; omega) l
  exact List.Perm.eq_of_pairwise (le := fun a b => cmp a b)
    (by simp [cmp]; intros; omega) (sorted _) (sorted _)
    ((List.mergeSort_perm _ cmp).trans ((permutation.map mint).trans (List.mergeSort_perm _ cmp).symm))

def baseBytes : Bytes := [0, 246, 162, 117, 172, 139, 205, 108, 184, 244, 126, 77, 34, 26, 230, 104, 133, 51, 104, 110, 132, 188, 206, 23, 147, 9, 47, 239, 46, 96, 26, 17, 240, 252, 138, 169, 34, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]
def parentBytes : Bytes := [207, 253, 52, 23, 35, 202, 205, 113, 220, 78, 106, 5, 95, 42, 9, 141, 80, 180, 60, 203, 186, 31, 208, 100, 29, 88, 248, 168, 101, 43, 157, 135]
def exampleContext : Bytes := context [108, 111, 116, 46, 112, 108, 97, 110]
  [108, 111, 116, 46, 110, 97, 109, 101, 115] [108, 111, 116, 46, 114, 111, 108, 101, 115]
  [108, 111, 116, 46, 111, 114, 100, 105, 110, 97, 108] 2 7 3 5064810376058454409
def exampleColumn : Bytes := leBytes 8 6041190562699245449 ++ leBytes 16 (2^96 + 1)

def splitVector : Bytes := [
  0, 246, 162, 117, 172, 139, 205, 108, 184, 244, 126, 77, 34, 26, 230, 104, 133, 51, 104, 110,
  132, 188, 206, 23, 147, 9, 47, 239, 46, 96, 26, 17, 240, 252, 138, 169, 34, 0, 0, 0,
  0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 207, 253, 52, 23, 35, 202, 205,
  113, 220, 78, 106, 5, 95, 42, 9, 141, 80, 180, 60, 203, 186, 31, 208, 100, 29, 88, 248,
  168, 101, 43, 157, 135, 1, 83, 0, 0, 0, 0, 0, 0, 0, 8, 0, 0, 0, 0, 0,
  0, 0, 108, 111, 116, 46, 112, 108, 97, 110, 9, 0, 0, 0, 0, 0, 0, 0, 108, 111,
  116, 46, 110, 97, 109, 101, 115, 9, 0, 0, 0, 0, 0, 0, 0, 108, 111, 116, 46, 114,
  111, 108, 101, 115, 11, 0, 0, 0, 0, 0, 0, 0, 108, 111, 116, 46, 111, 114, 100, 105,
  110, 97, 108, 2, 0, 7, 0, 3, 0, 137, 65, 173, 215, 51, 210, 73, 70, 24, 0, 0,
  0, 0, 0, 0, 0, 137, 119, 33, 38, 207, 158, 214, 83, 1, 0, 0, 0, 0, 0, 0,
  0, 0, 0, 0, 0, 1, 0, 0, 0]

set_option maxRecDepth 4096 in
theorem split_vector_conforms :
    child baseBytes parentBytes exampleContext exampleColumn = splitVector ∧
    allowed 4096 = true ∧ allowed 4097 = false := by decide

/-- Canonical sibling columns distinguish their names under the environment
    assumption that the digest is injective on this set of preimages. -/
theorem sibling_distinct (digest : Bytes → Nat) (base parent ctx a b : Bytes)
    (collisionFree : ∀ x y, digest (child base parent ctx x) = digest (child base parent ctx y) →
      child base parent ctx x = child base parent ctx y)
    (different : a ≠ b) :
    digest (child base parent ctx a) ≠ digest (child base parent ctx b) :=
  fun eq => different (column_exact _ _ _ _ _ (collisionFree _ _ eq))

/-- A path is the sequence of sibling labels under one root. Each label
    stands for its role and entire canonical column. Only live leaves occur. -/
abbrev Path := List Nat
abbrev Leaves := List (Path × Nat)

def retire (xs : Leaves) (p : Path) : Leaves :=
  xs.filter fun x => x.1 != p

def split (xs : Leaves) (p : Path) (parts : List (Nat × Nat)) : Leaves :=
  retire xs p ++ parts.map fun x => (p ++ [x.1], x.2)

theorem split_exact (xs : Leaves) (p : Path) (parts : List (Nat × Nat)) (q : Path) (h : Nat) :
    (q, h) ∈ split xs p parts ↔ ((q, h) ∈ xs ∧ q ≠ p) ∨
      ∃ label, (label, h) ∈ parts ∧ p ++ [label] = q := by
  simp [split, retire]

theorem retire_exact (xs : Leaves) (p q : Path) (h : Nat) :
    (q, h) ∈ retire xs p ↔ (q, h) ∈ xs ∧ q ≠ p := by
  simp [retire]

def reachable (xs : Leaves) (p : Path) : List Nat :=
  (xs.filter fun x => p.isPrefixOf x.1).map Prod.snd

theorem reachable_exact (xs : Leaves) (p : Path) (h : Nat) :
    h ∈ reachable xs p ↔ ∃ q, (q, h) ∈ xs ∧ p.isPrefixOf q = true := by
  simp [reachable]

/-- Toggling a changed link once for each appearance in the two records,
    before and after, must leave it absent from the unmatched set. -/
def unmatched (p c p' c' : Bool) := ((p ^^ c) ^^ p') ^^ c'

theorem links_preserved (p c p' c' : Bool) (prior : p = c)
    (checked : unmatched p c p' c' = false) : p' = c' := by
  cases p <;> cases c <;> cases p' <;> cases c' <;> simp_all [unmatched]

def undo (heads : Leaves × Leaves) : Leaves × Leaves := (heads.2, heads.1)

theorem inverse_heads (before after : Leaves) (p : Path) :
    reachable (undo (before, after)).2 p = reachable before p ∧
    reachable (undo (undo (before, after))).2 p = reachable after p := by
  exact ⟨rfl, rfl⟩

/-- Nearest first, with a final root even if the other head lacks it. -/
def disputeRoot (top : Nat) : List (Nat × Bool) → Nat
  | [] => top
  | (name, shared) :: rest => if shared then name else disputeRoot top rest

theorem nearest_shared (missing : List Nat) (parent top : Nat) (above : List (Nat × Bool)) :
    disputeRoot top (missing.map (fun n => (n, false)) ++ (parent, true) :: above) = parent := by
  induction missing with
  | nil => rfl
  | cons _ _ ih => simpa [disputeRoot] using ih

/-- The target contributes a clock only when it already held a retirement. -/
def retirement (joins : Bool) (prior : Option Nat) (chosen landing : Nat) : Nat :=
  if joins then chosen else prior.getD landing

theorem replay_clock (chosen landing old : Nat) :
    retirement false none chosen landing = landing ∧
    retirement false (some old) chosen landing = old ∧
    retirement true none chosen landing = chosen := by
  exact ⟨rfl, rfl, rfl⟩

/-- Consider the live claims under a single disputed root. Visit paths
    from both sides, replacing every losing entry at a visited path by
    the chosen side's entry, if any. Shared labels may differ in holder. -/
def merge (chosen lost : Leaves) : Leaves :=
  let visited := (chosen ++ lost).map Prod.fst
  (lost.filter fun x => !visited.contains x.1) ++
    (chosen.filter fun x => visited.contains x.1)

theorem merge_exact (chosen lost : Leaves) : merge chosen lost = chosen := by
  let visited := (chosen ++ lost).map Prod.fst
  have keep : chosen.filter (fun x => visited.contains x.1) = chosen := by
    rw [List.filter_eq_self]
    intro x hx
    exact List.contains_iff_mem.mpr (List.mem_map.mpr ⟨x, List.mem_append_left _ hx, rfl⟩)
  have drop : lost.filter (fun x => !visited.contains x.1) = [] := by
    rw [List.filter_eq_nil_iff]
    intro x hx
    have mem : x.1 ∈ visited := List.mem_map.mpr ⟨x, List.mem_append_right _ hx, rfl⟩
    simp [mem]
  unfold merge
  dsimp only
  rw [drop, keep, List.nil_append]

/-- One status tag followed by the disclosed holders. An exact answer alone
    has a leading 1. Ambiguity has a leading 2 even with one visible row. -/
def answer (all : List Nat) (visible : Nat → Bool) : List Nat :=
  match all, all.filter visible with
  | [], _ => [0]
  | [_], [h] => [1, h]
  | _, [] => [3]
  | _, shown => 2 :: shown

theorem no_inferred_singleton (x y : Nat) (xs : List Nat) (visible : Nat → Bool) (h : Nat) :
    answer (x :: y :: xs) visible ≠ [1, h] := by
  unfold answer
  cases List.filter visible (x :: y :: xs) <;> simp

/-- The index is a relation from holder to live path. A batch changes
    exactly the paths in changed. The accepted claims have already passed
    the collision rule. Their order does not affect membership. -/
abbrev Index := List (Nat × Path)

def updateIndex (idx : Index) (changed : List Path) (claims : Leaves) : Index :=
  (idx.filter fun x => !changed.contains x.2) ++ claims.map Prod.swap

def agrees (idx : Index) (xs : Leaves) : Prop :=
  ∀ h p, (h, p) ∈ idx ↔ (p, h) ∈ xs

theorem index_preserved (idx : Index) (xs : Leaves) (changed : List Path)
    (claims : Leaves) (prior : agrees idx xs) :
    agrees (updateIndex idx changed claims)
      ((xs.filter fun x => !changed.contains x.1) ++ claims) := by
  intro h p
  simp [updateIndex, prior h p, Prod.swap]
  grind

def firstSplit := split [([], 0)] [] [(17, 1), (91, 2)]
def nested := split firstSplit [91] [(17, 3), (42, 4)]
def gone := retire nested [17]
def other := split [([], 0)] [] [(8, 3), (9, 4)]
def overlap := split [([], 0)] [] [(17, 3), (2, 2)]
def observe (xs : Leaves) (p : Path) := answer (reachable xs p) (fun _ => true)

/-- A zero means the holder has no name. Otherwise the entry is the
    winning sibling label. The Rust vector checks the actual name bytes. -/
def indexAfter (localSide otherSide : Leaves) : Bytes :=
  let idx := updateIndex (localSide.map Prod.swap) (localSide.map Prod.fst) otherSide
  [1, 2, 3, 4].map fun h => ((idx.lookup h).getD []).headD 0

def changedFork := split other [8] [(17, 5), (91, 6)]
def repeatVector : Bytes := [0, 4, 5, 6, 0, 1, 2]
def clockVector : Bytes := [5, 2, 2]

theorem replay_conforms :
    ([disputeRoot 0 [(3, false)]] ++ reachable (merge changedFork firstSplit) [] ++
     [disputeRoot 0 [(3, false)]] ++ reachable (merge firstSplit changedFork) []) = repeatVector ∧
    [5, retirement false none 5 2, retirement false (some 2) 5 4] = clockVector := by decide

def indexVector : Bytes := [0, 0, 8, 9, 17, 91, 0, 0]
def historyVector : Bytes := [1, 1, 1, 3, 2, 3, 4, 0, 1, 3, 1, 1, 0]
def overlapVector : Bytes := [3, 2, 1, 2]
def mergeVector : Bytes := [3, 4, 1, 2]
def viewerVector : Bytes := [2, 1]

theorem history_conforms :
    observe nested [17] ++ observe nested [91, 17] ++ observe nested [91] ++
    observe gone [17] ++ observe gone [91, 17] ++ observe (undo (nested, gone)).2 [17] ++
    observe (undo (undo (nested, gone))).2 [17] = historyVector ∧
    reachable (merge other firstSplit) [] ++ reachable (merge firstSplit other) [] = mergeVector ∧
    reachable (merge overlap firstSplit) [] ++ reachable (merge firstSplit overlap) [] = overlapVector ∧
    indexAfter firstSplit (merge other firstSplit) ++
      indexAfter firstSplit (merge firstSplit other) = indexVector ∧
    answer (reachable firstSplit []) (fun h => h == 1) = viewerVector := by decide

end TypedSplit
