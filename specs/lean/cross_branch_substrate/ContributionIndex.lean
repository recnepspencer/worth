-- proof-mirror: crates/worth-global-substrate/src/contribution_branches.rs:36-41 sha256:9c30d18db70dc75a554fa73d1e32c6378a17c8c303c7104f4f33b6ea2f38b802
-- proof-mirror: crates/worth-global-substrate/src/contribution_index.rs:24-30 sha256:f8615fbcc03ca09a266273cf5e7842e9880f9605e75a258033bd77a44ecaa5a9
-- proof-mirror: crates/worth-global-substrate/src/contribution_index.rs:48-70 sha256:4021e5b2f698a380e73cab7941695063aeccf6e4448f41f10814cf9d08bc1df9
-- proof-mirror: crates/worth-global-substrate/src/contribution_index.rs:93-113 sha256:690865c08ce4de8d0bebf8841783b2a457aeb88c0fb783646c574cbef3055c03
-- proof-mirror: crates/worth-global-substrate/src/reachability.rs:52-54 sha256:89fbf1a14c974b781086b6fd9947f4249ba3dc986fbe8c452863dd6e5b3c465a
-- proof-mirror: crates/worth-global-substrate/src/reachability.rs:64-70 sha256:204e1c0a35eedae343750b0fc2a274aadf2f8028c9b7876350beecd251d784ee
-- proof-mirror: crates/worth-global-substrate/src/reachability.rs:106-136 sha256:6c6ce0998d784623b7904d456c4b76a68e2961133a885d072207dfdcf47abe83
-- proof-mirror: crates/worth-global-substrate/src/head_moves.rs:184-205 sha256:d77e80e5b290b4a75606445b51ed58531da98b59fc2c8603ad1948dcfbb9e6e2
-- proof-mirror: crates/worth-global-substrate/src/head_moves_contributions.rs:41-53 sha256:ee17d7dfc00b3a84a55a76256db9923a1854e606790e1fe437ac661f02d26f80
namespace ContributionIndex

structure TimeM (A : Type) where
  value : A
  steps : Nat

inductive Node where
  | absent
  | entity (value : Nat)
  | split (left right : Node)

def children : Node → Node × Node
  | .split left right => (left, right)
  | _ => (.absent, .absent)

def split : Node → Node → Node
  | .absent, .absent => .absent
  | left, right => .split left right

def replacePath (node : Node) (leaf : Node) : List Bool → TimeM Node
  | [] => ⟨leaf, 1⟩
  | bit :: rest =>
    let (left, right) := children node
    if bit then
      let updated := replacePath right leaf rest
      ⟨split left updated.value, updated.steps + 1⟩
    else
      let updated := replacePath left leaf rest
      ⟨split updated.value right, updated.steps + 1⟩

theorem replacePath_steps (node leaf : Node) (path : List Bool) :
    (replacePath node leaf path).steps = path.length + 1 := by
  induction path generalizing node with
  | nil => rfl
  | cons bit rest ih =>
    cases bit <;> simp [replacePath, ih]

def applyEntityDeltas (node : Node) : List (List Bool × Node) → TimeM Node
  | [] => ⟨node, 0⟩
  | (path, leaf) :: rest =>
    let updated := replacePath node leaf path
    let result := applyEntityDeltas updated.value rest
    ⟨result.value, updated.steps + result.steps⟩

-- Counts replacement-path visits. Callback work and equality of user values
-- have their own costs. The Rust entity path is exactly 128 bits.
theorem apply_entity_deltas_steps_le_c_delta
    (node : Node) (deltas : List (List Bool × Node))
    (bounded : ∀ delta ∈ deltas, delta.1.length ≤ 128) :
    (applyEntityDeltas node deltas).steps ≤ 129 * deltas.length := by
  induction deltas generalizing node with
  | nil => simp [applyEntityDeltas]
  | cons delta rest ih =>
    rcases delta with ⟨path, leaf⟩
    have pathBound := bounded (path, leaf) (by simp)
    change path.length ≤ 128 at pathBound
    have restBound : ∀ entry ∈ rest, entry.1.length ≤ 128 := by
      intro entry member
      exact bounded entry (by simp [member])
    have tail := ih (replacePath node leaf path).value restBound
    simp only [applyEntityDeltas, replacePath_steps, List.length_cons]
    omega

-- Reachability counts the active branches selecting each live head, as
-- `CrossBranchReachability` does: `(head, branches)` entries, and a key's count
-- sums the branches of every live head whose selection references it.
abbrev Head := Nat
abbrev Key := Nat
abbrev Live := List (Head × Nat)

def count (sel : Head → Key → Bool) (key : Key) : Live → Nat
  | [] => 0
  | (head, branches) :: rest => (if sel head key then branches else 0) + count sel key rest

def branchesSelecting (target : Head) : Live → Nat
  | [] => 0
  | (head, branches) :: rest => if head = target then branches else branchesSelecting target rest

-- A branch selecting `target` (`plan_move(_, Some(target))`). Its cost counts
-- visited live heads only: no step depends on a selection or on any key.
def enter (target : Head) : Live → TimeM Live
  | [] => ⟨[(target, 1)], 1⟩
  | (head, branches) :: rest =>
    if head = target then ⟨(head, branches + 1) :: rest, 1⟩
    else
      let tail := enter target rest
      ⟨(head, branches) :: tail.value, tail.steps + 1⟩

-- A branch leaving `source` (`plan_move(Some(source), _)`).
def leave (source : Head) : Live → Live
  | [] => []
  | (head, branches) :: rest =>
    if head = source then (head, branches - 1) :: rest else (head, branches) :: leave source rest

theorem enter_steps_le_live (target : Head) (live : Live) :
    (enter target live).steps ≤ live.length + 1 := by
  induction live with
  | nil => simp [enter]
  | cons entry rest ih =>
    rcases entry with ⟨head, branches⟩
    by_cases same : head = target
    · simp [enter, same]
    · simp only [enter, same, ite_false, List.length_cons]
      omega

theorem count_enter (sel : Head → Key → Bool) (key : Key) (target : Head) (live : Live) :
    count sel key (enter target live).value =
      count sel key live + (if sel target key then 1 else 0) := by
  induction live with
  | nil => simp [enter, count]
  | cons entry rest ih =>
    rcases entry with ⟨head, branches⟩
    by_cases same : head = target
    · subst same
      simp only [enter, ite_true, count]
      split <;> omega
    · simp only [enter, same, ite_false, count, ih]
      omega

-- Forking onto a retained head publishes one multiplicity transition and
-- changes every inherited key's count by exactly one, in steps bounded by the
-- live heads: the inherited key count never enters the cost.
def forkPublished (target : Head) (live : Live) : List (Head × Nat × Nat) :=
  [(target, branchesSelecting target live, branchesSelecting target live + 1)]

theorem fork_inheritance_is_O1 (sel : Head → Key → Bool) (target : Head) (live : Live) :
    (forkPublished target live).length = 1 ∧
    (enter target live).steps ≤ live.length + 1 ∧
    ∀ key, count sel key (enter target live).value =
      count sel key live + (if sel target key then 1 else 0) :=
  ⟨rfl, enter_steps_le_live target live, fun key => count_enter sel key target live⟩

theorem count_leave_ge (sel : Head → Key → Bool) (key : Key) (source : Head) (live : Live) :
    count sel key live ≤ count sel key (leave source live) + 1 := by
  induction live with
  | nil => simp [leave, count]
  | cons entry rest ih =>
    rcases entry with ⟨head, branches⟩
    by_cases same : head = source
    · simp only [leave, same, ite_true, count]
      split <;> omega
    · simp only [leave, same, ite_false, count]
      omega

-- A promotion moves the target onto a head referencing `key`; the candidate,
-- whose live head references it too, retires afterwards. The count is at least
-- two after the promotion and at least one after the retirement: no published
-- state between them reaches zero, so neither move reclaims the key.
theorem zero_dip_transfer_preserves_positivity
    (sel : Head → Key → Bool) (key : Key) (promoted candidate : Head) (live : Live)
    (targetReferences : sel promoted key = true)
    (candidateReferences : 1 ≤ count sel key live) :
    2 ≤ count sel key (enter promoted live).value ∧
    1 ≤ count sel key (leave candidate (enter promoted live).value) := by
  have promotedCount := count_enter sel key promoted live
  simp only [targetReferences, ite_true] at promotedCount
  have retired := count_leave_ge sel key candidate (enter promoted live).value
  omega

end ContributionIndex
