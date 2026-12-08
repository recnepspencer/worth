-- proof-mirror: crates/worth-merge-algebra/src/lifecycle_resolution.rs:48-108 sha256:9443a6e2fcda0232edd94ced1dcecc6b40d4c0a9abc3875222949f6d437b397a
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/resolution_choice.rs:37-75 sha256:4c4b7c9b672e4ed6d3c849022fb6fe722ed40fdff7f6e21f1c725d46059eaf36
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/resolution_choice.rs:92-111 sha256:7ceff7a7419fe2eb9539390461b427a86c9e946ac0ae99a0dc58e5551fedffc3
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/review_packet.rs:244-250 sha256:49f8862f7bc344947c028f4f90e60bc83d5c7c58ada950079ed1392468ec34c1
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/entity_draft.rs:107-129 sha256:ef4e64894dfa4439bed61b2def905867287f807d9fd962a5d1b9dc5e3425bd2d
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/relation_draft/resolution.rs:56-91 sha256:1735995650a0ba6b96f202733f41ccc7ca3b4290a17b0c00e72f174088c1c495
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/review/pinned.rs:108-125 sha256:25fa19277c83cdb41151eb2e524ca930d28654ab475e5506228b8d26ba90b851
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/review/session.rs:251-297 sha256:d0fec11adcc907e8e4531ef57d21d80ff5bbe0c026cb376d6fcb97fb3250a41d
-- proof-mirror: crates/worth-merge-algebra/src/lifecycle_resolution.rs:15-34 sha256:54fd874ae39161e5103a9617bcb555fa3e221a5575f4b967f9143293eed0485d
import Lean

namespace RelationLifecycleResolution

inductive Family where
  | value | relation | lifecycle | naming
deriving DecidableEq

inductive Choice where
  | value (source : Bool)
  | relationSide (source : Bool)
  | relationPayload (payload : List UInt8)
  | lifecycle (posture : Fin 3)
  | naming (source : Bool)
deriving DecidableEq

def Choice.family : Choice → Family
  | .value _ => .value
  | .relationSide _ | .relationPayload _ => .relation
  | .lifecycle _ => .lifecycle
  | .naming _ => .naming

inductive Slot where
  | unresolved (family : Family)
  | resolved (choice : Choice)

def resolve (slot : Slot) (choice : Choice) : Option Slot :=
  match slot with
  | .unresolved family =>
    if family = choice.family then some (.resolved choice) else none
  | .resolved _ => none

def Slot.ready : Slot → Bool
  | .unresolved _ => false
  | .resolved _ => true

def ready (slots : List Slot) : Bool := slots.all Slot.ready

theorem admits_exactly_the_unresolved_family (slot : Slot) (choice : Choice) :
    resolve slot choice = some (.resolved choice) ↔ slot = .unresolved choice.family := by
  cases slot with
  | unresolved family => by_cases h : family = choice.family <;> simp [resolve, h]
  | resolved previous => simp [resolve]

theorem cannot_replace_a_resolution (prior subsequent : Choice) :
    resolve (.resolved prior) subsequent = none := rfl

theorem seal_requires_every_slot (slots : List Slot) (family : Family) :
    ready slots = true → .unresolved family ∉ slots := by
  intro allReady member
  exact Bool.noConfusion ((List.all_eq_true.mp allReady) (.unresolved family) member)

inductive RecordEdit where
  | keepTarget | deleteTarget | restoreSource
deriving DecidableEq

def presenceChoice (target source delete : Bool) : Option RecordEdit :=
  match target, source, delete with
  | true, false, true => some .deleteTarget
  | false, true, false => some .restoreSource
  | true, false, false | false, true, true => some .keepTarget
  | true, true, _ | false, false, _ => none

theorem restored_record_has_a_live_source (target source delete : Bool) :
    presenceChoice target source delete = some .restoreSource →
      target = false ∧ source = true ∧ delete = false := by
  cases target <;> cases source <;> cases delete <;> decide

structure Endpoints where
  child : Bool
  parent : Bool

def admitted (edge : Endpoints) : Bool := edge.child && edge.parent

structure TimeM (α : Type) where
  result : α
  steps : Nat

-- The bounded fold over already selected conflict rows and endpoint evidence.
-- Loading evidence and traversing Native graph-law scopes have their own cost.
def judgeEdges : List Endpoints → TimeM Bool
  | [] => ⟨true, 1⟩
  | e :: edges =>
    let remaining := judgeEdges edges
    ⟨admitted e && remaining.result, remaining.steps + 2⟩

def judgeDraft : List Slot → List Endpoints → TimeM Bool
  | [], edges => judgeEdges edges
  | s :: slots, edges =>
    let remaining := judgeDraft slots edges
    ⟨s.ready && remaining.result, remaining.steps + 1⟩

theorem edge_steps (edges : List Endpoints) :
    (judgeEdges edges).steps = 1 + 2 * edges.length := by
  induction edges with
  | nil => rfl
  | cons edge rest ih => simp [judgeEdges, ih]; omega

theorem draft_steps (slots : List Slot) (edges : List Endpoints) :
    (judgeDraft slots edges).steps = 1 + slots.length + 2 * edges.length := by
  induction slots with
  | nil => simp [judgeDraft, edge_steps]
  | cons slot rest ih => simp [judgeDraft, ih]; omega

theorem judged_edges_have_both_ends (edges : List Endpoints) :
    (judgeEdges edges).result = true ↔
      ∀ edge ∈ edges, edge.child = true ∧ edge.parent = true := by
  induction edges with
  | nil => simp [judgeEdges]
  | cons edge rest ih => simp [judgeEdges, admitted, ih]

-- The payload of tag (1, 2) is the already canonical byte string produced by
-- the scalar codec. These tags are the production choice encoding.
def choiceBytes : Choice → List UInt8
  | .value source => [0, if source then 1 else 0]
  | .relationSide source => [1, if source then 1 else 0]
  | .relationPayload payload => 1 :: 2 :: payload
  | .lifecycle posture => [2, UInt8.ofNat posture.val]
  | .naming source => [3, if source then 1 else 0]

def readChoice : List UInt8 → Option Choice
  | [0, 0] => some (.value false)
  | [0, 1] => some (.value true)
  | [1, 0] => some (.relationSide false)
  | [1, 1] => some (.relationSide true)
  | 1 :: 2 :: payload => some (.relationPayload payload)
  | [2, 0] => some (.lifecycle 0)
  | [2, 1] => some (.lifecycle 1)
  | [2, 2] => some (.lifecycle 2)
  | [3, 0] => some (.naming false)
  | [3, 1] => some (.naming true)
  | _ => none

theorem choice_roundtrip (c : Choice) : readChoice (choiceBytes c) = some c := by
  cases c with
  | value bit | relationSide bit | naming bit => cases bit <;> rfl
  | relationPayload bytes => rfl
  | lifecycle posture =>
    obtain ⟨n, hn⟩ := posture
    have h : n = 0 ∨ n = 1 ∨ n = 2 := by omega
    rcases h with h | h | h <;> subst n <;> rfl

-- Field lengths in the Rust preimage use fixed-width u64. Here a natural
-- represents one such decoded length or index, and every payload byte one cell.
def framed (rows : List (Nat × Choice)) : List Nat :=
  match rows with
  | [] => []
  | (index, choice) :: rest =>
    let bytes := choiceBytes choice
    index :: bytes.length :: (bytes.map UInt8.toNat ++ framed rest)

def readRows : Nat → List Nat → Option (List (Nat × Choice))
  | 0, [] => some []
  | count + 1, index :: length :: tail => do
    let choice ← readChoice ((tail.take length).map UInt8.ofNat)
    let rest ← readRows count (tail.drop length)
    pure ((index, choice) :: rest)
  | _, _ => none

theorem framed_roundtrip (rows : List (Nat × Choice)) :
    readRows rows.length (framed rows) = some rows := by
  induction rows with
  | nil => rfl
  | cons row rest ih =>
    obtain ⟨index, choice⟩ := row
    simp [framed, readRows, List.map_map, Function.comp_def, choice_roundtrip, ih]

def resolutionPreimage (rows : List (Nat × Choice)) : List Nat :=
  rows.length :: framed rows

theorem distinct_resolutions_have_distinct_preimages :
    Function.Injective resolutionPreimage := by
  intro left right identical
  simp only [resolutionPreimage, List.cons.injEq] at identical
  have same := congrArg (readRows left.length) identical.2
  rw [framed_roundtrip, identical.1, framed_roundtrip] at same
  exact Option.some.inj same

end RelationLifecycleResolution
