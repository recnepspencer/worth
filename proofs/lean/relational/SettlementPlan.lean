/- Assumptions & Code-Path Map
System guarantee. accepts_iff_lawful and accepted_orders_every_instance
characterize the component certificate. waits_iff_reaches checks the closure
propagated through a clean bridge. declaration_order_is_irrelevant covers
both admission and the canonical output order.
Modeled Rust paths. crates/worth-relational/src/schema/stages/plan.rs
Plan::bind checks the members and the settled subgraph, components supplies
the cycle witness for a nontrivial component. The input is a component with
internal edges, candidate Kahn levels and a common root, not raw DFS stacks.
Acyclic components have no internal edges. Editable expressions are checked
at evaluation. crates/worth-relational/src/schema/dependency.rs resolves index sources (index mutant).
OrderedReady::frontier intersects the resulting predecessor set with busy.
Assumptions. IDs are unique, levels fit, and group height strictly increases
along each condensation edge. Strict descent is checked for each concrete
edge by the predecessor model. Rust tests exercise the actual decomposition,
edge discovery, shuffling, diagnostic selection and the busy mask.
Rust witnesses:
  crates/worth-relational/tests/suite/producer_fences/settlement_plan.rs::condition_between_ranked_families
  crates/worth-relational/tests/suite/producer_fences/settlement_plan.rs::index_sources_are_suppliers
  crates/worth-query-host/tests/suite/settlement_indexes/settlement_plan.rs::a_clean_bridge_still_waits
Unmodeled Rust paths. Representation of bitsets, rank footprints, callback purity.
-/
import Std
namespace SettlementPlan

structure Edge where
  writer : Nat
  reader : Nat
  earlier : Bool
  deriving DecidableEq

structure Component where
  edges : List Edge
  members : List Nat
  -- None denotes an unranked member.
  root : Nat → Option Nat
  formula : Nat → Bool
  level : Nat → Nat
  common : Nat

def ordered (c : Component) (e : Edge) :=
  e.earlier || decide (c.level e.writer < c.level e.reader)

def accepts (c : Component) :=
  c.edges.isEmpty || c.members.all c.formula ||
    (c.members.all (fun v => c.root v == some c.common) && c.edges.all (ordered c))

def Lawful (c : Component) : Prop :=
  c.edges = [] ∨ (∀ v ∈ c.members, c.formula v = true) ∨
    (∀ v ∈ c.members, c.root v = some c.common) ∧
    ∀ e ∈ c.edges, e.earlier = false → c.level e.writer < c.level e.reader

theorem accepts_iff_lawful (c : Component) : accepts c = true ↔ Lawful c := by
  have h (e : Edge) : ordered c e = true ↔
      (e.earlier = false → c.level e.writer < c.level e.reader) := by
    cases he : e.earlier <;> simp [ordered, he]
  simp [accepts, Lawful, List.all_eq_true, h, or_assoc]

theorem accepted_orders_every_instance (c : Component) (ok : accepts c = true)
    (ordinary : ¬ ∀ v ∈ c.members, c.formula v = true)
    (e : Edge) (inside : e ∈ c.edges) (w r : Nat)
    (cut : if e.earlier then w < r else w ≤ r) :
    w < r ∨ w = r ∧ c.level e.writer < c.level e.reader := by
  rcases (accepts_iff_lawful c).mp ok with h | h | ⟨_, h⟩
  · simp [h] at inside
  · exact (ordinary h).elim
  · cases he : e.earlier <;> simp [he] at cut
    · exact (Nat.lt_or_eq_of_le cut).imp_right fun eq => ⟨eq, h e inside he⟩
    · exact .inl cut

def Arc (c : Component) (w r : Nat) : Prop :=
  ∃ e ∈ c.edges, e.writer = w ∧ e.reader = r

theorem rejection_is_a_cycle (c : Component)
    (internal : ∀ e ∈ c.edges, e.reader = e.writer ∨ Relation.TransGen (Arc c) e.reader e.writer)
    (bad : accepts c = false) : ∃ v, Relation.TransGen (Arc c) v v := by
  cases h : c.edges with
  | nil => simp [accepts, h] at bad
  | cons e es =>
    have mem : e ∈ c.edges := by simp [h]
    have arc : Arc c e.writer e.reader := ⟨e, mem, rfl, rfl⟩
    rcases internal e mem with same | path
    · exact ⟨e.writer, .single (same ▸ arc)⟩
    · exact ⟨e.reader, .tail path arc⟩

def canonical (xs : List Nat) := xs.mergeSort (fun a b => decide (a ≤ b))

theorem declaration_order_is_irrelevant (c : Component) (xs : List Nat) (es : List Edge)
    (hp : c.members.Perm xs) (he : c.edges.Perm es) :
    accepts c = accepts {c with members := xs, edges := es} ∧ canonical c.members = canonical xs := by
  constructor
  · have empty : c.edges.isEmpty = es.isEmpty := by
      cases h : c.edges <;> cases g : es <;> simp [h,g] at he ⊢
    simp only [accepts, hp.all_eq, he.all_eq, empty]
    rfl
  · have sorted (l : List Nat) : (canonical l).Pairwise (· ≤ ·) := by
      have h := List.pairwise_mergeSort (le := fun a b : Nat => decide (a ≤ b))
        (by simp; omega) (by simp; omega) l
      simpa [canonical] using h
    exact List.Perm.eq_of_pairwise (fun _ _ _ _ => Nat.le_antisymm)
      (sorted _) (sorted _) ((List.mergeSort_perm _ _).trans (hp.trans (List.mergeSort_perm _ _).symm))

/-- Union each direct supplier and its predecessor mask. -/
def before (edge : Nat → Nat → Prop) : Nat → Nat → Nat → Prop
  | 0, _, _ => False
  | n+1, w, r => edge w r ∨ ∃ b, edge b r ∧ before edge n w b

theorem waits_iff_reaches (edge : Nat → Nat → Prop) (height : Nat → Nat)
    (dag : ∀ a b, edge a b → height a < height b) (w r : Nat) :
    before edge (height r + 1) w r ↔ Relation.TransGen edge w r := by
  have sound (n v : Nat) (h : before edge n w v) : Relation.TransGen edge w v := by
    induction n generalizing v with
    | zero => contradiction
    | succ n ih =>
      rcases h with h | ⟨b, hb, prev⟩
      · exact .single h
      · exact .tail (ih b prev) hb
  refine ⟨sound _ _, fun h => ?_⟩
  suffices ∀ n, height r < n → before edge n w r from this _ (Nat.lt_succ_self _)
  induction h with
  | single e => intro n hn; cases n with
    | zero => omega
    | succ n => exact .inl e
  | @tail b v _ e ih =>
    intro n hn
    cases n with
    | zero => omega
    | succ n => exact .inr ⟨b, e, ih n (by have := dag b v e; omega)⟩

def indexWriters (emitter : Nat) (sources : List Nat) := emitter :: sources

def planVector : List Nat := [10,20,30]
def indexVector : List Nat := [40,50,60]
def mixed : Component := ⟨[⟨20,10,false⟩,⟨30,20,false⟩,⟨10,30,true⟩],
  [30,10,20], fun v => if v = 20 then none else some 1, fun _ => false,
  fun v => 30 - v, 1⟩

theorem plan_vector : canonical mixed.members = planVector ∧
    accepts mixed = false ∧ accepts {mixed with root := fun _ => some 1} = true ∧
    accepts {mixed with root := fun _ => some 1, level := fun _ => 0} = false ∧
    indexWriters 40 [50,60] = indexVector := by
  constructor
  · simp [canonical, mixed, planVector, List.mergeSort]
  · decide
end SettlementPlan
