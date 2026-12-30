/- Assumptions & Code-Path Map
System guarantee: quotient_acyclic_iff_schedule, claims_injective, one_holder,
live_key_keeps_id, binding_ignores_order, published_is_bound.
crates/worth-query-decl/src/program/cohorts.rs::contract supplies representatives
of mutual identity reachability. Strict edges include subject creation. The
proof is parametric in the finite vertex list and its quotient edge relation.
crates/worth-relational/src/constraints/unique.rs::address_holder uses full
owner, table, version and framed key, even on a digest collision.
crates/worth-relational/src/commit/emissions/cohort.rs::Pending::close retains
the opening holder and admits all requests before release. Assumptions:
fresh ids are injective, full addresses compare exactly. No merge transport,
WAL or withdrawal. Mutants drop identity, version, retention or the barrier.
Rust witnesses:
  crates/worth-query-host/tests/suite/keyed_outputs/cyclic_references.rs::identity_cycle_accepts_only_identity_edges
  crates/worth-query-host/tests/suite/bank_world/linked_ledger.rs::linked_ledger_survives_a_subject_transfer_and_refuses_cold_competition
-/
import Std
namespace ReferenceCohort

abbrev Edge := Nat → Nat → Prop
def Acyclic (e : Edge) := ∀ x, ¬ Relation.TransGen e x x
def Schedule (e : Edge) := ∃ rank : Nat → Nat, ∀ x y, e x y → rank x < rank y

private theorem count_mono (xs : List Nat) (p q : Nat → Bool)
    (le : ∀ x, p x → q x) : (xs.filter p).length ≤ (xs.filter q).length := by
  induction xs with
  | nil => simp
  | cons x xs ih =>
    have h := le x
    cases a : p x <;> cases b : q x <;> simp_all [List.filter] <;> omega

private theorem count_strict (xs : List Nat) (p q : Nat → Bool)
    (le : ∀ x, p x → q x) (a : Nat) (mem : a ∈ xs) (np : p a = false) (yes : q a) :
    (xs.filter p).length < (xs.filter q).length := by
  induction xs with
  | nil => simp at mem
  | cons x xs ih =>
    rcases List.mem_cons.mp mem with eq | later
    · subst x
      have h := count_mono xs p q le
      simp [List.filter, np, yes]
      omega
    · have lt := ih later
      have h := le x
      cases u : p x <;> cases v : q x <;> simp_all [List.filter] <;> omega

private theorem finite_schedule (vertices : List Nat) (e : Edge)
    (finite : ∀ x y, e x y → x ∈ vertices) : Acyclic e ↔ Schedule e := by
  classical
  constructor
  · intro ac
    let pred := fun v x => decide (Relation.TransGen e x v)
    refine ⟨fun v => (vertices.filter (pred v)).length, ?_⟩
    intro x y xy
    apply count_strict vertices (pred x) (pred y) _ x (finite x y xy)
    · exact decide_eq_false (ac x)
    · exact decide_eq_true (Relation.TransGen.single xy)
    · intro a ax
      exact decide_eq_true ((of_decide_eq_true ax).tail xy)
  · rintro ⟨r, h⟩ x cycle
    have asc : ∀ a b, Relation.TransGen e a b → r a < r b := by
      intro a b path
      induction path with
      | single step => exact h _ _ step
      | tail _ step ih => exact Nat.lt_trans ih (h _ _ step)
    exact Nat.lt_irrefl _ (asc x x cycle)

/-- Map both ends of every strict edge into the identity quotient.
Self-edges survive, so a value read inside a component prevents scheduling. -/
def contracted (rep : Nat → Nat) (strict : Edge) : Edge :=
  fun a b => ∃ x y, strict x y ∧ rep x = a ∧ rep y = b

theorem quotient_acyclic_iff_schedule (vertices : List Nat) (rep : Nat → Nat) (strict : Edge)
    (finite : ∀ x y, strict x y → x ∈ vertices) :
    Acyclic (contracted rep strict) ↔
      ∃ rank : Nat → Nat, ∀ x y, strict x y → rank (rep x) < rank (rep y) := by
  have bounded : ∀ a b, contracted rep strict a b → a ∈ vertices.map rep := by
    rintro _ _ ⟨x, y, edge, rfl, rfl⟩
    exact List.mem_map.mpr ⟨x, finite x y edge, rfl⟩
  rw [finite_schedule _ _ bounded]
  constructor
  · rintro ⟨r, h⟩
    exact ⟨r, fun x y edge => h _ _ ⟨x,y,edge,rfl,rfl⟩⟩
  · rintro ⟨r, h⟩
    refine ⟨r, ?_⟩
    rintro _ _ ⟨x,y,edge,rfl,rfl⟩
    exact h x y edge

def acceptsPair (back value : Bool) := !(back && value)
/-- A forward identity edge is always present. The back edge identifies
both writers. The optional strict read goes from the first to the second. -/
theorem pair_schedule (back value : Bool) :
    acceptsPair back value = true ↔
    Acyclic (contracted (fun x => if back then 0 else x)
      (fun x y => value = true ∧ x = 0 ∧ y = 1)) := by
  rw [quotient_acyclic_iff_schedule [0] _ _ (by
    rintro x y ⟨_,rfl,_⟩
    simp)]
  constructor
  · intro ok
    refine ⟨id, ?_⟩
    rintro _ _ ⟨rfl,rfl,rfl⟩
    cases back <;> simp_all [acceptsPair]
  · rintro ⟨rank,h⟩
    cases value
    · simp [acceptsPair]
    · have ascent := h 0 1 ⟨rfl,rfl,rfl⟩
      cases back <;> simp_all [acceptsPair]

def scheduleVector : List Bool := [true, false, true]
theorem cycle_is_reachable :
    [acceptsPair true false, acceptsPair true true, acceptsPair false true] = scheduleVector := by decide

structure Address where
  owner : Nat
  table : Nat
  version : Nat
  key : Nat
  deriving DecidableEq, Repr

def address (a : Address) := (a.owner, a.table, a.version, a.key)
theorem claims_injective (a b : Address) (eq : address a = address b) : a = b := by
  cases a; cases b; simp_all [address]

abbrev Claims := Address → Option Nat
def reserve (old : Claims) (a : Address) (mint : Nat) := (old a).getD mint
theorem live_key_keeps_id (old : Claims) (a : Address) (id mint : Nat)
    (live : old a = some id) : reserve old a mint = id := by simp [reserve,live]

def lookup (claims : List (Address × Nat)) (a : Address) :=
  (claims.filter fun c => decide (address c.1 = address a)).map Prod.snd

def resolve (claims : List (Address × Nat)) (a : Address) :=
  match lookup claims a with
  | [id] => some id
  | _ => none

theorem one_holder (claims : List (Address × Nat)) (a : Address) (id : Nat)
    (h : resolve claims a = some id) : lookup claims a = [id] := by
  unfold resolve at h
  split at h <;> simp_all

theorem binding_ignores_order (xs ys : List (Address × Nat)) (a : Address)
    (h : xs.Perm ys) : resolve xs a = resolve ys a := by
  have perm : (lookup xs a).Perm (lookup ys a) := (h.filter _).map _
  unfold resolve
  generalize lookup xs a = s at *
  generalize lookup ys a = t at *
  cases s with
  | nil => simp_all
  | cons i rest =>
    cases rest with
    | nil =>
      have eq := List.perm_singleton.mp perm.symm
      simp [eq]
    | cons j js =>
      have len := perm.length_eq
      cases t with
      | nil => simp at len
      | cons k tail => cases tail <;> simp_all

def publish (xs : List (Address × Nat)) (requests : List Address) :=
  if requests.all (fun a => (resolve xs a).isSome) then some (requests.filterMap (resolve xs)) else none

theorem published_is_bound (xs : List (Address × Nat)) (requests : List Address) (ids : List Nat)
    (ok : publish xs requests = some ids) :
    ∀ a ∈ requests, ∃ id ∈ ids, lookup xs a = [id] := by
  unfold publish at ok
  split at ok
  · rename_i all
    intro a mem
    obtain ⟨id, found⟩ := Option.isSome_iff_exists.mp (List.all_eq_true.mp all a mem)
    exact ⟨id, (Option.some.inj ok) ▸ List.mem_filterMap.mpr ⟨a,mem,found⟩, one_holder xs a id found⟩
  · contradiction

def a : Address := ⟨1,2,1,0⟩
def b : Address := ⟨1,3,1,0⟩
def bindVector : List Nat := [1,0]
def claimsVector : List Bool := [true,false,false]
theorem bindings : publish [(a,0),(b,1)] [b,a] = some bindVector ∧
    [resolve [(a,0)] a, resolve [(a,0),(a,1)] a, resolve [(a,0)] {a with owner := 2}].map Option.isSome = claimsVector ∧
    publish [(a,0)] [b,a] = none := by decide
end ReferenceCohort
