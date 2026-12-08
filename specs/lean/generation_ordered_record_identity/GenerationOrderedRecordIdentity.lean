/-
Generation-ordered record identities and the routing tree they append to.

Mirrors (worth-store `physical_runtime/record_serving/`)
  identity.rs                         `generation_ordered_allocation_epoch` -> `epoch`
  identity.rs                         `allocate_candidate_record_identities`
                                      (successor generation)                 -> `successor`
  access/manifest_routing/planner/rewrite.rs     `UpdatePlanner::rewrite`,
                                      `write_leaves`, `write_branch_level`   -> `rewrite`
  access/manifest_routing/planner/rewrite.rs     `level_blocks`              -> `levelBlocks`
  access/manifest_routing/planner/assignment.rs  `assign_updates`            -> `route`, `splice`
  access/manifest_routing/planner/leaf_updates.rs `merge_leaf`               -> `merge`
  access/manifest_routing/planner.rs  `incremental_when_packed` (root loop,
                                      packed-height check)                   -> `raise`, `commit`
  worth-store-physical-format `required_tree_level`                          -> `requiredLevel`

A record identity is `(allocation_epoch : [u8; 16], ordinal : u64)` ordered
lexicographically, and the record routing tree is keyed by it. On master the
whole epoch came from `getrandom`, so every batch landed at a uniformly
random position of the tree. The planner's copy-on-write rewrite re-chunks a
touched leaf by capacity, so a middle insert into a full leaf leaves a
one-entry leaf behind; once enough such leaves accumulate the root sits above
`required_tree_level(record_count, capacity)`, the packed-height check in
`incremental_when_packed` fails, and the commit rebuilds the whole tree. The
records re-placed by a tail-page copy-forward were likewise scattered over
unrelated leaves.

Now the epoch is `successor_generation.to_be_bytes() ++ 8 random bytes`, where
`successor_generation = current_root.generation() + 1` (checked). Every record
a commit allocates sorts after every record of every earlier generation, so a
commit only appends at the right edge of the tree.

  * `epoch_strict_mono`, `identity_strict_mono`: a smaller generation gives a
    strictly smaller epoch (and identity) whatever the random suffixes and
    ordinals are; `be_strict_mono` is the big-endian digit lemma under it;
  * `epoch_ne_zero`: a generation `>= 1` never yields the all-zero epoch that
    `PersistedRecordIdentity::new` refuses; `successor_eq_none_iff`: the
    successor generation fails closed exactly at `u64::MAX`;
  * `commit_keeps_packed_height`, `first_commit_is_packed`: appending keys
    greater than every routed key through the planner's own rewrite, merge,
    routing and root loop keeps the tree right-packed and its root level
    equal to `requiredLevel`, so `incremental_when_packed` never falls back
    to the full rebuild;
  * `packed_leaves`, `mem_leaf_at`, `window_leaf_span`: the leaves of a
    right-packed tree are capacity-sized runs of its keys in order, so a
    window of `k` consecutive keys (the newest records, including those a
    tail-page copy-forward re-places) lies in at most `ceil(k / c) + 1`
    leaves, independent of the record count;
  * `levelBlocks_eq_chunks`: `level_blocks`, which moves a level that fits
    one block into it whole instead of copying it, writes exactly the
    capacity runs `chunks` models, and
    `mutant_moving_empty_level_writes_empty_block` shows the empty level must
    stay excluded;
  * `vector_*`: the byte vectors of the Rust identity tests;
  * `mutant_little_endian_prefix_breaks_order`: a little-endian generation
    prefix orders generation 256 before generation 255;
    `mutant_zero_generation_breaks_nonzero`: using the current generation
    (zero for a fresh root) with an all-zero random suffix yields the refused
    all-zero epoch; `mutant_random_position_insert_raises_root`: one key
    inserted in the middle of a right-packed tree (what a random epoch does)
    leaves the root above `requiredLevel`, which is the rebuild trigger.

Drops are not modelled: the claim is about appends and route updates of
existing keys, which is what ordinary commits do to the record tree.
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/identity.rs:31-87 sha256:133634c1691c7b87c0a4e2674fa59e4078a66270c5a58ebadfaca1a6edfbd04a
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/manifest_routing/planner/rewrite.rs:58-173 sha256:dfb018cfb3e75ac8831be4a50de019002146b8c5564e69f1902997bb075bf2ba
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/manifest_routing/planner/rewrite.rs:203-212 sha256:0a582611c68ed0462fa688089f72ab772b1509052b2fc80b70dc74b7b5bb88ae
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/manifest_routing/planner/assignment.rs:13-65 sha256:766963802727386edf4dc8ad4642b8eca172da3a00149cc01feb4c9503bdbc05
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/manifest_routing/planner/leaf_updates.rs:25-104 sha256:d4839f88f02daf763ec38b2ec30d379a54e0f9f963102c90f85bc3487dd62f53
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/manifest_routing/planner.rs:195-220 sha256:67d00ea490df863e4c226105d8b731417db17527e3bb5e912379f387052d439b
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/manifest/routing_tree_height.rs:1-13 sha256:e440e60336576c5d92bef8f52e260473a1f4aa651ec1b9026afb718ad85f57b4

namespace GenerationOrderedRecordIdentity

/-! ## Part 1. The allocation epoch -/

/-- Rust slice `Ord` restricted to strict less-than: lexicographic, a proper
prefix first. -/
def lexLt : List Nat → List Nat → Bool
  | [], [] => false
  | [], _ :: _ => true
  | _ :: _, [] => false
  | x :: xs, y :: ys => decide (x < y) || (decide (x = y) && lexLt xs ys)

/-- `n` big-endian base-256 digits of `g`; `u64::to_be_bytes` is `be 8`. -/
def be : Nat → Nat → List Nat
  | 0, _ => []
  | n + 1, g => be n (g / 256) ++ [g % 256]

/-- `u64::to_le_bytes`, the mutant prefix. -/
def le (n g : Nat) : List Nat := (be n g).reverse

/-- `generation_ordered_allocation_epoch(generation, suffix)`. -/
def epoch (generation : Nat) (suffix : List Nat) : List Nat := be 8 generation ++ suffix

/-- Derived `Ord` of `PersistedRecordIdentity { allocation_epoch, ordinal }`. -/
def identityLt (a b : List Nat × Nat) : Bool :=
  lexLt a.1 b.1 || (decide (a.1 = b.1) && decide (a.2 < b.2))

/-- `current.checked_add(1)` on `u64`. -/
def successor (current : Nat) : Option Nat :=
  if current + 1 < 2 ^ 64 then some (current + 1) else none

theorem length_be : ∀ n g, (be n g).length = n
  | 0, _ => rfl
  | n + 1, g => by simp [be, length_be n]

theorem lexLt_append_of_lexLt :
    ∀ (a b r s : List Nat), a.length = b.length → lexLt a b = true →
      lexLt (a ++ r) (b ++ s) = true
  | [], [], _, _, _, h => by simp [lexLt] at h
  | [], _ :: _, _, _, hl, _ => by simp at hl
  | _ :: _, [], _, _, hl, _ => by simp at hl
  | x :: xs, y :: ys, r, s, hl, h => by
      simp only [List.length_cons, Nat.add_right_cancel_iff] at hl
      simp only [lexLt, Bool.or_eq_true, decide_eq_true_eq, Bool.and_eq_true] at h
      simp only [List.cons_append, lexLt, Bool.or_eq_true, decide_eq_true_eq, Bool.and_eq_true]
      rcases h with h | ⟨rfl, h⟩
      · exact Or.inl h
      · exact Or.inr ⟨rfl, lexLt_append_of_lexLt xs ys r s hl h⟩

theorem lexLt_snoc_of_lt : ∀ (a : List Nat) (x y : Nat), x < y → lexLt (a ++ [x]) (a ++ [y]) = true
  | [], x, y, h => by simp [lexLt, h]
  | z :: zs, x, y, h => by
      simp [lexLt, lexLt_snoc_of_lt zs x y h]

theorem be_strict_mono :
    ∀ (n g₁ g₂ : Nat), g₁ < g₂ → g₂ < 256 ^ n → lexLt (be n g₁) (be n g₂) = true
  | 0, g₁, g₂, h, hb => by simp at hb; omega
  | n + 1, g₁, g₂, h, hb => by
      simp only [be]
      have hdiv : g₂ / 256 < 256 ^ n := by
        rw [Nat.div_lt_iff_lt_mul (by decide)]
        simpa [Nat.pow_succ] using hb
      by_cases hq : g₁ / 256 < g₂ / 256
      · exact lexLt_append_of_lexLt _ _ _ _ (by simp [length_be])
          (be_strict_mono n _ _ hq hdiv)
      · have heq : g₁ / 256 = g₂ / 256 := by
          have := Nat.div_le_div_right (c := 256) (Nat.le_of_lt h)
          omega
        rw [heq]
        exact lexLt_snoc_of_lt _ _ _ (by omega)

theorem pow_256_8 : (256 : Nat) ^ 8 = 2 ^ 64 := by decide

theorem epoch_strict_mono (g₁ g₂ : Nat) (s₁ s₂ : List Nat)
    (h : g₁ < g₂) (hb : g₂ < 2 ^ 64) :
    lexLt (epoch g₁ s₁) (epoch g₂ s₂) = true :=
  lexLt_append_of_lexLt _ _ _ _ (by simp [length_be])
    (be_strict_mono 8 g₁ g₂ h (by rw [pow_256_8]; exact hb))

theorem identity_strict_mono (g₁ g₂ o₁ o₂ : Nat) (s₁ s₂ : List Nat)
    (h : g₁ < g₂) (hb : g₂ < 2 ^ 64) :
    identityLt (epoch g₁ s₁, o₁) (epoch g₂ s₂, o₂) = true := by
  simp [identityLt, epoch_strict_mono g₁ g₂ s₁ s₂ h hb]

theorem be_eq_zero : ∀ (n g : Nat), g < 256 ^ n → be n g = List.replicate n 0 → g = 0
  | 0, g, hb, _ => by simp at hb; omega
  | n + 1, g, hb, hz => by
      simp only [be, List.replicate_succ'] at hz
      have hparts := List.append_inj hz (by simp [length_be])
      have hlow : g % 256 = 0 := by simpa using hparts.2
      have hdiv : g / 256 < 256 ^ n := by
        rw [Nat.div_lt_iff_lt_mul (by decide)]
        simpa [Nat.pow_succ] using hb
      have hhigh := be_eq_zero n (g / 256) hdiv hparts.1
      omega

theorem epoch_ne_zero (g : Nat) (s : List Nat) (hg : 1 ≤ g) (hb : g < 2 ^ 64) :
    epoch g s ≠ List.replicate (8 + s.length) 0 := by
  intro hz
  rw [← List.replicate_append_replicate] at hz
  have hprefix := (List.append_inj hz (by simp [length_be])).1
  have := be_eq_zero 8 g (by rw [pow_256_8]; exact hb) hprefix
  omega

theorem successor_eq_none_iff (g : Nat) (hb : g < 2 ^ 64) :
    successor g = none ↔ g = 2 ^ 64 - 1 := by
  unfold successor
  constructor
  · intro h
    split at h
    · simp at h
    · omega
  · intro h
    split <;> first | rfl | omega

theorem successor_pos (g n : Nat) (h : successor g = some n) : 1 ≤ n ∧ g < n := by
  unfold successor at h
  split at h
  · simp at h; omega
  · simp at h

/-! Byte vectors shared with `identity.rs` tests. -/

theorem vector_generation_one : be 8 1 = [0, 0, 0, 0, 0, 0, 0, 1] := by decide
theorem vector_generation_256 : be 8 256 = [0, 0, 0, 0, 0, 0, 1, 0] := by decide
theorem vector_generation_pattern :
    be 8 0x0102030405060708 = [1, 2, 3, 4, 5, 6, 7, 8] := by decide
theorem vector_generation_max :
    be 8 (2 ^ 64 - 1) = [255, 255, 255, 255, 255, 255, 255, 255] := by decide
theorem vector_successor_max : successor (2 ^ 64 - 1) = none := by decide
theorem vector_epoch_255_before_256 :
    lexLt (epoch 255 [255, 255, 255, 255, 255, 255, 255, 255])
      (epoch 256 [0, 0, 0, 0, 0, 0, 0, 0]) = true := by decide

/-- A little-endian generation prefix puts generation 256 before 255. -/
theorem mutant_little_endian_prefix_breaks_order :
    lexLt (le 8 256 ++ List.replicate 8 0) (le 8 255 ++ List.replicate 8 0) = true := by
  decide

/-- Without the `+ 1`, the generation of a fresh root (zero) and an all-zero
random suffix give the all-zero epoch `PersistedRecordIdentity::new`
refuses. -/
theorem mutant_zero_generation_breaks_nonzero :
    epoch 0 (List.replicate 8 0) = List.replicate 16 0 := by decide

/-! ## Part 2. The record routing tree -/

/-- `chunks(capacity)`: capacity-sized runs, the last one shorter. Explicit
fuel (the list length suffices) keeps it kernel-reducible. -/
def chunksF (c : Nat) : Nat → List α → List (List α)
  | 0, _ => []
  | f + 1, xs => if xs = [] then [] else xs.take c :: chunksF c f (xs.drop c)

def chunks (c : Nat) (xs : List α) : List (List α) := chunksF c xs.length xs

/-- `merge_leaf` on record keys: sorted union, an update replacing the route
of an equal key. -/
def mergeF : Nat → List Nat → List Nat → List Nat
  | 0, xs, ys => xs ++ ys
  | _ + 1, [], ys => ys
  | _ + 1, xs, [] => xs
  | f + 1, x :: xs, y :: ys =>
      if x < y then x :: mergeF f xs (y :: ys)
      else if y < x then y :: mergeF f (x :: xs) ys
      else y :: mergeF f xs ys

def merge (xs ys : List Nat) : List Nat := mergeF (xs.length + ys.length) xs ys

/-- A routing block: a leaf of record keys or a branch of its level. -/
inductive Tree where
  | leaf (keys : List Nat)
  | node (level : Nat) (kids : List Tree)
deriving Repr

def Tree.level : Tree → Nat
  | .leaf _ => 0
  | .node level _ => level

mutual
def Tree.keys : Tree → List Nat
  | .leaf ks => ks
  | .node _ kids => Tree.keysOf kids
def Tree.keysOf : List Tree → List Nat
  | [] => []
  | t :: ts => t.keys ++ Tree.keysOf ts
end

mutual
def Tree.leaves : Tree → List (List Nat)
  | .leaf ks => [ks]
  | .node _ kids => Tree.leavesOf kids
def Tree.leavesOf : List Tree → List (List Nat)
  | [] => []
  | t :: ts => t.leaves ++ Tree.leavesOf ts
end

/-- `child.last() < record`, the predicate `assign_updates` partitions on. -/
def lastBelow (t : Tree) (u : Nat) : Bool :=
  match t.keys.getLast? with
  | some x => decide (x < u)
  | none => true

/-- `partition_point(children, |c| c.last() < record).min(len - 1)`. -/
def route (kids : List Tree) (u : Nat) : Nat :=
  min (kids.findIdx (fun k => !lastBelow k u)) (kids.length - 1)

/-- `rewrite_children`: untouched children are kept, touched ones replaced by
their rewrite. -/
def splice (rw : Tree → List Nat → List Tree) (pick : Nat → Nat) :
    Nat → List Tree → List Nat → List Tree
  | _, [], _ => []
  | i, k :: ks, ups =>
      let mine := ups.filter (fun u => pick u == i)
      (if mine = [] then [k] else rw k mine) ++ splice rw pick (i + 1) ks ups

/-- `UpdatePlanner::rewrite`: a leaf merges and is rewritten as `write_leaves`
chunks; a branch splices its rewritten children and is rewritten as
`write_branch_level` chunks of its level. Fuel bounds the depth. -/
def rewrite (c : Nat) : Nat → Tree → List Nat → List Tree
  | 0, t, _ => [t]
  | _ + 1, .leaf ks, ups => (chunks c (merge ks ups)).map .leaf
  | f + 1, .node l kids, ups =>
      (chunks c (splice (rewrite c f) (route kids) 0 kids ups)).map (.node l)

/-- The root loop of `incremental_when_packed`:
`while roots.len() > 1 { roots = write_parent_level(roots) }`. -/
def raise (c : Nat) : Nat → List Tree → List Tree
  | 0, ts => ts
  | _ + 1, [] => []
  | _ + 1, [t] => [t]
  | f + 1, t :: t₂ :: ts => raise c f ((chunks c (t :: t₂ :: ts)).map (.node (t.level + 1)))

/-- One commit's record-tree publication (`None` root: `write_leaves`). -/
def commit (c : Nat) (root : Option Tree) (ups : List Nat) : Option Tree :=
  let ts := match root with
    | none => (chunks c ups).map .leaf
    | some t => rewrite c (t.level + 1) t ups
  (raise c ts.length ts).head?

/-- `required_tree_level(entry_count, capacity)` for `entry_count >= 1`,
`capacity >= 2`. -/
def levelAux (c : Nat) : Nat → Nat → Nat
  | 0, _ => 0
  | f + 1, nodes => if nodes ≤ 1 then 0 else levelAux c f ((nodes + c - 1) / c) + 1

def requiredLevel (n c : Nat) : Nat := levelAux c n ((n + c - 1) / c)

/-- `incremental_when_packed` keeps the incremental plan exactly when the
root level equals `required_tree_level(record_count)`; otherwise it rebuilds. -/
def keepsIncremental (c : Nat) (root : Tree) : Bool :=
  decide (root.level = requiredLevel root.keys.length c)

/-! ### Right-packed trees -/

def Complete (c : Nat) : Nat → Tree → Prop
  | 0, t => ∃ ks, t = .leaf ks ∧ ks.length = c
  | L + 1, t => ∃ kids, t = .node (L + 1) kids ∧ kids.length = c ∧ ∀ k ∈ kids, Complete c L k

/-- Every block full except the last at each level. -/
def Packed (c : Nat) : Nat → Tree → Prop
  | 0, t => ∃ ks, t = .leaf ks ∧ 1 ≤ ks.length ∧ ks.length ≤ c
  | L + 1, t => ∃ init r, t = .node (L + 1) (init ++ [r]) ∧ init.length + 1 ≤ c ∧
      (∀ k ∈ init, Complete c L k) ∧ Packed c L r

/-- A root: a leaf, or a branch of at least two children. -/
def RootForm (c L : Nat) (t : Tree) : Prop :=
  Packed c L t ∧ (L = 0 ∨ ∃ a b rest, t = .node L (a :: b :: rest))

/-! ### List lemmas -/

theorem chunksF_nil (c : Nat) : ∀ f, chunksF c f ([] : List α) = []
  | 0 => rfl
  | _ + 1 => by simp [chunksF]

/-- Chunking `A ++ [r]` gives full chunks of `A` and a last chunk ending in `r`. -/
theorem chunksF_snoc (c : Nat) (hc : 1 ≤ c) :
    ∀ (f : Nat) (A : List α) (r : α), A.length + 1 ≤ f →
      ∃ cs init, chunksF c f (A ++ [r]) = cs ++ [init ++ [r]] ∧
        (∀ ch ∈ cs, ch.length = c ∧ ∀ y ∈ ch, y ∈ A) ∧
        (∀ y ∈ init, y ∈ A) ∧ init.length + 1 ≤ c ∧ cs.flatten ++ init = A
  | 0, _, _, h => by omega
  | f + 1, A, r, h => by
      by_cases hs : A.length + 1 ≤ c
      · refine ⟨[], A, ?_, by simp, fun y hy => hy, hs, by simp⟩
        have htake : (A ++ [r]).take c = A ++ [r] := List.take_of_length_le (by simpa using hs)
        have hdrop : (A ++ [r]).drop c = [] := List.drop_eq_nil_of_le (by simpa using hs)
        simp [chunksF, htake, hdrop, chunksF_nil]
      · have hle : c ≤ A.length := by omega
        have htake : (A ++ [r]).take c = A.take c := List.take_append_of_le_length hle
        have hdrop : (A ++ [r]).drop c = A.drop c ++ [r] := List.drop_append_of_le_length hle
        obtain ⟨cs, init, heq, hcs, hinit, hlen, hflat⟩ :=
          chunksF_snoc c hc f (A.drop c) r (by simp; omega)
        refine ⟨A.take c :: cs, init, ?_, ?_, ?_, hlen, ?_⟩
        · simp [chunksF, htake, hdrop, heq]
        · intro ch hch
          simp only [List.mem_cons] at hch
          rcases hch with rfl | hch
          · exact ⟨by simp; omega, fun y hy => List.mem_of_mem_take hy⟩
          · exact ⟨(hcs ch hch).1, fun y hy => List.mem_of_mem_drop ((hcs ch hch).2 y hy)⟩
        · exact fun y hy => List.mem_of_mem_drop (hinit y hy)
        · simp [List.append_assoc, hflat]

theorem chunks_snoc (c : Nat) (hc : 1 ≤ c) (A : List α) (r : α) :
    ∃ cs init, chunks c (A ++ [r]) = cs ++ [init ++ [r]] ∧
      (∀ ch ∈ cs, ch.length = c ∧ ∀ y ∈ ch, y ∈ A) ∧
      (∀ y ∈ init, y ∈ A) ∧ init.length + 1 ≤ c ∧ cs.flatten ++ init = A :=
  chunksF_snoc c hc _ A r (by simp)

theorem length_flatten_uniform (c : Nat) :
    ∀ (cs : List (List α)), (∀ ch ∈ cs, ch.length = c) → cs.flatten.length = cs.length * c
  | [], _ => by simp
  | ch :: cs, h => by
      simp only [List.flatten_cons, List.length_append, List.length_cons]
      rw [h ch (by simp), length_flatten_uniform c cs (fun x hx => h x (by simp [hx]))]
      rw [Nat.add_mul, Nat.one_mul, Nat.add_comm]

theorem mergeF_of_lt : ∀ (f : Nat) (xs ys : List Nat),
    (∀ x ∈ xs, ∀ y ∈ ys, x < y) → mergeF f xs ys = xs ++ ys
  | 0, _, _, _ => rfl
  | _ + 1, [], ys, _ => by simp [mergeF]
  | _ + 1, _ :: _, [], _ => by simp [mergeF]
  | f + 1, x :: xs, y :: ys, h => by
      have hxy : x < y := h x (by simp) y (by simp)
      simp only [mergeF, hxy, ite_true, List.cons_append]
      rw [mergeF_of_lt f xs (y :: ys) (fun a ha b hb => h a (by simp [ha]) b hb)]

theorem merge_of_lt (xs ys : List Nat) (h : ∀ x ∈ xs, ∀ y ∈ ys, x < y) :
    merge xs ys = xs ++ ys := mergeF_of_lt _ xs ys h

theorem keysOf_append : ∀ (a b : List Tree), Tree.keysOf (a ++ b) = Tree.keysOf a ++ Tree.keysOf b
  | [], b => by simp [Tree.keysOf]
  | t :: a, b => by simp [Tree.keysOf, keysOf_append a b]

theorem keysOf_map_leaf : ∀ (cs : List (List Nat)), Tree.keysOf (cs.map .leaf) = cs.flatten
  | [] => by simp [Tree.keysOf]
  | ch :: cs => by simp [Tree.keysOf, Tree.keys, keysOf_map_leaf cs]

theorem keysOf_map_node (l : Nat) :
    ∀ (cs : List (List Tree)), Tree.keysOf (cs.map (.node l)) = Tree.keysOf cs.flatten
  | [] => by simp [Tree.keysOf]
  | ch :: cs => by
      simp [Tree.keysOf, Tree.keys, keysOf_map_node l cs, keysOf_append]

theorem keys_sub_keysOf : ∀ (kids : List Tree) (k : Tree), k ∈ kids → ∀ x ∈ k.keys, x ∈ Tree.keysOf kids
  | [], _, h, _, _ => by simp at h
  | t :: ts, k, h, x, hx => by
      simp only [List.mem_cons] at h
      simp only [Tree.keysOf, List.mem_append]
      rcases h with rfl | h
      · exact Or.inl hx
      · exact Or.inr (keys_sub_keysOf ts k h x hx)

theorem level_of_complete (c : Nat) : ∀ L t, Complete c L t → t.level = L
  | 0, _, ⟨_, rfl, _⟩ => rfl
  | _ + 1, _, ⟨_, rfl, _⟩ => rfl

theorem level_of_packed (c : Nat) : ∀ L t, Packed c L t → t.level = L
  | 0, _, ⟨_, rfl, _⟩ => rfl
  | _ + 1, _, ⟨_, _, rfl, _⟩ => rfl

/-! ### Appends keep the tree right-packed -/

theorem splice_last (rw : Tree → List Nat → List Tree) (pick : Nat → Nat) :
    ∀ (init : List Tree) (r : Tree) (i : Nat) (ups : List Nat), ups ≠ [] →
      (∀ u ∈ ups, pick u = i + init.length) →
      splice rw pick i (init ++ [r]) ups = init ++ rw r ups
  | [], r, i, ups, hne, hp => by
      have hall : ups.filter (fun u => pick u == i) = ups :=
        List.filter_eq_self.2 (fun u hu => by simp [hp u hu])
      simp [splice, hall, hne]
  | k :: init, r, i, ups, hne, hp => by
      have hnone : ups.filter (fun u => pick u == i) = [] :=
        List.filter_eq_nil_iff.2 (fun u hu => by simp [hp u hu])
      have ih := splice_last rw pick init r (i + 1) ups hne
        (fun u hu => by rw [hp u hu]; simp; omega)
      simp [splice, hnone, ih]

theorem route_last (init : List Tree) (r : Tree) (u : Nat)
    (h : ∀ x ∈ Tree.keysOf (init ++ [r]), x < u) :
    route (init ++ [r]) u = init.length := by
  have hfind : (init ++ [r]).findIdx (fun k => !lastBelow k u) = (init ++ [r]).length := by
    rw [List.findIdx_eq_length]
    intro k hk
    simp only [Bool.not_eq_false', lastBelow]
    split
    · rename_i x hx
      have hmem : x ∈ k.keys := List.mem_of_getLast? hx
      simpa using h x (keys_sub_keysOf _ k hk x hmem)
    · rfl
  simp [route, hfind]

/-- The step under every append: rewriting a right-packed subtree with keys
above all of its keys yields full trees of its level and one right-packed
last tree, holding its keys followed by the appended ones. -/
theorem rewrite_append (c : Nat) (hc : 2 ≤ c) :
    ∀ (L : Nat) (t : Tree) (ups : List Nat) (f : Nat), Packed c L t → L < f → ups ≠ [] →
      (∀ x ∈ t.keys, ∀ u ∈ ups, x < u) →
      ∃ cs r, rewrite c f t ups = cs ++ [r] ∧ (∀ x ∈ cs, Complete c L x) ∧ Packed c L r ∧
        Tree.keysOf (cs ++ [r]) = t.keys ++ ups ∧
        (cs = [] → ∀ l kids, t = .node l kids → ∃ kids', r = .node l kids' ∧ kids.length ≤ kids'.length)
  | 0, t, ups, f, ⟨ks, ht, hlo, hhi⟩, hf, hne, hlt => by
      subst ht
      obtain ⟨f', rfl⟩ : ∃ f', f = f' + 1 := ⟨f - 1, by omega⟩
      obtain ⟨A, z, hA⟩ := List.eq_nil_or_concat ups |>.resolve_left hne
      rw [List.concat_eq_append] at hA
      have hmerge : merge ks ups = (ks ++ A) ++ [z] := by
        rw [merge_of_lt ks ups (by simpa [Tree.keys] using hlt), hA, List.append_assoc]
      obtain ⟨cs, init, heq, hcs, _, hlen, hflat⟩ := chunks_snoc c (by omega) (ks ++ A) z
      refine ⟨cs.map .leaf, .leaf (init ++ [z]), ?_, ?_, ⟨_, rfl, by simp, by simpa using hlen⟩, ?_, ?_⟩
      · simp only [rewrite, hmerge, heq, List.map_append, List.map_cons, List.map_nil]
      · intro x hx
        simp only [List.mem_map] at hx
        obtain ⟨ch, hch, rfl⟩ := hx
        exact ⟨ch, rfl, (hcs ch hch).1⟩
      · have : Tree.keysOf (cs.map Tree.leaf ++ [Tree.leaf (init ++ [z])]) =
            cs.flatten ++ (init ++ [z]) := by
          rw [keysOf_append, keysOf_map_leaf]; simp [Tree.keysOf, Tree.keys]
        rw [this, ← List.append_assoc, hflat, hA]; simp [Tree.keys]
      · intro _ l kids h; cases h
  | L + 1, t, ups, f, ⟨init, r, ht, hlen, hinit, hr⟩, hf, hne, hlt => by
      subst ht
      obtain ⟨f', rfl⟩ : ∃ f', f = f' + 1 := ⟨f - 1, by omega⟩
      have hkeys : ∀ x ∈ Tree.keysOf (init ++ [r]), ∀ u ∈ ups, x < u := by
        simpa [Tree.keys] using hlt
      have hsplice : splice (rewrite c f') (route (init ++ [r])) 0 (init ++ [r]) ups =
          init ++ rewrite c f' r ups :=
        splice_last _ _ init r 0 ups hne
          (fun u hu => by rw [route_last init r u (fun x hx => hkeys x hx u hu)]; simp)
      have hrkeys : ∀ x ∈ r.keys, ∀ u ∈ ups, x < u :=
        fun x hx => hkeys x (keys_sub_keysOf _ r (by simp) x hx)
      obtain ⟨cs', r', hrw, hcs', hr', hkr, _⟩ := rewrite_append c hc L r ups f' hr (by omega) hne hrkeys
      obtain ⟨cs, init₂, heq, hcs, hinit₂, hlen₂, hflat⟩ := chunks_snoc c (by omega) (init ++ cs') r'
      have hgood : ∀ y ∈ init ++ cs', Complete c L y := by
        intro y hy
        simp only [List.mem_append] at hy
        rcases hy with hy | hy
        · exact hinit y hy
        · exact hcs' y hy
      refine ⟨cs.map (.node (L + 1)), .node (L + 1) (init₂ ++ [r']), ?_, ?_,
        ⟨init₂, r', rfl, hlen₂, fun k hk => hgood k (hinit₂ k hk), hr'⟩, ?_, ?_⟩
      · simp only [rewrite, hsplice, hrw]
        rw [← List.append_assoc, heq]; simp
      · intro x hx
        simp only [List.mem_map] at hx
        obtain ⟨ch, hch, rfl⟩ := hx
        exact ⟨ch, rfl, (hcs ch hch).1, fun k hk => hgood k ((hcs ch hch).2 k hk)⟩
      · have : Tree.keysOf (cs.map (Tree.node (L + 1)) ++ [Tree.node (L + 1) (init₂ ++ [r'])]) =
            Tree.keysOf (cs.flatten ++ (init₂ ++ [r'])) := by
          rw [keysOf_append, keysOf_map_node, keysOf_append]; simp [Tree.keysOf, Tree.keys]
        rw [this, ← List.append_assoc, hflat, List.append_assoc, keysOf_append, hkr]
        simp [Tree.keys, keysOf_append, Tree.keysOf]
      · intro hnil l kids h
        cases h
        have hnil : cs = [] := List.map_eq_nil_iff.1 hnil
        subst hnil
        refine ⟨init₂ ++ [r'], rfl, ?_⟩
        have : init₂ = init ++ cs' := by simpa using hflat
        subst this
        simp

/-! ### The root loop -/

theorem length_chunks_lt (c : Nat) (hc : 2 ≤ c) (a : α) (A : List α) (r : α) :
    (chunks c ((a :: A) ++ [r])).length < ((a :: A) ++ [r]).length := by
  obtain ⟨cs, init, heq, hcs, _, _, hflat⟩ := chunks_snoc c (by omega) (a :: A) r
  have hl := congrArg List.length hflat
  rw [List.length_append, length_flatten_uniform c cs (fun ch h => (hcs ch h).1)] at hl
  rw [heq]
  simp only [List.length_append, List.length_cons, List.length_nil] at hl ⊢
  have : cs.length * 2 ≤ cs.length * c := Nat.mul_le_mul_left _ hc
  omega

theorem raise_packed (c : Nat) (hc : 2 ≤ c) :
    ∀ (f L : Nat) (cs : List Tree) (r : Tree), (cs ++ [r]).length ≤ f + 1 →
      (∀ x ∈ cs, Complete c L x) → Packed c L r → (cs ≠ [] ∨ RootForm c L r) →
      ∃ L' R, raise c f (cs ++ [r]) = [R] ∧ RootForm c L' R
  | f, L, [], r, _, _, _, hroot => by
      have hroot := hroot.resolve_left (by simp)
      refine ⟨L, r, ?_, hroot⟩
      cases f <;> simp [raise]
  | 0, L, a :: cs, r, hlen, _, _, _ => by simp at hlen
  | f + 1, L, a :: cs, r, hlen, hcs, hr, _ => by
      have hal : a.level = L := level_of_complete c L a (hcs a (by simp))
      obtain ⟨cs₂, init₂, heq, hcs₂, hinit₂, hlen₂, hflat⟩ := chunks_snoc c (by omega) (a :: cs) r
      have hshrink := length_chunks_lt c hc a cs r
      obtain ⟨b, rest, hab⟩ : ∃ b rest, (a :: cs) ++ [r] = a :: b :: rest := by
        cases cs <;> simp
      have hstep : raise c (f + 1) ((a :: cs) ++ [r]) =
          raise c f ((cs₂.map (.node (L + 1))) ++ [.node (L + 1) (init₂ ++ [r])]) := by
        rw [hab]
        simp only [raise]
        rw [hal, ← hab, heq, List.map_append]
        rfl
      rw [hstep]
      apply raise_packed c hc f (L + 1)
      · rw [heq] at hshrink; simp at hshrink hlen ⊢; omega
      · intro x hx
        simp only [List.mem_map] at hx
        obtain ⟨ch, hch, rfl⟩ := hx
        exact ⟨ch, rfl, (hcs₂ ch hch).1, fun k hk => hcs k ((hcs₂ ch hch).2 k hk)⟩
      · exact ⟨init₂, r, rfl, hlen₂, fun k hk => hcs k (hinit₂ k hk), hr⟩
      · by_cases hnil : cs₂ = []
        · subst hnil
          have : init₂ = a :: cs := by simpa using hflat
          subst this
          refine Or.inr ⟨⟨a :: cs, r, rfl, hlen₂, hcs, hr⟩, Or.inr ?_⟩
          cases cs with
          | nil => exact ⟨a, r, [], rfl⟩
          | cons b cs => exact ⟨a, b, cs ++ [r], rfl⟩
        · exact Or.inl (by simpa using hnil)

/-! ### Record counts and the required level -/

theorem length_keysOf_uniform (s : Nat) :
    ∀ (kids : List Tree), (∀ k ∈ kids, k.keys.length = s) →
      (Tree.keysOf kids).length = kids.length * s
  | [], _ => by simp [Tree.keysOf]
  | k :: kids, h => by
      simp only [Tree.keysOf, List.length_append, List.length_cons]
      rw [h k (by simp), length_keysOf_uniform s kids (fun x hx => h x (by simp [hx]))]
      rw [Nat.add_mul, Nat.one_mul, Nat.add_comm]

theorem count_complete (c : Nat) : ∀ L t, Complete c L t → t.keys.length = c ^ (L + 1)
  | 0, _, ⟨ks, rfl, h⟩ => by simp [Tree.keys, h]
  | L + 1, _, ⟨kids, rfl, hl, hk⟩ => by
      simp only [Tree.keys]
      rw [length_keysOf_uniform _ kids (fun k hm => count_complete c L k (hk k hm)), hl,
        Nat.pow_succ c (L + 1), Nat.mul_comm]

theorem count_packed (c : Nat) (hc : 2 ≤ c) :
    ∀ L t, Packed c L t → 1 ≤ t.keys.length ∧ t.keys.length ≤ c ^ (L + 1)
  | 0, _, ⟨ks, rfl, hlo, hhi⟩ => by simp [Tree.keys]; omega
  | L + 1, _, ⟨init, r, rfl, hl, hi, hr⟩ => by
      have ih := count_packed c hc L r hr
      simp only [Tree.keys, keysOf_append, List.length_append]
      rw [length_keysOf_uniform _ init (fun k hm => count_complete c L k (hi k hm))]
      have hrk : (Tree.keysOf [r]).length = r.keys.length := by simp [Tree.keysOf]
      rw [hrk]
      have hP : 1 ≤ c ^ (L + 1) := Nat.one_le_pow _ _ (by omega)
      have hmul : init.length * c ^ (L + 1) ≤ (c - 1) * c ^ (L + 1) :=
        Nat.mul_le_mul_right _ (by omega)
      have hsplit : (c - 1) * c ^ (L + 1) + c ^ (L + 1) = c ^ (L + 1 + 1) := by
        rw [Nat.pow_succ c (L + 1), Nat.mul_comm (c ^ (L + 1)) c, ← Nat.succ_mul]
        congr 1; omega
      omega

theorem count_root_lower (c : Nat) (hc : 2 ≤ c) (L : Nat) (t : Tree)
    (h : RootForm c (L + 1) t) : c ^ (L + 1) < t.keys.length := by
  obtain ⟨⟨init, r, rfl, _, hi, hr⟩, hroot⟩ := h
  rcases hroot with h | ⟨a, b, rest, heq⟩
  · omega
  · simp only [Tree.node.injEq] at heq
    obtain ⟨_, hkids⟩ := heq
    cases init with
    | nil => simp at hkids
    | cons a' init =>
      have ha := count_complete c L a' (hi a' (by simp))
      have hr1 := (count_packed c hc L r hr).1
      simp only [Tree.keys, List.cons_append, Tree.keysOf, List.length_append, keysOf_append,
        List.length_nil] at ⊢
      omega

theorem ceil_div_ceil (n a c : Nat) (ha : 1 ≤ a) (hc : 1 ≤ c) :
    ((n + a - 1) / a + c - 1) / c = (n + a * c - 1) / (a * c) := by
  have hac : a ≤ a * c := Nat.le_mul_of_pos_right a hc
  have h1 : (n + a - 1) / a + (c - 1) = (n + a - 1 + a * (c - 1)) / a :=
    (Nat.add_mul_div_left (n + a - 1) (c - 1) (show 0 < a by omega)).symm
  have hmul : a * (c - 1) + a = a * c := by
    rw [← Nat.mul_succ]; congr 1; omega
  have h2 : n + a - 1 + a * (c - 1) = n + a * c - 1 := by omega
  have h3 : (n + a - 1) / a + c - 1 = (n + a - 1) / a + (c - 1) := Nat.add_sub_assoc hc _
  rw [h3, h1, h2, Nat.div_div_eq_div_mul]

theorem ceil_le_one (n p : Nat) (hn : 1 ≤ n) (hp : n ≤ p) : (n + p - 1) / p ≤ 1 := by
  have : (n + p - 1) / p < 2 := (Nat.div_lt_iff_lt_mul (by omega)).2 (by omega)
  omega

theorem one_lt_ceil (n p : Nat) (hp : 1 ≤ p) (h : p < n) : 1 < (n + p - 1) / p :=
  (Nat.le_div_iff_mul_le (by omega)).2 (by omega)

theorem levelAux_eq (c n : Nat) (hc : 2 ≤ c) (hn : 1 ≤ n) (L : Nat)
    (hhi : n ≤ c ^ (L + 1)) (hlo : ∀ j, j < L → c ^ (j + 1) < n) :
    ∀ m j f, j + m = L → m + 1 ≤ f →
      levelAux c f ((n + c ^ (j + 1) - 1) / c ^ (j + 1)) = m
  | 0, j, f, hj, hf => by
      obtain ⟨f', rfl⟩ : ∃ f', f = f' + 1 := ⟨f - 1, by omega⟩
      subst hj
      simp [levelAux, ceil_le_one n _ hn (by simpa using hhi)]
  | m + 1, j, f, hj, hf => by
      obtain ⟨f', rfl⟩ : ∃ f', f = f' + 1 := ⟨f - 1, by omega⟩
      have hpow : 1 ≤ c ^ (j + 1) := Nat.one_le_pow _ _ (by omega)
      have hgt := one_lt_ceil n _ hpow (hlo j (by omega))
      simp only [levelAux, Nat.not_le.2 hgt, ite_false]
      rw [ceil_div_ceil n _ c hpow (by omega), ← Nat.pow_succ]
      rw [levelAux_eq c n hc hn L hhi hlo m (j + 1) f' (by omega) (by omega)]

theorem succ_le_pow (c : Nat) (hc : 2 ≤ c) : ∀ L, L + 1 ≤ c ^ L
  | 0 => by simp
  | L + 1 => by
      have ih := succ_le_pow c hc L
      rw [Nat.pow_succ]
      have : c ^ L * 2 ≤ c ^ L * c := Nat.mul_le_mul_left _ hc
      omega

theorem requiredLevel_eq (c n L : Nat) (hc : 2 ≤ c) (hn : 1 ≤ n)
    (hhi : n ≤ c ^ (L + 1)) (hlo : L = 0 ∨ c ^ L < n) : requiredLevel n c = L := by
  have hlo' : ∀ j, j < L → c ^ (j + 1) < n := by
    intro j hj
    rcases hlo with h | h
    · omega
    · exact Nat.lt_of_le_of_lt (Nat.pow_le_pow_right (by omega) (by omega)) h
  have hfuel : L + 1 ≤ n := by
    rcases hlo with h | h
    · omega
    · have := succ_le_pow c hc L; omega
  have := levelAux_eq c n hc hn L hhi hlo' L 0 n (by omega) hfuel
  simpa [requiredLevel] using this

theorem root_level_is_required (c : Nat) (hc : 2 ≤ c) (L : Nat) (R : Tree)
    (h : RootForm c L R) : requiredLevel R.keys.length c = L := by
  have hcount := count_packed c hc L R h.1
  apply requiredLevel_eq c _ L hc hcount.1 hcount.2
  cases L with
  | zero => exact Or.inl rfl
  | succ L => exact Or.inr (count_root_lower c hc L R h)

theorem flatten_chunksF (c : Nat) (hc : 1 ≤ c) :
    ∀ (f : Nat) (xs : List α), xs.length ≤ f → (chunksF c f xs).flatten = xs
  | 0, xs, h => by simp at h; simp [chunksF, h]
  | f + 1, xs, h => by
      by_cases hx : xs = []
      · simp [chunksF, hx]
      · simp only [chunksF, hx, ite_false, List.flatten_cons]
        rw [flatten_chunksF c hc f (xs.drop c) (by simp; omega), List.take_append_drop]

theorem keysOf_raise (c : Nat) (hc : 1 ≤ c) :
    ∀ (f : Nat) (ts : List Tree), Tree.keysOf (raise c f ts) = Tree.keysOf ts
  | 0, ts => rfl
  | _ + 1, [] => rfl
  | _ + 1, [t] => rfl
  | f + 1, t :: t₂ :: ts => by
      simp only [raise]
      rw [keysOf_raise c hc f, keysOf_map_node, chunks, flatten_chunksF c hc _ _ (Nat.le_refl _)]

/-! ### Commits keep the packed height -/

/-- Main theorem. A commit whose keys all sort after every routed key (what
generation-ordered epochs guarantee) keeps the root a right-packed root whose
level is `required_tree_level` of the new record count, so
`incremental_when_packed` keeps the incremental plan: no full rebuild. -/
theorem commit_keeps_packed_height (c : Nat) (hc : 2 ≤ c) (L : Nat) (t : Tree)
    (ups : List Nat) (ht : RootForm c L t) (hne : ups ≠ [])
    (hlt : ∀ x ∈ t.keys, ∀ u ∈ ups, x < u) :
    ∃ L' R, commit c (some t) ups = some R ∧ RootForm c L' R ∧
      R.keys = t.keys ++ ups ∧ R.level = requiredLevel R.keys.length c ∧
      keepsIncremental c R = true := by
  have hlev : t.level = L := level_of_packed c L t ht.1
  obtain ⟨cs, r, hrw, hcs, hr, hkeys, hgrow⟩ :=
    rewrite_append c hc L t ups (t.level + 1) ht.1 (by omega) hne hlt
  have hroot : cs ≠ [] ∨ RootForm c L r := by
    by_cases hnil : cs = []
    · refine Or.inr ⟨hr, ?_⟩
      rcases ht.2 with h0 | ⟨a, b, rest, rfl⟩
      · exact Or.inl h0
      · obtain ⟨kids', rfl, hk⟩ := hgrow hnil L (a :: b :: rest) rfl
        right
        match kids', hk with
        | a' :: b' :: rest', _ => exact ⟨a', b', rest', rfl⟩
    · exact Or.inl hnil
  obtain ⟨L', R, hraise, hR⟩ :=
    raise_packed c hc (cs ++ [r]).length L cs r (by omega) hcs hr hroot
  have hRkeys : R.keys = t.keys ++ ups := by
    have := keysOf_raise c (by omega) (cs ++ [r]).length (cs ++ [r])
    rw [hraise, hkeys] at this
    simpa [Tree.keysOf] using this
  refine ⟨L', R, ?_, hR, hRkeys, ?_, ?_⟩
  · show (raise c (rewrite c (t.level + 1) t ups).length (rewrite c (t.level + 1) t ups)).head? = some R
    rw [hrw, hraise]; rfl
  · rw [level_of_packed c L' R hR.1, root_level_is_required c hc L' R hR]
  · simp [keepsIncremental, level_of_packed c L' R hR.1, root_level_is_required c hc L' R hR]


/-- The first publication into an empty tree (`write_leaves` then the root
loop) is already a packed root. -/
theorem first_commit_is_packed (c : Nat) (hc : 2 ≤ c) (ups : List Nat) (hne : ups ≠ []) :
    ∃ L R, commit c none ups = some R ∧ RootForm c L R ∧ R.keys = ups ∧
      keepsIncremental c R = true := by
  obtain ⟨A, z, hA⟩ := List.eq_nil_or_concat ups |>.resolve_left hne
  rw [List.concat_eq_append] at hA
  subst hA
  obtain ⟨cs, init, heq, hcs, _, hlen, hflat⟩ := chunks_snoc c (by omega) A z
  have hcomplete : ∀ x ∈ cs.map Tree.leaf, Complete c 0 x := by
    intro x hx
    simp only [List.mem_map] at hx
    obtain ⟨ch, hch, rfl⟩ := hx
    exact ⟨ch, rfl, (hcs ch hch).1⟩
  have hlast : Packed c 0 (Tree.leaf (init ++ [z])) := ⟨_, rfl, by simp, by simpa using hlen⟩
  obtain ⟨L, R, hraise, hR⟩ := raise_packed c hc (cs.map Tree.leaf ++ [Tree.leaf (init ++ [z])]).length 0
    (cs.map Tree.leaf) (Tree.leaf (init ++ [z])) (by omega) hcomplete hlast
    (by by_cases h : cs = [] <;> simp [h, RootForm, hlast])
  have hts : (chunks c (A ++ [z])).map Tree.leaf = cs.map Tree.leaf ++ [Tree.leaf (init ++ [z])] := by
    simp [heq]
  have hkeys : R.keys = A ++ [z] := by
    have := keysOf_raise c (by omega) (cs.map Tree.leaf ++ [Tree.leaf (init ++ [z])]).length
      (cs.map Tree.leaf ++ [Tree.leaf (init ++ [z])])
    rw [hraise, keysOf_append, keysOf_map_leaf] at this
    simpa [Tree.keysOf, Tree.keys, ← List.append_assoc, hflat] using this
  refine ⟨L, R, ?_, hR, hkeys, ?_⟩
  · show (raise c ((chunks c (A ++ [z])).map Tree.leaf).length
      ((chunks c (A ++ [z])).map Tree.leaf)).head? = some R
    rw [hts, hraise]; rfl
  · simp [keepsIncremental, level_of_packed c L R hR.1, root_level_is_required c hc L R hR]

/-! ### Leaf locality of the newest records -/

theorem leavesOf_append : ∀ (a b : List Tree),
    Tree.leavesOf (a ++ b) = Tree.leavesOf a ++ Tree.leavesOf b
  | [], b => by simp [Tree.leavesOf]
  | t :: a, b => by simp [Tree.leavesOf, leavesOf_append a b]

theorem leavesOf_of_each (c : Nat) : ∀ (kids : List Tree),
    (∀ k ∈ kids, (∀ l ∈ k.leaves, l.length = c) ∧ k.leaves.flatten = k.keys) →
      (∀ l ∈ Tree.leavesOf kids, l.length = c) ∧ (Tree.leavesOf kids).flatten = Tree.keysOf kids
  | [], _ => by simp [Tree.leavesOf, Tree.keysOf]
  | k :: ks, h => by
      have hk := h k (by simp)
      have ih := leavesOf_of_each c ks (fun x hx => h x (by simp [hx]))
      simp only [Tree.leavesOf, Tree.keysOf, List.mem_append, List.flatten_append]
      refine ⟨?_, by rw [hk.2, ih.2]⟩
      intro l hl
      rcases hl with hl | hl
      · exact hk.1 l hl
      · exact ih.1 l hl

theorem leaves_complete (c : Nat) :
    ∀ L t, Complete c L t → (∀ l ∈ t.leaves, l.length = c) ∧ t.leaves.flatten = t.keys
  | 0, _, ⟨ks, rfl, h⟩ => by simp [Tree.leaves, Tree.keys, h]
  | L + 1, _, ⟨kids, rfl, _, hk⟩ =>
      leavesOf_of_each c kids (fun k hm => leaves_complete c L k (hk k hm))

/-- The leaves of a right-packed tree are its keys in order, in runs of the
capacity with one last run no longer than the capacity. -/
theorem packed_leaves (c : Nat) :
    ∀ L t, Packed c L t → ∃ full last, t.leaves = full ++ [last] ∧
      (∀ l ∈ full, l.length = c) ∧ last.length ≤ c ∧ (full ++ [last]).flatten = t.keys
  | 0, _, ⟨ks, rfl, _, hhi⟩ => ⟨[], ks, by simp [Tree.leaves], by simp, hhi, by simp [Tree.keys]⟩
  | L + 1, _, ⟨init, r, rfl, _, hi, hr⟩ => by
      obtain ⟨full, last, hl, hfull, hlast, hflat⟩ := packed_leaves c L r hr
      have hinit := leavesOf_of_each c init (fun k hm => leaves_complete c L k (hi k hm))
      refine ⟨Tree.leavesOf init ++ full, last, ?_, ?_, hlast, ?_⟩
      · simp [Tree.leaves, leavesOf_append, Tree.leavesOf, hl]
      · intro l hm
        simp only [List.mem_append] at hm
        rcases hm with hm | hm
        · exact hinit.1 l hm
        · exact hfull l hm
      · simp only [Tree.keys, keysOf_append, List.append_assoc, List.flatten_append]
        rw [hinit.2, ← List.flatten_append, hflat]
        simp [Tree.keysOf]

/-- In capacity-sized runs, the key at position `p` lies in run `p / c`. -/
theorem mem_leaf_at (c : Nat) (hc : 1 ≤ c) :
    ∀ (full : List (List Nat)) (last : List Nat) (p x : Nat),
      (∀ l ∈ full, l.length = c) → last.length ≤ c → (full ++ [last]).flatten[p]? = some x →
      ∃ l, (full ++ [last])[p / c]? = some l ∧ x ∈ l
  | [], last, p, x, _, hlast, h => by
      simp only [List.nil_append, List.flatten_cons, List.flatten_nil, List.append_nil] at h
      have hp : p < last.length := (List.getElem?_eq_some_iff.1 h).1
      exact ⟨last, by simp [Nat.div_eq_of_lt (Nat.lt_of_lt_of_le hp hlast)], List.mem_of_getElem? h⟩
  | l₀ :: full, last, p, x, hfull, hlast, h => by
      have hl₀ : l₀.length = c := hfull l₀ (by simp)
      simp only [List.cons_append, List.flatten_cons] at h
      by_cases hp : p < c
      · rw [List.getElem?_append_left (by omega)] at h
        exact ⟨l₀, by simp [Nat.div_eq_of_lt hp], List.mem_of_getElem? h⟩
      · rw [List.getElem?_append_right (by omega), hl₀] at h
        obtain ⟨l, hl, hx⟩ := mem_leaf_at c hc full last (p - c) x
          (fun l hm => hfull l (by simp [hm])) hlast h
        refine ⟨l, ?_, hx⟩
        rw [Nat.div_eq_sub_div (by omega) (by omega)]
        simpa using hl

/-- A window of `k` consecutive key positions starting at `a` spans leaf
indices `a / c` through `a / c + ceil(k / c)`: at most `ceil(k / c) + 1`
leaves, whatever the record count. -/
theorem window_leaf_span (c a k p : Nat) (hc : 1 ≤ c) (hlo : a ≤ p) (hhi : p < a + k) :
    a / c ≤ p / c ∧ p / c ≤ a / c + (k + c - 1) / c := by
  refine ⟨Nat.div_le_div_right hlo, ?_⟩
  have hsplit : a = c * (a / c) + a % c := (Nat.div_add_mod a c).symm
  have hmod : a % c < c := Nat.mod_lt a (by omega)
  have hp : p ≤ (a % c + (k - 1)) + c * (a / c) := by omega
  calc p / c ≤ ((a % c + (k - 1)) + c * (a / c)) / c := Nat.div_le_div_right hp
    _ = (a % c + (k - 1)) / c + a / c := Nat.add_mul_div_left _ _ (by omega)
    _ ≤ (k + c - 1) / c + a / c := Nat.add_le_add_right (Nat.div_le_div_right (by omega)) _
    _ = a / c + (k + c - 1) / c := Nat.add_comm _ _

/-- The newest `k` keys of a right-packed tree with `n` keys (positions
`n - k` to `n - 1`) lie in leaves `(n - k) / c` to `(n - k) / c + ceil(k / c)`. -/
theorem newest_keys_leaf_span (c L : Nat) (hc : 2 ≤ c) (t : Tree) (ht : Packed c L t)
    (k p x : Nat) (hk : p + k ≥ t.keys.length) (hx : t.keys[p]? = some x) :
    ∃ i l, t.leaves[i]? = some l ∧ x ∈ l ∧ (t.keys.length - k) / c ≤ i ∧
      i ≤ (t.keys.length - k) / c + (k + c - 1) / c := by
  obtain ⟨full, last, hl, hfull, hlast, hflat⟩ := packed_leaves c L t ht
  have hp : p < t.keys.length := (List.getElem?_eq_some_iff.1 hx).1
  rw [← hflat] at hx
  obtain ⟨l, hli, hxl⟩ := mem_leaf_at c (by omega) full last p x hfull hlast hx
  have hspan := window_leaf_span c (t.keys.length - k) k p (by omega) (by omega) (by omega)
  exact ⟨p / c, l, by rw [hl]; exact hli, hxl, hspan.1, hspan.2⟩


/-! ### Vectors and the random-position mutant -/

/-- One commit as the planner runs it: keep the incremental plan when its
root has the packed height, otherwise rebuild a packed tree of all keys
(`rebuild_for_successor_capacity`), counting the rebuild. -/
def step (c : Nat) (state : Option Tree × Nat) (ups : List Nat) : Option Tree × Nat :=
  match commit c state.1 ups with
  | some R => if keepsIncremental c R then (some R, state.2) else (commit c none R.keys, state.2 + 1)
  | none => (none, state.2)

def rebuilds (c : Nat) (batches : List (List Nat)) : Nat :=
  (batches.foldl (step c) (none, 0)).2

/-- Single-record commits with increasing keys (generation-ordered epochs). -/
def orderedBatches (n : Nat) : List (List Nat) := (List.range n).map (fun i => [i + 1])

/-- The same keys in a scattered order (`17 i mod 41` permutes `1..40`), as
uniformly random epochs place them. -/
def scatteredBatches : List (List Nat) := (List.range 40).map (fun i => [(i + 1) * 17 % 41])

theorem vector_ordered_commits_never_rebuild : rebuilds 4 (orderedBatches 40) = 0 := by decide +kernel

theorem vector_ordered_batches_never_rebuild :
    rebuilds 2 ((List.range 12).map (fun i => [3 * i + 1, 3 * i + 2, 3 * i + 3])) = 0 := by decide +kernel

theorem mutant_scattered_commits_rebuild : rebuilds 4 scatteredBatches = 11 := by decide +kernel

/-- One key inserted between routed keys of a right-packed tree leaves the
root above `required_tree_level`: the full-rebuild trigger. -/
theorem mutant_random_position_insert_raises_root :
    ((commit 2 none [10, 20]).bind (fun t => commit 2 (some t) [30])).map (keepsIncremental 2) = some true ∧
    (((commit 2 none [10, 20]).bind (fun t => commit 2 (some t) [30])).bind
      (fun t => commit 2 (some t) [15])).map (keepsIncremental 2) = some false := by decide +kernel

/-! ## Moving an unsplit level -/

/-- `level_blocks`: a level of one to `c` items moves into one block; any
other level is copied out as `chunks`. -/
def levelBlocks {β : Type} (c : Nat) (xs : List β) : List (List β) :=
  if 1 ≤ xs.length ∧ xs.length ≤ c then [xs] else chunks c xs

theorem levelBlocks_eq_chunks {β : Type} (c : Nat) (xs : List β) :
    levelBlocks c xs = chunks c xs := by
  unfold levelBlocks
  split
  · rename_i h
    obtain ⟨h1, hc⟩ := h
    cases xs with
    | nil => simp at h1
    | cons x rest =>
      simp only [chunks, List.length_cons, chunksF, reduceCtorEq, ↓reduceIte,
        List.take_of_length_le hc, List.drop_of_length_le hc]
      cases rest.length <;> simp [chunksF]
  · rfl

/-- Moving the empty level too (`0..=capacity`) would write one empty block
where `chunks` writes none. -/
theorem mutant_moving_empty_level_writes_empty_block :
    (if 0 ≤ ([] : List Nat).length ∧ ([] : List Nat).length ≤ 4 then [([] : List Nat)]
      else chunks 4 []) ≠ chunks 4 [] := by decide

end GenerationOrderedRecordIdentity
