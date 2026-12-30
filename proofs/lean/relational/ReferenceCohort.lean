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
WAL bytes or scheduling modeled. Mutants drop retention or the barrier.
Withdrawal and reachability: crates/worth-relational/src/constraints/withdrawal.rs::withdrawn
and affected_holders project directory, placement, owner and ownership writes
onto Delta and opening incidence and final claims onto Role. Naturals encode full
addresses and generational lives. Atomic head selection is an environment
assumption. Mutants drop ownership deltas, ignore changed keys, stopped attempts and missing edges.
  crates/worth-query-host/tests/suite/stock_ledger.rs::cannot_withdraw_a_posted_lot
Rust witnesses:
  crates/worth-query-host/tests/suite/merge_review_drafts/references.rs::independent_births_keep_the_target_lot
  crates/worth-query-host/tests/suite/keyed_outputs/withdrawn_targets.rs::renewal_preserves_the_holder_but_requires_an_explicit_new_request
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

-- A holder is indexed by its opening generational ID. Changes to the
-- ownership slot carry its child ID, not the writer's ID.
structure Holder where
  placement : Nat
  owner : Nat
  key : Nat
  life : Option Nat
  deriving DecidableEq

inductive Delta where
  | placement (id scope : Nat)
  | ownerEdge (id owner : Nat)
  | ownership (writer child key : Nat)
  | directory (id : Nat) (life : Option Nat)
  | unrelated (id : Nat)
  deriving DecidableEq

def applyRow (id : Nat) (h : Holder) : Delta → Holder
  | .placement i v => if id = i then {h with placement := v} else h
  | .ownerEdge i v => if id = i then {h with owner := v} else h
  | .ownership _ i v => if id = i then {h with key := v} else h
  | .directory i v => if id = i then {h with life := v} else h
  | .unrelated _ => h

def affected : Delta → Option Nat
  | .placement i _ | .ownerEdge i _ | .directory i _ => some i
  | .ownership _ child _ => some child
  | .unrelated _ => none

def affected_holders (ds : List Delta) := (ds.filterMap affected).eraseDups

theorem changed_covered (ds : List Delta) (id : Nat) (h : Holder)
    (lost : ds.foldl (applyRow id) h ≠ h) : id ∈ affected_holders ds := by
  simp only [affected_holders, List.mem_eraseDups]
  induction ds generalizing h with
  | nil => exact False.elim (lost rfl)
  | cons d ds ih =>
    by_cases hit : affected d = some id
    · exact List.mem_filterMap.mpr ⟨d, by simp, hit⟩
    have same : applyRow id h d = h := by
      cases d <;> simp_all [applyRow, affected, eq_comm]
    rw [List.foldl_cons, same] at lost
    obtain ⟨x, hx, e⟩ := List.mem_filterMap.mp (ih h lost)
    exact List.mem_filterMap.mpr ⟨x, List.mem_cons_of_mem _ hx, e⟩

structure Role where
  target : Nat
  opening : Holder
  survives : Bool
  replaced : Bool
  deriving DecidableEq

def changed (ds : List Delta) (r : Role) :=
  decide (ds.foldl (applyRow r.target) r.opening ≠ r.opening)
def clean (r : Role) := r.survives && !r.replaced
def incidence (rs : List Role) (id : Nat) := rs.filter (fun r => r.target == id)
def judged (ds : List Delta) (rs : List Role) :=
  ((affected_holders ds).flatMap (incidence rs)).filter (fun r => clean r && changed ds r)
def oracle (ds : List Delta) (rs : List Role) := rs.filter fun r =>
  r.survives && !r.replaced && decide (ds.foldl (applyRow r.target) r.opening ≠ r.opening)

theorem clean_survivor_covered (ds : List Delta) (rs : List Role) (r : Role) (member : r ∈ rs)
    (live : r.survives) (held : r.replaced = false)
    (lost : ds.foldl (applyRow r.target) r.opening ≠ r.opening) : r ∈ judged ds rs := by
  have hit := changed_covered ds r.target r.opening lost
  simp [judged, incidence, clean, changed, live, held, lost, member, hit]

-- The incidence index visits holders in ID order. Compare sets of failures
-- independently of the enumeration order of the full-scan oracle.
theorem withdrawal_exact (ds : List Delta) (rs : List Role) (r : Role) :
    r ∈ judged ds rs ↔ r ∈ oracle ds rs := by
  simp only [oracle, List.mem_filter, Bool.and_eq_true, Bool.not_eq_true', decide_eq_true_eq]
  constructor
  · simp [judged, incidence, clean, changed]
    grind
  · rintro ⟨mem, ⟨live, held⟩, lost⟩
    exact clean_survivor_covered ds rs r mem live held lost

def posted : Role := ⟨1, ⟨0, 2, 7, some 1⟩, true, false⟩
def removed : List Delta := [.directory 1 none]
def casesOfWithdrawal : List (List Delta × Role) :=
  [(removed, posted), ([.ownership 9 1 8], posted), ([.directory 1 (some 2)], posted),
   ([.unrelated 1], posted), (removed, {posted with survives := false}),
   (removed, {posted with replaced := true})]
def withdrawVector : List Nat := [1,1,1,0,0,0]
theorem withdrawal_cases :
    casesOfWithdrawal.map (fun (ds,r) => (judged ds [r]).length) = withdrawVector := by decide

inductive Action where
  | edit | fork | reserve | consume | bind | deny | stop | preview | land
  | revoke | undo | crash | restore | replay
  deriving DecidableEq
structure Image where
  changes : List Delta
  roles : List Role
  fields : List Nat
  forward : List Nat
  reverse : List Nat
  requests : List Address
  holders : List (Address × Nat)
  stopped : Bool
  deriving DecidableEq

def initial : Image := ⟨[],[],[],[],[],[],[],false⟩
def safe (h : Image) : Prop :=
  publish h.holders h.requests = some h.fields ∧ h.fields = h.forward ∧
  h.forward = h.reverse ∧ (∀ r, r ∉ oracle h.changes h.roles) ∧ h.stopped = false

def install (op : Action) (old next : Image) : Image :=
  if op ∈ [.bind,.land,.undo,.restore,.replay] ∧ !next.stopped ∧
      publish next.holders next.requests = some next.fields ∧ next.fields = next.forward ∧
      next.forward = next.reverse ∧ (∀ r, r ∉ judged next.changes next.roles)
  then next else old

inductive Reachable : Image → Prop where
  | start : Reachable initial
  | step {h} (seen : Reachable h) (op : Action) (next : Image) : Reachable (install op h next)

theorem reachable_safe (h : Image) (seen : Reachable h) : safe h := by
  induction seen with
  | start => simp [safe, initial, oracle, publish]
  | step _ _ _ ih =>
    unfold install
    split
    · rename_i ok
      simp only [withdrawal_exact, Bool.not_eq_true'] at ok
      exact ⟨ok.2.2.1, ok.2.2.2.1, ok.2.2.2.2.1, ok.2.2.2.2.2, by simpa using ok.2.1⟩
    · exact ih

def pair : Image := ⟨[],[posted],[1,0],[1,0],[1,0],[b,a],[(a,0),(b,1)],false⟩
theorem pair_reachable : Reachable pair := by
  have h : install .land initial pair = pair := by decide
  exact h ▸ Reachable.step Reachable.start .land pair
end ReferenceCohort
