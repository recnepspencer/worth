/- Assumptions & Code-Path Map
System guarantee: fork_bound, nested_narrowing, and effective_intersection.
Modeled Rust paths: commit/stage.rs stage shares the source CommitId,
rows/grants.rs RowSpace::fork_grants shares two PTree handles. Grants::narrow
retains the last exclusion of each bit. Grants::effective checks the stamp.
Assumptions: increasing publication stamps (commit/splice.rs resplice),
a grant written before the fork (otherwise a new local grant may add rights),
persistent handle sharing (worth-ptree). Mutants duplicate a root, forget a
cut and ignore a cut. The vector is replayed in inert_rollout.rs.
Unmodeled Rust paths: catalog indexing, authorizer membership, denial,
expiry, media, derived cache handles and provider operations.
-/
namespace Environment

structure Snapshot where
  head : Nat
  basis : Nat
  overlay : Nat

def refs (s : Snapshot) : List Nat := [s.head, s.basis, s.overlay]

def fork (s : Snapshot) : Snapshot := ⟨s.head, s.basis, s.overlay⟩

theorem fork_bound (s : Snapshot) :
    refs (fork s) = [s.head, s.basis, s.overlay] ∧ (refs (fork s)).length ≤ 3 := by
  exact ⟨rfl, Nat.le_refl 3⟩

-- One ability, independently for each bit of each allow mask.
def narrow (cut now : Nat) (keep : Bool) := if keep then cut else now
def visible (written cut : Nat) := decide (cut ≤ written)

theorem effective_intersection (w cut now : Nat) (keep : Bool) (h : w < now) :
    visible w (narrow cut now keep) = (visible w cut && keep) := by
  cases keep <;> simp [narrow, visible, Nat.not_le.mpr h]

theorem nested_narrowing (w cut a b : Nat) (x y : Bool) (ha : w < a) (hb : a < b) :
    visible w (narrow (narrow cut a x) b y) = (visible w cut && x && y) := by
  rw [effective_intersection _ _ _ _ (Nat.lt_trans ha hb), effective_intersection _ _ _ _ ha]

def vector : List Nat := [1, 0, 0, 1]
theorem reachable :
    [visible 1 0, visible 1 (narrow 0 2 false),
     visible 1 (narrow (narrow 0 2 false) 4 true),
     visible 3 (narrow (narrow 0 2 false) 4 true)].map Bool.toNat = vector := by decide
end Environment
