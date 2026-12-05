-- proof-mirror: crates/worth-runtime-world-history-dag/src/dag/mainline_jump.rs:5-22 sha256:35d94ec7da726cc800186763691b22902d92654db2bb4c2ae4109c0428a4ce79
-- proof-mirror: crates/worth-runtime-world/src/history/catalog/mainline.rs:115-131 sha256:55816f00f2348dec2fc2762a286187381146b3a998c606e1014e675991ddadd9
-- proof-mirror: crates/worth-runtime-world/src/history/catalog/mainline.rs:146-190 sha256:3cd2ad639367e88e27d0a37f13ddf7b037e95fbc699ef1b79a395ea9fcec1e33
-- proof-mirror: crates/worth-runtime-world/src/history/catalog/mainline.rs:235-254 sha256:e407e1628786a318754efd85f3b6f4967b45053ba998385b61392052cfd1c2cd
import Std

namespace MainlineHistory

def parentAt (parent : Nat → Nat) : Nat → Nat → Nat
  | 0, commit => commit
  | n + 1, commit => parentAt parent n (parent commit)

theorem parentAt_add (parent : Nat → Nat) (a b commit : Nat) :
    parentAt parent (a + b) commit = parentAt parent b (parentAt parent a commit) := by
  induction a generalizing commit with
  | zero => simp [parentAt]
  | succ a ih =>
    rw [Nat.succ_add]
    simp only [parentAt]
    exact ih (parent commit)

-- The new edge and the two equal prior intervals cover precisely 2s + 1
-- first-parent positions. No alternate parent participates in this equality.
theorem joined_jump_reaches (parent : Nat → Nat) (child span : Nat) :
    parentAt parent span (parentAt parent span (parent child)) =
      parentAt parent (2 * span + 1) child := by
  have sum : 2 * span + 1 = (span + span) + 1 := by omega
  rw [sum, parentAt, parentAt_add]

-- On aligned lines a pair of different jump endpoints certifies that no
-- common ancestor can be skipped in the interval before either endpoint.
theorem distinct_jump_cannot_skip_common {parent : Nat → Nat} {one other jump : Nat}
    (different : parentAt parent jump one ≠ parentAt parent jump other) :
    ∀ distance, distance ≤ jump →
      parentAt parent distance one ≠ parentAt parent distance other := by
  intro distance within shared
  apply different
  have split : jump = distance + (jump - distance) := by omega
  rw [split, parentAt_add, parentAt_add, shared]

def span : Nat → Nat
  | 0 => 1
  | level + 1 => 2 * span level + 1

-- The number of parent/jump moves to find any exact offset inside one
-- skew block. After the single parent edge, at most one complete sub-block
-- is crossed and search continues in at most one sub-block.
def moves : Nat → Nat → Nat
  | 0, offset => if offset = 0 then 0 else 1
  | level + 1, offset =>
    if offset = 0 then 0
    else if offset = span (level + 1) then 1
    else if offset - 1 ≤ span level then 1 + moves level (offset - 1)
    else 2 + moves level (offset - 1 - span level)

theorem block_moves_bounded (level offset : Nat) (within : offset ≤ span level) :
    moves level offset ≤ 2 * level + 1 := by
  induction level generalizing offset with
  | zero =>
    simp only [moves]
    split <;> omega
  | succ level ih =>
    simp only [moves]
    split
    · omega
    split
    · omega
    split
    · have prior := ih (offset - 1) (by omega)
      omega
    · have shape : span (level + 1) = 2 * span level + 1 := rfl
      have prior := ih (offset - 1 - span level) (by omega)
      omega

theorem span_at_least_pow (level : Nat) : 2 ^ level ≤ span level := by
  induction level with
  | zero => decide
  | succ level ih =>
    rw [Nat.pow_succ, span]
    omega

theorem block_moves_logarithmic (level offset : Nat) (within : offset ≤ span level) :
    moves level offset ≤ 2 * (span level).log2 + 1 := by
  have positive : 0 < span level := by
    cases level <;> simp [span]
  have ranked : level ≤ (span level).log2 :=
    (Nat.le_log2 (Nat.ne_of_gt positive)).2 (span_at_least_pow level)
  have bounded := block_moves_bounded level offset within
  omega

-- Walking a run of complete blocks consumes each block in one jump. The
-- first incomplete block is the only one searched internally.
def chainDepth : List Nat → Nat
  | [] => 0
  | level :: rest => span level + chainDepth rest

def chainMoves : List Nat → Nat → Nat
  | [], _ => 0
  | level :: rest, distance =>
    if distance ≤ span level then moves level distance
    else 1 + chainMoves rest (distance - span level)

def strictlyBelow (ceiling : Nat) : List Nat → Prop
  | [] => True
  | level :: rest => level < ceiling ∧ strictlyBelow level rest

theorem strict_block_count (levels : List Nat) (ceiling : Nat)
    (shape : strictlyBelow ceiling levels) : levels.length ≤ ceiling := by
  induction levels generalizing ceiling with
  | nil => simp
  | cons level rest ih =>
    have ordered := shape.1
    have count := ih level shape.2
    simp only [List.length_cons]
    omega

theorem chain_moves_bounded (levels : List Nat) (ceiling distance : Nat)
    (shape : strictlyBelow ceiling levels) (within : distance ≤ chainDepth levels) :
    chainMoves levels distance ≤ levels.length + 2 * ceiling := by
  induction levels generalizing ceiling distance with
  | nil => simp [chainMoves]
  | cons level rest ih =>
    have ordered := shape.1
    simp only [chainMoves, List.length_cons, chainDepth] at *
    split
    · have budget := block_moves_bounded level distance (by assumption)
      omega
    · have budget := ih level (distance - span level) shape.2 (by omega)
      omega

-- A skew sequence may repeat the highest block once. Its remaining ranks
-- strictly descend. The first rank therefore pays for the whole traversal.
theorem chain_moves_logarithmic (level : Nat) (rest : List Nat) (distance : Nat)
    (shape : strictlyBelow (level + 1) rest)
    (within : distance ≤ chainDepth (level :: rest)) :
    chainMoves (level :: rest) distance ≤
      3 * (chainDepth (level :: rest)).log2 + 4 := by
  have count := strict_block_count rest (level + 1) shape
  have depth : 2 ^ level ≤ chainDepth (level :: rest) := by
    have spanBound := span_at_least_pow level
    simp only [chainDepth]
    omega
  have pos : 0 < chainDepth (level :: rest) :=
    Nat.lt_of_lt_of_le (Nat.pow_pos (by decide)) depth
  have ranked : level ≤ (chainDepth (level :: rest)).log2 :=
    (Nat.le_log2 (Nat.ne_of_gt pos)).2 depth
  simp only [chainMoves]
  split
  · have budget := block_moves_bounded level distance (by assumption)
    omega
  · have budget := chain_moves_bounded rest (level + 1) (distance - span level) shape
      (by simp only [chainDepth] at within; omega)

    omega

end MainlineHistory
