-- proof-mirror: crates/worth-runtime-world/src/durability/checkpoint/mainline.rs:47-77 sha256:bf4e17ee2c45887afde51b1dc90c3a60e3101e9e2a5bb8cd3ca190d8ef7945ee
-- proof-mirror: crates/worth-runtime-world/src/durability/checkpoint/mainline.rs:110-150 sha256:d3e07596fcdb85b5fc4bb0f9c5b0d392053349f3e5b4e960dadc9dee0fa9188d
-- proof-mirror: crates/worth-runtime-world/src/history/catalog/slots.rs:47-65 sha256:9c65c25da94d36141bf6b2d4c2e1651393800548d28f5e3ac6cc1d450f55c65f
import MainlineHistory

namespace CheckpointMainline

structure Row where
  ordinal : Nat
  depth : Nat
  jump : Option (Nat × Nat)
  provenance : Option (Nat × Nat)
  lastMerge : Option (Nat × Nat)
  deriving DecidableEq

-- Owners are visited in commit order. `successor` uses only their admitted
-- history, and each accepted row becomes available to the next owner.
def readRows (successor : List Row → Nat → Row) :
    List Row → List Nat → List Row → Option (List Row)
  | prior, [], [] => some prior
  | prior, owner :: owners, row :: rows =>
    if row = successor prior owner then readRows successor (row :: prior) owners rows
    else none
  | _, _, _ => none

def derive (successor : List Row → Nat → Row) : List Row → List Nat → List Row
  | prior, [] => prior
  | prior, owner :: owners => derive successor (successor prior owner :: prior) owners

theorem admitted_rows (successor : List Row → Nat → Row) (prior result : List Row)
    (owners : List Nat) (rows : List Row)
    (accepted : readRows successor prior owners rows = some result) :
    result = derive successor prior owners ∧ rows.length = owners.length := by
  induction owners generalizing prior rows with
  | nil => cases rows <;> simp_all [readRows, derive]
  | cons owner rest ih =>
    cases rows with
    | nil => simp [readRows] at accepted
    | cons row rows =>
      simp only [readRows] at accepted
      split at accepted
      next equal =>
        subst row
        obtain ⟨canonical, size⟩ := ih _ _ accepted
        simp [derive, canonical, size]
      next => simp at accepted

theorem derive_append (successor : List Row → Nat → Row) (prior : List Row)
    (selected tail : List Nat) :
    derive successor prior (selected ++ tail) =
      derive successor (derive successor prior selected) tail := by
  induction selected generalizing prior with
  | nil => rfl
  | cons owner rest ih => exact ih (successor prior owner :: prior)

-- Recovered navigation starts with the admitted prior and derives only new
-- commit rows during catalog installation. The authoritative result is the
-- same as deriving the entire horizon in order.
theorem admit_then_extend (successor : List Row → Nat → Row) (selected tail : List Nat)
    (rows loaded : List Row) (accepted : readRows successor [] selected rows = some loaded) :
    derive successor loaded tail = derive successor [] (selected ++ tail) := by
  rw [(admitted_rows successor [] loaded selected rows accepted).1, derive_append]

-- The authenticated predecessor can span retired ordinary positions. Adding
-- each removed edge before joining intervals preserves the original depth.
def splicedDistance (edge : Nat) (removed : Nat) : Nat :=
  Nat.rec edge (fun _ distance => distance + 1) removed

theorem depth_survives_splice (ancestorDepth edge removed : Nat) :
    ancestorDepth + splicedDistance edge removed = ancestorDepth + edge + removed := by
  induction removed with
  | zero => rfl
  | succ count ih =>
    simp only [splicedDistance, Nat.add_succ] at *
    omega

-- A selected horizon with a canonical skew chain carries the same bound as
-- its live version. The checked-row equality is what permits the substitution.
theorem selected_navigation_bound (successor : List Row → Nat → Row)
    (rank distance : Nat) (rest : List Nat) (selected : List Nat) (rows loaded : List Row)
    (accepted : readRows successor [] selected rows = some loaded)
    (blocks : List Row → List Nat)
    (canonical : blocks (derive successor [] selected) = rank :: rest)
    (ordered : MainlineHistory.strictlyBelow (rank + 1) rest)
    (within : distance ≤ MainlineHistory.chainDepth (blocks loaded)) :
    MainlineHistory.chainMoves (blocks loaded) distance ≤
      3 * (MainlineHistory.chainDepth (blocks loaded)).log2 + 4 := by
  rw [(admitted_rows successor [] loaded selected rows accepted).1, canonical] at within ⊢
  exact MainlineHistory.chain_moves_logarithmic rank rest distance ordered within

end CheckpointMainline
