/- Assumptions & Code-Path Map
System guarantees: labels_eq_iff_connected, repair_eq_cold, label_least_member,
prescribed_separate and cut_visits_within_component.
Modeled Rust paths: crates/worth-relational/src/components.rs::Components::repair
and crates/worth-relational/src/kernel/components.rs::conducts, prefer_member.
Assumptions: one admitted owner, Nat ranks preserve EntityId order. The mobile
list excludes world and prescribed members. The edges are authored images
(after replacement by identity), including suppressed rows. Both ends of
changed conducting edges and all changes of mobility are repair seeds.
The frame hypothesis is essential (missed_cut). The component_vector witness
and mutants exercise suppression, direction, ground, replacement and cuts.
Rust witnesses:
  crates/worth-relational/tests/suite/components.rs::component_vector_matches_the_lean_repair_trace.
Unmodeled: owner and disclosure admission, storage, publication, traversal
order, and the insertion optimization contracting intact old components.
-/
import Std
namespace Components

structure Graph where
  mobile : List Nat
  links : List (Nat × Nat × Bool)

def adjacent (g : Graph) (u v : Nat) : Bool :=
  g.links.any fun (a,b,on) => on && ((a == u && b == v) || (a == v && b == u))

def Edge (g : Graph) (u v : Nat) :=
  u ∈ g.mobile ∧ v ∈ g.mobile ∧ adjacent g u v = true

theorem reverse_edge {g u v} (h : Edge g u v) : Edge g v u := by
  obtain ⟨hu,hv,h⟩ := h
  refine ⟨hv, hu, ?_⟩
  simp only [adjacent, List.any_eq_true, Bool.and_eq_true, Bool.or_eq_true] at h ⊢
  obtain ⟨e,he,on,dir⟩ := h
  exact ⟨e,he,on,dir.symm⟩

inductive Connected (g : Graph) (s : Nat) : Nat → Prop where
  | root : s ∈ g.mobile → Connected g s s
  | hop {u v} : Connected g s u → Edge g u v → Connected g s v

variable {g : Graph} {x y z : Nat}

theorem Connected.trans (a : Connected g x y) (b : Connected g y z) : Connected g x z := by
  induction b with
  | root => exact a
  | hop _ e ih => exact .hop ih e

theorem Connected.symm (h : Connected g x y) : Connected g y x := by
  induction h with
  | root m => exact .root m
  | hop _ e ih => exact (Connected.hop (.root e.2.1) (reverse_edge e)).trans ih

theorem Connected.live (h : Connected g x y) : y ∈ g.mobile := by
  cases h with
  | root m => exact m
  | hop _ e => exact e.2.1

-- A flood carries only fresh mobile vertices forward. Fuel counts remaining
-- vertices, even when the input membership list is unsorted or has repeats.
def fresh (g : Graph) (seen : List Nat) :=
  g.mobile.filter fun v => v ∉ seen && seen.any fun u => adjacent g u v

def flood (g : Graph) : Nat → List Nat → List Nat
  | 0, seen => seen
  | n+1, seen =>
    let more := fresh g seen
    if more.isEmpty then seen else flood g n (seen ++ more)

def unseen (g : Graph) (seen : List Nat) := g.mobile.filter fun x => x ∉ seen

theorem progress (seen : List Nat) (h : fresh g seen ≠ []) :
    (unseen g (seen ++ fresh g seen)).length < (unseen g seen).length := by
  have eq : unseen g (seen ++ fresh g seen) =
      (unseen g seen).filter (fun x => x ∉ fresh g seen) := by
    simp [unseen, List.filter_filter, Bool.and_comm]
  rw [eq, List.length_filter_lt_length_iff_exists]
  obtain ⟨a,ha⟩ := List.exists_mem_of_ne_nil _ h
  have mem := ha
  simp [fresh] at mem
  exact ⟨a, by simp [unseen, mem], by simp [ha]⟩

theorem flood_exact (n : Nat) (seen : List Nat) (root : x ∈ seen)
    (ok : ∀ v ∈ seen, Connected g x v) (fuel : (unseen g seen).length ≤ n) :
    y ∈ flood g n seen ↔ Connected g x y := by
    by_cases empty : fresh g seen = []
    · have done : ∀ k, flood g k seen = seen := by
        intro k
        cases k <;> simp [flood, empty]
      rw [done]
      refine ⟨ok y, fun path => ?_⟩
      induction path with
      | root => exact root
      | @hop a b _ e ih =>
        apply Classical.byContradiction
        intro absent
        have hm : b ∈ fresh g seen := List.mem_filter.mpr
          ⟨e.2.1, (Bool.and_eq_true ..).mpr ⟨decide_eq_true absent, List.any_eq_true.mpr ⟨a,ih,e.2.2⟩⟩⟩
        simp [empty] at hm
    · have lt := progress seen empty
      cases n with
      | zero => omega
      | succ n =>
        simp only [flood, List.isEmpty_iff, empty, ↓reduceIte]
        apply flood_exact n _ (List.mem_append_left _ root) _ (by omega)
        intro v hv
        rcases List.mem_append.mp hv with old | new
        · exact ok v old
        simp [fresh] at new
        obtain ⟨live,_,a,ha,edge⟩ := new
        exact .hop (ok a ha) ⟨(ok a ha).live,live,edge⟩
termination_by n

def reach (g : Graph) (x : Nat) :=
  if x ∈ g.mobile then flood g g.mobile.length [x] else []

theorem reaches : y ∈ reach g x ↔ Connected g x y := by
  unfold reach
  split
  next h =>
    apply flood_exact _ _ (by simp) _ (List.length_filter_le ..)
    simpa using Connected.root (g := g) h
  next h => simp only [List.not_mem_nil, false_iff]; exact fun p => h p.symm.live

def label (g : Graph) (x : Nat) := (reach g x).min?

theorem label_least_member (g : Graph) (x l : Nat) :
    label g x = some l ↔ Connected g x l ∧ ∀ y, Connected g x y → l ≤ y := by
  simp only [label, List.min?_eq_some_iff, reaches]

theorem labels_eq_iff_connected (g : Graph) (x y : Nat) (hx : x ∈ g.mobile) :
    label g x = label g y ↔ Connected g x y := by
  have ne : reach g x ≠ [] := List.ne_nil_of_mem (reaches.mpr (.root hx))
  obtain ⟨l, hl⟩ : ∃ l, label g x = some l := ⟨_, List.min?_eq_some_min ne⟩
  obtain ⟨p,least⟩ := (label_least_member ..).mp hl
  rw [hl, eq_comm, label_least_member]
  exact ⟨fun h => p.trans h.1.symm,
    fun h => ⟨h.symm.trans p, fun _ q => least _ (h.trans q)⟩⟩

theorem prescribed_separate (g : Graph) (p : Nat) (hp : p ∉ g.mobile) :
    label g p = none ∧ ∀ x, ¬ Connected g x p := by
  exact ⟨by simp [label, reach, hp], fun _ h => hp h.live⟩

-- A changed row seeds both its old and new mobile ends. A change to a
-- previously mobile vertex also seeds its old neighbors.
def Framed (old next : Graph) (seeds : List Nat) :=
  ∀ x, x ∉ seeds → (x ∈ old.mobile ↔ x ∈ next.mobile) ∧
    ∀ y, Edge old x y ↔ Edge next x y

def seed (next : Graph) (seeds : List Nat) (x : Nat) :=
  seeds.find? fun s => s == x || x ∈ reach next s

def repair (old next : Graph) (seeds : List Nat) (x : Nat) :=
  match seed next seeds x with
  | some s => label next s
  | none => label old x

theorem cut_visits_within_component (old next : Graph) (seeds : List Nat)
    (sub : ∀ u v, Edge next u v → Edge old u v)
    (live : ∀ s ∈ seeds, s ∈ old.mobile) (x s : Nat) (h : seed next seeds x = some s) :
    Connected old s x := by
  have hs := List.mem_of_find?_eq_some h
  have path := List.find?_some h
  simp [reaches] at path
  rcases path with rfl | path
  · exact .root (live _ hs)
  clear h
  induction path with
  | root => exact .root (live _ hs)
  | hop _ e ih => exact .hop ih (sub _ _ e)

theorem repair_eq_cold (old next : Graph) (seeds : List Nat)
    (frame : Framed old next seeds) (x : Nat) :
    repair old next seeds x = label next x := by
  unfold repair
  split
  next s found =>
    have path := List.find?_some found
    simp [reaches] at path
    rcases path with rfl | path
    · rfl
    exact (labels_eq_iff_connected next s x path.symm.live).mpr path
  next untouched =>
    simp [seed, List.find?_eq_none, reaches] at untouched
    have outside : x ∉ seeds := fun h => (untouched x h).1 rfl
    have far : ∀ z, Connected next x z → z ∉ seeds :=
      fun z p h => (untouched z h).2 p.symm
    have same : ∀ z, Connected old x z ↔ Connected next x z := by
      intro z
      constructor
      · intro p
        induction p with
        | root m => exact .root ((frame x outside).1.mp m)
        | hop _ e ih => exact .hop ih ((frame _ (far _ ih)).2 _ |>.mp e)
      · intro p
        induction p with
        | root m => exact .root ((frame x outside).1.mpr m)
        | hop path e ih => exact .hop ih ((frame _ (far _ path)).2 _ |>.mpr e)
    cases h : label old x with
    | some l => symm; simpa only [label_least_member, ← same] using h
    | none =>
      symm
      cases hn : label next x with
      | none => rfl
      | some l =>
        have bad : label old x = some l := by simpa only [label_least_member, same] using hn
        simp [h] at bad

theorem missed_cut : repair ⟨[1,2],[(1,2,true)]⟩ ⟨[1,2],[]⟩ [1] 2 ≠ some 2 := by decide

-- 0 is world and 1 is a prescribed support. Two covers share the support.
-- Replacing the authored row removes the old image before adding its new ends.
def replace (old : Graph) (row : Nat × Nat × Bool) :=
  {old with links := row :: old.links.drop 1}

def mounted : Graph := ⟨[5,4,3,2],
  [(3,4,false),(1,2,true),(1,4,true),(0,3,true),(2,3,true),(4,5,true)]⟩

def joined := replace mounted (3,4,true)
def moved := replace joined (5,0,true)
def removed : Graph := {moved with mobile := [5,4,3]}

def observe (f : Nat → Option Nat) := [0,1,2,3,4,5].map fun x => (f x).getD 0

def component_vector : List Nat :=
  [0,0,2,2,4,4, 0,0,2,2,2,2, 0,0,2,2,4,4, 0,0,0,3,4,4]

theorem vector_conforms :
    observe (label mounted) ++ observe (repair mounted joined [3,4]) ++
    observe (repair joined moved [3,4,5,0]) ++ observe (repair moved removed [2,3]) =
    component_vector := by decide

end Components
