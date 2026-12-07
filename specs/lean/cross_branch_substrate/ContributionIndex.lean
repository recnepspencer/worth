-- proof-mirror: crates/worth-global-substrate/src/contribution_branches.rs:36-41 sha256:9c30d18db70dc75a554fa73d1e32c6378a17c8c303c7104f4f33b6ea2f38b802
-- proof-mirror: crates/worth-global-substrate/src/contribution_index.rs:24-30 sha256:f8615fbcc03ca09a266273cf5e7842e9880f9605e75a258033bd77a44ecaa5a9
-- proof-mirror: crates/worth-global-substrate/src/contribution_index.rs:48-70 sha256:4021e5b2f698a380e73cab7941695063aeccf6e4448f41f10814cf9d08bc1df9
-- proof-mirror: crates/worth-global-substrate/src/contribution_index.rs:93-113 sha256:690865c08ce4de8d0bebf8841783b2a457aeb88c0fb783646c574cbef3055c03
-- proof-mirror: crates/worth-global-substrate/src/reachability.rs:123-146 sha256:46003c5d4e12d88a23d97eba7a71d02e3565e9f939d884dc2dfd41a29bc7efee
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

-- Models retaining the selected root. Branch-directory lookup and insertion
-- are separate from structural inheritance.
def fork (node : Node) : TimeM Node := ⟨node, 1⟩

theorem fork_inheritance_is_O1 (node : Node) :
    (fork node).steps = 1 ∧ (fork node).value = node := by
  exact ⟨rfl, rfl⟩

def transfer (before : Nat) : Nat × Nat := (before + 1, before + 1 - 1)

theorem zero_dip_transfer_preserves_positivity (before : Nat) (positive : 0 < before) :
    0 < (transfer before).1 ∧ 0 < (transfer before).2 := by
  simp only [transfer]
  omega

end ContributionIndex
