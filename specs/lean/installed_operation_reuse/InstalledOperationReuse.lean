-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_operation/installed.rs:130-153 sha256:2c7f66c9ec113051b6fafd199d75e788510af9fff1c9bb575c90b35b56cfb3a9
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_operation/installed/retention.rs:48-87 sha256:610febd026956de25004cd950b1f13c32e3472b8500bc7810672741c4eb7e113
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_operation/installed/retention.rs:128-161 sha256:d11f8ca1916a712defa724e01b7859bb57964fcf8a21926a51eb95d7dd6943f3
-- proof-mirror: crates/worth-signal/src/data/resource/policy_registry/registry/mod.rs:77-88 sha256:1bb19833be831a334ba2752a8d0a633539e5a760b59f27e31aa9433ff2c2e9c4


/- The installed record owns a single dense slot per declaration. A remembered
binding carries that slot, with its exact type checked when the plan is retained. -/
namespace InstalledOperationReuse

structure TimeM (α : Type) where
  val : α
  steps : Nat

structure Types where
  operation : Nat
  input : Nat
  deriving DecidableEq

structure Plan where
  types : Types
  meaning : Nat
  deriving DecidableEq

abbrev Catalog := Array (Option Plan)

def retainPlan (catalog : Catalog) (slot : Nat) (types : Types) : TimeM (Option Plan) :=
  let saved := catalog[slot]?.join
  ⟨saved.filter (fun plan => decide (plan.types = types)), 1⟩

def register (catalog : Catalog) (slot : Nat) (lowered : Option Plan) : Catalog :=
  if catalog[slot]?.join.isSome then catalog else catalog.setIfInBounds slot lowered

theorem admitted_plan_belongs_to_slot (catalog : Catalog) (slot : Nat) (types : Types)
    (plan : Plan) (accepted : (retainPlan catalog slot types).val = some plan) :
    catalog[slot]?.join = some plan ∧ plan.types = types := by
  cases located : catalog[slot]?.join with
  | none => simp [retainPlan, located] at accepted
  | some _ => simpa [retainPlan, located] using accepted

theorem admission_does_not_scan (catalog : Catalog) (slot : Nat) (types : Types) :
    (retainPlan catalog slot types).steps = 1 := rfl

theorem registered_slot_is_immutable (catalog : Catalog) (slot : Nat) (plan : Plan)
    (stored : catalog[slot]?.join = some plan) (lowered : Option Plan) :
    register catalog slot lowered = catalog := by
  simp [register, stored]

def genuine : Types := ⟨1, 2⟩
def impostor : Types := ⟨9, 2⟩
def vectorPlan : Plan := ⟨genuine, 42⟩
def vectorCatalog : Catalog := register #[none] 0 (some vectorPlan)

theorem vector_outcomes :
    (retainPlan vectorCatalog 0 genuine).val = some vectorPlan ∧
    (retainPlan vectorCatalog 0 impostor).val = none ∧
    (retainPlan vectorCatalog 0 impostor).val = none ∧
    (retainPlan vectorCatalog 0 genuine).val = some vectorPlan ∧
    (retainPlan vectorCatalog 1 genuine).val = none := by decide

theorem vector_steps : (retainPlan vectorCatalog 0 genuine).steps = 1 := rfl



/-! ## Built-in resource policy registry -/

structure Registry where
  digest : Nat
  deriving DecidableEq, Repr

def builtInM (freeze : Registry) (freezeCost : Nat) :
    Option Registry → TimeM (Registry × Option Registry)
  | none => ⟨(freeze, some freeze), freezeCost⟩
  | some r => ⟨(r, some r), 1⟩

def CellInv (freeze : Registry) (cell : Option Registry) : Prop :=
  cell = none ∨ cell = some freeze

theorem builtIn_equiv (freeze : Registry) (cost : Nat) (cell : Option Registry)
    (h : CellInv freeze cell) : (builtInM freeze cost cell).val.1 = freeze := by
  rcases h with h | h <;> subst h <;> rfl

theorem builtIn_inv (freeze : Registry) (cost : Nat) (cell : Option Registry)
    (h : CellInv freeze cell) : CellInv freeze (builtInM freeze cost cell).val.2 := by
  rcases h with h | h <;> subst h <;> exact Or.inr rfl

theorem builtIn_warm_cost (freeze : Registry) (cost : Nat) :
    (builtInM freeze cost (some freeze)).steps = 1 := rfl

end InstalledOperationReuse
