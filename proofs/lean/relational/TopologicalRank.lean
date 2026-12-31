/- Assumptions & Code-Path Map
System guarantees: added_edges_preserve_order, accepted,
Delta::rises reads both endpoint ranks. The branch receipt supplies Valid
for this exact family before the delta. touched invalidates that premise
on rank and membership writes (rank_edit_forces_rebuild). Rust controls:
crates/worth-query-host/tests/suite/stockroom/pick_order.rs::edge_only_repair_reads_two_ranks_at_every_owner_size
and crates/worth-query-host/tests/suite/topological_ranks/rank_changes.rs::equal_ranks_follow_entity_order_after_eligible_predecessors.
Other guarantees: rejects_cycle, zero_writes and deterministic.
Modeled Rust paths: crates/worth-relational/src/commit/topological.rs
settle_topological_ranks and Graph::ordered test completeness (missing,
collision mutants) and strict precedence (non-strict mutant). Graph::order selects the least ready
(rank, entity) at each step. The model recomputes readiness from remaining
predecessors in place of cached indegrees (stalled and tie mutants).
slots models sorted BTreeSet iteration on complete, distinct hints, with
dense fallback (densify and reuse collision mutants). Settlement writes
exactly the unequal fields.
Assumptions: Graph::load supplies one finite owner with its internal edges.
Nat models order-preserving entity numbers and u64 positions. The draft
fits in memory and the dense positions fit in u64. An absent rank sorts
at u64::MAX.
Rust witnesses:
  crates/worth-query-host/tests/suite/topological_ranks.rs::disjoint_constraints_reuse_sparse_positions_and_merge_without_choices
  crates/worth-query-host/tests/suite/topological_ranks.rs::crossed_precedence_is_repaired_before_ranked_production
  crates/worth-query-host/tests/suite/topological_ranks/rank_changes.rs::equal_ranks_follow_entity_order_after_eligible_predecessors
  crates/worth-query-host/tests/suite/topological_ranks.rs::cycle_across_kinds_and_branches_blocks_review_and_commit
Unmodeled Rust paths: touch discovery, half-edge maintenance, heap and
map representation, provisional field reconciliation, access and storage.
-/
import Std
namespace TopologicalRank
abbrev Edges := List (Nat × Nat)
abbrev Old := Nat → Option Nat
abbrev Rank := Nat → Nat

def hint (o : Old) (v : Nat) := (o v).getD 18446744073709551615

def Valid (xs : List Nat) (es : Edges) (r : Rank) : Prop :=
  ∀ u ∈ xs, ∀ v ∈ xs, (u ≠ v → r u ≠ r v) ∧ ((u,v) ∈ es → r u < r v)

def fast (xs : List Nat) (es : Edges) (o : Old) :=
  (xs.all fun v => (o v).isSome) &&
  xs.all fun u => xs.all fun v =>
    (decide (u ≠ v → hint o u ≠ hint o v)) &&
    (decide ((u,v) ∈ es → hint o u < hint o v))

theorem fast_iff (xs : List Nat) (es : Edges) (o : Old) :
    fast xs es o = true ↔ (∀ v ∈ xs, (o v).isSome = true) ∧ Valid xs es (hint o) := by
  simp only [fast, Valid, Bool.and_eq_true, List.all_eq_true, decide_eq_true_eq]

def before (o : Old) (a b : Nat) :=
  decide (hint o a < hint o b ∨ (hint o a = hint o b ∧ a ≤ b))

def ready (xs : List Nat) (es : Edges) (v : Nat) :=
  xs.all fun u => !(es.contains (u,v))

def smaller (o : Old) (a b : Nat) := if before o a b then a else b

def least (o : Old) (a : Nat) : Option Nat → Option Nat
  | none => some a
  | some b => some (smaller o a b)

private theorem least_mem (o : Old) (a : Nat) (xs : List Nat)
    (h : xs.foldr (least o) none = some a) : a ∈ xs := by
  induction xs with
  | nil => contradiction
  | cons v vs ih =>
    simp only [List.foldr_cons] at h
    cases e : vs.foldr (least o) none with
    | none => simp [e, least] at h; simp [h]
    | some b =>
      rw [e, least, smaller] at h
      split at h
      · cases h; simp
      · cases h; exact List.mem_cons_of_mem _ (ih e)

def pick (xs : List Nat) (es : Edges) (o : Old) :=
  (xs.filter (ready xs es)).foldr (least o) none

def kahn (es : Edges) (o : Old) : Nat → List Nat → Option Rank
  | 0, xs => if xs.isEmpty then some (fun _ => 0) else none
  | n+1, xs => match pick xs es o with
    | none => none
    | some v => (kahn es o n (xs.filter (· != v))).map fun r u =>
        if u = v then 0 else r u + 1

-- Executable insertion sort for the kernel-checked vectors.
def place (x : Nat) : List Nat → List Nat
  | [] => [x]
  | y :: ys => if x ≤ y then x :: y :: ys else y :: place x ys

def sorted (xs : List Nat) (o : Old) := (xs.map (hint o)).foldr place []

private theorem place_perm (x : Nat) (ys : List Nat) : (place x ys).Perm (x :: ys) := by
  induction ys with
  | nil => exact .refl _
  | cons y ys ih =>
    rw [place]
    split
    · exact .refl _
    · exact (ih.cons y).trans (.swap _ _ _)

private theorem sorted_perm (xs : List Nat) (o : Old) :
    (sorted xs o).Perm (xs.map (hint o)) := by
  unfold sorted
  induction xs with
  | nil => exact .refl _
  | cons x xs ih => exact (place_perm _ _).trans (ih.cons _)

private theorem ordered (xs : List Nat) (o : Old) :
    (sorted xs o).Pairwise (· ≤ ·) := by
  have ins (x : Nat) (ys : List Nat) (h : ys.Pairwise (· ≤ ·)) :
      (place x ys).Pairwise (· ≤ ·) := by
    induction ys with
    | nil => simp [place]
    | cons y ys ih =>
      obtain ⟨bound, rest⟩ := List.pairwise_cons.mp h
      rw [place]
      split
      next xy =>
        refine List.pairwise_cons.mpr ⟨?_, h⟩
        intro z hz
        rcases List.mem_cons.mp hz with rfl | hz
        · exact xy
        · exact Nat.le_trans xy (bound z hz)
      next xy =>
        refine List.pairwise_cons.mpr ⟨?_, ih rest⟩
        intro z hz
        rcases List.mem_cons.mp ((place_perm x ys).mem_iff.mp hz) with rfl | hz
        · omega
        · exact bound z hz
  unfold sorted
  induction xs with
  | nil => simp
  | cons x xs ih => exact ins _ _ ih

def slots (xs : List Nat) (o : Old) : List Nat :=
  if (∀ v ∈ xs, (o v).isSome = true) ∧ (sorted xs o).Pairwise (· < ·)
  then sorted xs o else List.range xs.length

theorem reuse (xs : List Nat) (o : Old)
    (present : ∀ v ∈ xs, (o v).isSome = true) (unique : (xs.map (hint o)).Nodup) :
    (slots xs o).Perm (xs.map (hint o)) := by
  have perm := sorted_perm xs o
  have distinct := perm.nodup_iff.mpr unique
  have strict : (sorted xs o).Pairwise (· < ·) :=
    ((ordered xs o).and distinct).imp (fun h => Nat.lt_of_le_of_ne h.1 h.2)
  simpa only [slots, ite_eq_left (And.intro present strict)] using perm

def settle (xs : List Nat) (es : Edges) (o : Old) : Option Rank :=
  if fast xs es o then some (hint o) else
    (kahn es o xs.length xs).map fun r v => (slots xs o)[r v]?.getD (r v)

private theorem safe (es : Edges) (o : Old) (n : Nat) (xs : List Nat) (r : Rank)
    (h : kahn es o n xs = some r) : Valid xs es r ∧ ∀ v ∈ xs, r v < n := by
  induction n generalizing xs r with
  | zero =>
    cases xs with
    | nil => simp [Valid]
    | cons => simp [kahn] at h
  | succ n ih =>
    simp only [kahn] at h
    split at h
    · contradiction
    next a chosen =>
      have ha := least_mem o a _ chosen
      have readyA := (List.mem_filter.mp ha).2
      simp only [ready, List.all_eq_true, Bool.not_eq_true'] at readyA
      obtain ⟨s, hs, rfl⟩ := Option.map_eq_some_iff.mp h
      obtain ⟨ok, bound⟩ := ih _ s hs
      refine ⟨?_, ?_⟩
      · intro u hu v hv
        by_cases va : v = a
        · subst v
          exact ⟨fun ne => by simp [ne], fun edge => (Bool.false_ne_true ((readyA u hu).symm.trans (List.contains_iff_mem.mpr edge))).elim⟩
        by_cases ua : u = a
        · subst u
          simp [va]
        have valid := ok u (by simp [hu,ua]) v (by simp [hv,va])
        simpa [ua,va] using valid
      · intro v hv
        by_cases va : v = a
        · simp [va]
        · simpa [va] using Nat.succ_lt_succ (bound v (by simp [hv,va]))

private theorem slots_strict (xs : List Nat) (o : Old) :
    (slots xs o).length = xs.length ∧ (slots xs o).Pairwise (· < ·) := by
  unfold slots
  split
  next h => exact ⟨by simpa using (sorted_perm xs o).length_eq, h.2⟩
  next => exact ⟨List.length_range, List.pairwise_lt_range⟩

theorem accepted (xs : List Nat) (es : Edges) (o : Old) (r : Rank)
    (h : settle xs es o = some r) : Valid xs es r := by
  unfold settle at h
  split at h
  next ok => cases h; exact ((fast_iff _ _ _).mp ok).2
  next =>
    obtain ⟨s, hs, rfl⟩ := Option.map_eq_some_iff.mp h
    obtain ⟨valid, bound⟩ := safe es o _ xs s hs
    obtain ⟨len, strict⟩ := slots_strict xs o
    intro u hu v hv
    have a : s u < (slots xs o).length := len.symm ▸ bound u hu
    have b : s v < (slots xs o).length := len.symm ▸ bound v hv
    simp only [List.getElem?_eq_getElem a, List.getElem?_eq_getElem b, Option.getD_some]
    have lt := List.pairwise_iff_getElem.mp strict
    obtain ⟨inj, asc⟩ := valid u hu v hv
    refine ⟨?_, fun e => lt _ _ a b (asc e)⟩
    intro ne
    rcases Nat.lt_or_gt_of_ne (inj ne) with h | h
    · exact Nat.ne_of_lt (lt _ _ a b h)
    · exact Nat.ne_of_gt (lt _ _ b a h)

def Arc (xs : List Nat) (es : Edges) (u v : Nat) := u ∈ xs ∧ v ∈ xs ∧ (u,v) ∈ es

theorem rejects_cycle (xs : List Nat) (es : Edges) (o : Old) (v : Nat)
    (cycle : Relation.TransGen (Arc xs es) v v) : settle xs es o = none := by
  cases h : settle xs es o with
  | none => rfl
  | some r =>
    have asc : ∀ a b, Relation.TransGen (Arc xs es) a b → r a < r b := by
      intro a b path
      induction path with
      | single e => exact (accepted xs es o r h _ e.1 _ e.2.1).2 e.2.2
      | tail _ e ih => exact Nat.lt_trans ih ((accepted xs es o r h _ e.1 _ e.2.1).2 e.2.2)
    exact (Nat.lt_irrefl _ (asc v v cycle)).elim

theorem zero_writes (xs : List Nat) (es : Edges) (o : Old) :
    (∃ r, settle xs es o = some r ∧ ∀ v ∈ xs, o v = some (r v)) ↔
      (∀ v ∈ xs, (o v).isSome = true) ∧ Valid xs es (hint o) := by
  constructor
  · rintro ⟨r,h,same⟩
    refine ⟨fun v hv => by simp [same v hv], ?_⟩
    intro u hu v hv
    simpa [hint, same u hu, same v hv] using accepted xs es o r h u hu v hv
  · intro ok
    refine ⟨hint o, by simp [settle, (fast_iff _ _ _).mpr ok], ?_⟩
    intro v hv
    have present := ok.1 v hv
    cases h : o v <;> simp [hint, h] at present ⊢

private theorem pick_perm (o : Old) {xs ys : List Nat} {es fs : Edges}
    (p : xs.Perm ys) (q : es.Perm fs) : pick xs es o = pick ys fs o := by
  have same : ready xs es = ready ys fs := by
    funext v
    simp only [ready, p.all_eq, q.contains_eq]
  unfold pick
  rw [same]
  apply (p.filter _).foldr_eq'
  intro x _ y _ z
  cases z <;> simp only [least, Option.some.injEq, smaller, before, decide_eq_true_eq]
  all_goals
    repeat' split
    all_goals omega

theorem deterministic (o : Old) (xs ys : List Nat) (es fs : Edges)
    (p : xs.Perm ys) (q : es.Perm fs) : settle xs es o = settle ys fs o := by
  have k : ∀ n a b, List.Perm a b → kahn es o n a = kahn fs o n b := by
    intro n
    induction n with
    | zero =>
      intro a b eq
      have len := eq.length_eq
      cases a <;> cases b <;> simp_all [kahn]
    | succ n ih =>
      intro a b eq
      simp only [kahn, pick_perm o eq q]
      split
      · rfl
      · rw [ih _ _ (eq.filter _)]
  have same : fast xs es o = fast ys fs o := by
    simp only [fast, p.all_eq, q.mem_iff]
  have eq : sorted xs o = sorted ys o := by
    exact List.Perm.eq_of_pairwise (fun _ _ _ _ => Nat.le_antisymm)
      (ordered xs o) (ordered ys o)
      ((sorted_perm xs o).trans ((p.map _).trans (sorted_perm ys o).symm))
  have seq : slots xs o = slots ys o := by
    simp only [slots, eq, p.mem_iff, p.length_eq]
  simp only [settle, same, seq, p.length_eq, k _ _ _ p]

def nodes : List Nat := [0,1,2,3,4]
def base : Edges := [(0,1),(0,2),(0,3),(0,4)]
def prior : Old := fun i => [0,10,20,30,5][i]?
def crossed : List Nat := [0,30,5,10,20]
def original : Old := fun i => [0,10,20,30,40][i]?
def sparse : List Nat := [0,10,20,40,30]
def tied : List Nat := [0,1,2,3,4]
theorem witnesses :
    (settle nodes ((3,4)::(4,1)::base) prior).map (nodes.map ·) = some crossed ∧
    (settle nodes ((4,3)::base) original).map (nodes.map ·) = some sparse ∧
    (settle nodes base (fun _ => some 7)).map (nodes.map ·) = some tied ∧
    (settle nodes ((1,2)::(2,1)::base) prior).isNone = true ∧
    (settle nodes [(2,2)] prior).isNone = true ∧
    fast [0] [] (fun _ => none) = false := by decide +kernel

def reusable (marker rankWrite memberWrite : Bool) (added : Edges) (r : Rank) :=
  marker && !rankWrite && !memberWrite && added.all fun e => decide (r e.1 < r e.2)

theorem rank_edit_forces_rebuild (marker moved : Bool) (added : Edges) (r : Rank) :
    reusable marker true moved added r = false := by simp [reusable]

theorem added_edges_preserve_order (xs : List Nat) (old kept added : Edges) (r : Rank)
    (valid : Valid xs old r) (subset : ∀ e ∈ kept, e ∈ old)
    (pass : reusable true false false added r = true) :
    Valid xs (kept ++ added) r := by
  simp only [reusable, Bool.and_eq_true, List.all_eq_true, decide_eq_true_eq] at pass
  intro u hu v hv
  obtain ⟨distinct, ordered⟩ := valid u hu v hv
  refine ⟨distinct, ?_⟩
  intro h
  rcases List.mem_append.mp h with h | h
  · exact ordered (subset _ h)
  · exact pass.2 (u,v) h

end TopologicalRank
