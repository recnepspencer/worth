/- Assumptions & Code-Path Map
System guarantee: fork_bound, nested_narrowing, and effective_intersection.
Modeled Rust paths: crates/worth-relational/src/commit/stage.rs stage shares the
source CommitId, crates/worth-relational/src/rows/grants.rs RowSpace::fork_grants
shares two PTree handles. Grants::narrow retains the last exclusion of each bit.
Grants::effective checks the stamp.
Assumptions: increasing publication stamps
(crates/worth-relational/src/commit/splice.rs resplice), a grant written before the
fork (otherwise a new local grant may add rights), persistent handle sharing
(worth-ptree). Mutants duplicate a root, forget a cut and ignore a cut. The vector
is replayed in crates/worth-home/tests/suite/inert_rollout.rs.
Unmodeled Rust paths: catalog indexing, authorizer membership, denial,
expiry, media, derived cache handles and provider operations.

Rust witnesses:
  crates/worth-home/tests/suite/inert_rollout.rs::checkpoint_links_match_the_nested_fork_trace
  crates/worth-home/tests/suite/inert_rollout.rs::nested_grants_keep_their_ceiling_through_replacement_revocation_and_reopen
-/
namespace Environment

-- Empty trees have no checkpoint link. A row root belongs to the
-- retained commit, and both grant roots belong to its branch partition.
structure Snapshot where
  rows : Option Nat
  basis : Option Nat
  overlay : Option Nat

def link : Option Nat → List Nat
  | none => []
  | some page => [page]

def refs (s : Snapshot) := link s.rows ++ link s.basis ++ link s.overlay

def fork (s : Snapshot) : Snapshot := ⟨s.rows, s.basis, s.overlay⟩

def descend (s : Snapshot) : Nat → Snapshot
  | 0 => s
  | n + 1 => fork (descend s n)

theorem fork_bound (s : Snapshot) (depth : Nat) :
    descend s depth = s ∧ (refs (descend s depth)).length ≤ 3 := by
  have shared : descend s depth = s := by
    induction depth with
    | zero => rfl
    | succ n ih => rw [descend, ih]; rfl
  rw [shared]
  cases s with
  | mk rows basis overlay =>
    cases rows <;> cases basis <;> cases overlay <;> simp [refs, link]

-- Normalize page identities by first occurrence. Only the local grant
-- edit replaces a root. Two further forks share that replacement.
def rootVector : List Nat := [0, 1, 2, 0, 1, 3, 0, 1, 3, 0, 1, 3]

def trace (s : Snapshot) (changed : Nat) : List Nat :=
  let child := { fork s with overlay := some changed }
  refs s ++ refs child ++ refs (descend child 1) ++ refs (descend child 2)

theorem shared_trace :
    trace ⟨some 0, some 1, some 2⟩ 3 = rootVector := by decide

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
