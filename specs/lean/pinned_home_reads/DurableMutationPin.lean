-- proof-mirror: crates/worth-runtime-world/src/publication/open_attempt.rs:113-126 sha256:f03aa1548aeca10e81a7b59e73924fc25113a82abec857686bb375edd4e6af18
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/world_section/staging.rs:103-160 sha256:7cc8280e5df402738b04d1f2678c033e05324a488551b991f98c37227b7b45f3
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/identity.rs:61-88 sha256:7a17050c4c295467fb940c1c8d6657f59e1079067de307e6e2e29134713acd4b
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/staging/flush/mandatory.rs:18-48 sha256:556115c7019596f2886f72c1c15e64a119031e3d3318930c7fb643237a7e5434
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/publication/current_root_owner/advance.rs:43-97 sha256:cf6984da6008842417497d9165437d70e91b888f9e13d673fc2a95c5e6d67cbd
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/stability/durable_pins/restore.rs:104-127 sha256:8ff31e1184ddccc186777c61a63649722ee663bab0f4d735074602e7ae1c369e
-- proof-mirror: crates/worth-runtime-world/src/lifecycle/owner/execution_service.rs:242-255 sha256:2f45bb24f794eba117ef9144809b54fcabbe07311fa0433b2cbb9a55b3aaca43
namespace DurableMutationPin

structure Member where
  successor : Nat
  mutation : Bool
  worldOccurrence : Bool
  frontier : Option Nat
  deriving DecidableEq

def complete (successor : Nat) : Member :=
  ⟨successor, true, true, some successor⟩

def coherent (member : Member) : Prop :=
  member.mutation = true ∧ member.worldOccurrence = true ∧
    member.frontier = some member.successor

-- No effect leaves the existing durable prefix unchanged. A full WAL
-- member extends the prefix once, with all three required entries.
inductive Publication : List Member → List Member → Prop
  | refused : Publication previous previous
  | durable : Publication previous (complete successor :: previous)

theorem publication_preserves_coherence {before after : List Member}
    (published : Publication before after)
    (coherentBefore : ∀ member ∈ before, coherent member) :
    ∀ member ∈ after, coherent member := by
  cases published with
  | refused => exact coherentBefore
  | durable =>
    intro member present
    simp only [List.mem_cons] at present
    rcases present with same | prior
    · subst member
      exact ⟨rfl, rfl, rfl⟩
    · exact coherentBefore member prior

theorem rolled_back_publication_has_no_pin {after : List Member}
    (published : Publication [] after) (noMutation : ∀ m ∈ after, m.mutation = false) :
    after = [] := by
  cases published with
  | refused => rfl
  | durable => exact Bool.noConfusion (noMutation _ (List.mem_cons_self ..))

-- Recovery derives the root generation from the pin record's own birth.
def recover (roots : List Nat) (member : Member) (expired : Bool) :
    Option (Option Nat) :=
  if expired then some none
  else
    match member.frontier with
    | none => some none
    | some generation =>
      if generation ∈ roots then some (some generation) else none

theorem active_pin_recovers_exact_generation (roots : List Nat) (member : Member)
    (valid : coherent member) (present : member.successor ∈ roots) :
    recover roots member false = some (some member.successor) := by
  simp [recover, valid.2.2, present]

theorem missing_active_generation_refuses_recovery (roots : List Nat) (member : Member)
    (valid : coherent member) (missing : member.successor ∉ roots) :
    recover roots member false = none := by
  simp [recover, valid.2.2, missing]

def mayReclaim (head candidate : Nat) (active : Option Nat) : Prop :=
  candidate ≠ head ∧ active ≠ some candidate

theorem active_generation_cannot_be_reclaimed (head generation : Nat) :
    ¬ mayReclaim head generation (some generation) := by
  intro permitted
  exact permitted.2 rfl

theorem expired_generation_can_be_reclaimed (head generation : Nat)
    (older : generation ≠ head) : mayReclaim head generation none := by
  exact ⟨older, by simp⟩

end DurableMutationPin
