-- proof-mirror: crates/worth-signal/src/data/graph/topology/pending_revalidation/dirty_cone.rs:11-51 sha256:c910ffc61c32a47f36de92aebece5c34b1ea87d86ccb5f5708aa7250e0fd2acc
-- proof-mirror: crates/worth-signal/src/data/graph/topology/pending_revalidation/resolution_preparation.rs:155-174 sha256:0d4e6c3b8bccf5ca45f62712de876ba1c645b7d9ae35e6d959bf452554ca72a1
-- proof-mirror: crates/worth-signal/src/data/persistent_vector/persistent_fork.rs:17-62 sha256:c5be903362da976f04d56152666f0b06d07aa3df706bffe35cd87b2ae8ba2bbf
-- proof-mirror: crates/worth-signal/src/data/persistent_vector/fork_page.rs:25-65 sha256:6123d45b93e518459e5b43d9bc76ad7390f31b267325491cfb7e0de7f3489273
-- proof-mirror: crates/worth-signal/src/data/persistent_vector/fork_page_position.rs:7-21 sha256:f674c196d4078f9cdfb8c52e1af7cfbf08aa92a17c99f5e16d7a9cf9412f25ee
-- proof-mirror: crates/worth-signal/src/durability/overlay/basis.rs:36-50 sha256:308610d19246498f73817805b70cbc411ac9af6af0b8d2f85efc4c99e66f625d
-- proof-mirror: crates/worth-signal/src/durability/overlay/key.rs:73-92 sha256:803fc84db4ee1d8b4257c12bec34a7922b864d80f0ae75a6cf939faad32f4343
-- proof-mirror: crates/worth-signal/src/durability/overlay/page.rs:116-158 sha256:b1634f94aae7ad46500a423be9821d70b6fbe27c3447cab1f73f2ac4893229ad
-- proof-mirror: crates/worth-signal/src/durability/overlay/page_lookup.rs:16-70 sha256:3698ea860e2492a48530897dd48cdaa5d195b75da54219f58150dae671c92434
-- proof-mirror: crates/worth-signal/src/durability/overlay/header_match.rs:48-75 sha256:fa392ea96c6b22b46679ded4a1740c4165d881e3dd6ae4ed84603ca6834d91e0
-- proof-mirror: crates/worth-signal/src/durability/overlay/row_extent.rs:7-19 sha256:95d35337393c1213298a644ed6f73e9d52ec645744e76c3a0b1d2c01cef4e5ce
-- proof-mirror: crates/worth-signal/src/data/retained_storage/preparation/visit_budget.rs:29-44 sha256:537bfd9c5a37b9774d35a7b363d599701b7d063005552f8ec34dc2dec1fe95b3
-- proof-mirror: crates/worth-execution/src/framing.rs:85-97 sha256:4c1b703eedb8888ce4872dc76d415657acea99b623aef4b624dae7772347fa96
-- proof-mirror: crates/worth-execution/src/framing.rs:137-154 sha256:3dd527dbbff7e4e05c9554cda7f6d3d536171cbb159d9dd6e2b7ec50b35d210a
-- proof-mirror: crates/worth-signal/src/data/graph/runtime/effect/output_commit.rs:148-160 sha256:e05dce45e1109317e752ad4126fd5ca1d4de8df7e5e68a78e25cfe12b59b76ad
-- proof-mirror: crates/worth-signal/src/logic/invalidation/causality/dependency_admission.rs:122-174 sha256:5ff86af1b1460db417deacc39440563d847d7738785d5042b6b8b6e2a80ccfa4
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/world_section/readmission/signal_overlay.rs:53-88 sha256:24a8859ba68737ce9af8b4f0272b0b85faf73c02d108bf1cf8e7c8982a32dc4e
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/world_section/readmission/signal_overlay.rs:129-142 sha256:f0efedcebc2d4d1f87b73a5af7ac4d1534072acc23e22ae0a04900fbb22aedae
-- proof-mirror: crates/worth-signal/src/branch/owner_services/durable_source_port/volatile_input.rs:34-63 sha256:0bd5b733b046f5f2699b65e477b6eddab2d58bcca06d66200a9849685c9a413e
-- The indexed in-memory page representation of Signal's branch storage.
import Std

namespace SignalBranchOverlay

structure TimeM (α : Type) where
  value : α
  steps : Nat

inductive VectorRoot (α : Type)
  | exclusive (values : List α)
  | shared (base : List α) (changed : Nat → Option α)

def fork (root : VectorRoot α) : TimeM (VectorRoot α × VectorRoot α) :=
  match root with
  | .exclusive values =>
    -- Install the moved base and the empty overlay before retaining both.
    let shared := VectorRoot.shared values (fun _ => none)
    ⟨(shared, shared), 4⟩
  | shared@(.shared _ _) =>
    ⟨(shared, shared), 2⟩

theorem fork_overlay_constant_steps (root : VectorRoot α) :
    (fork root).steps ≤ 4 := by
  cases root <;> simp [fork]


structure Page (α : Type) where
  base : Nat → Option α
  baseLength : Nat
  overrides : Nat → Option α
  appended : Nat → Option α

def appendedPosition (baseLength offset : Nat) : Option Nat :=
  if offset < baseLength then none else some (offset - baseLength)

def read (page : Page α) (baseIndex offset : Nat) : Option α :=
  match appendedPosition page.baseLength offset with
  | some index => page.appended index
  | none => (page.overrides offset).orElse (fun _ => page.base baseIndex)

def replaceInherited (page : Page α) (offset : Nat) (value : α) : Page α :=
  { page with overrides := fun index =>
      if index = offset then some value else page.overrides index }

-- Interpreting a sparse page after a write agrees with updating an already
-- materialized array at that offset. The untouched case includes appends.
theorem read_after_replacing_inherited (page : Page α)
    (slot offset baseIndex : Nat) (value : α) (inherited : slot < page.baseLength) :
    read (replaceInherited page slot value) baseIndex offset =
      if offset = slot then some value else read page baseIndex offset := by
  by_cases hits : offset = slot
  · subst offset
    simp [read, replaceInherited, appendedPosition, inherited]
  · by_cases isBase : offset < page.baseLength <;>
      simp [read, replaceInherited, appendedPosition, hits, isBase]

theorem missing_override_reads_inherited_slot (page : Page α)
    (offset baseIndex : Nat) (inherited : offset < page.baseLength)
    (miss : page.overrides offset = none) :
    read page baseIndex offset = page.base baseIndex := by
  simp [read, appendedPosition, inherited, miss]

theorem appended_slots_never_fall_back (page : Page α)
    (offset firstBaseIndex secondBaseIndex : Nat) (appended : page.baseLength ≤ offset) :
    read page firstBaseIndex offset = read page secondBaseIndex offset := by
  simp [read, appendedPosition, Nat.not_lt_of_ge appended]

-- A subtree under an unchanged output is not scheduled. An edge visits
-- its consumer plus the remaining subscribers of the producer.
inductive DirtyCone
  | empty
  | resolve (changed : Bool) (subscribers : DirtyCone)
  | edge (consumer remaining : DirtyCone)

def dirtyNodes : DirtyCone → Nat
  | .empty => 0
  | .resolve changed next => 1 + (if changed then dirtyNodes next else 0)
  | .edge consumer remaining => dirtyNodes consumer + dirtyNodes remaining

def touchedEdges : DirtyCone → Nat
  | .empty => 0
  | .resolve changed next => if changed then touchedEdges next else 0
  | .edge consumer remaining => 1 + touchedEdges consumer + touchedEdges remaining

def invalidate : DirtyCone → TimeM Unit
  | .empty => ⟨(), 0⟩
  | .resolve false _ => ⟨(), 1⟩
  | .resolve true next => ⟨(), 1 + (invalidate next).steps⟩
  | .edge consumer remaining =>
    ⟨(), 2 + (invalidate consumer).steps + (invalidate remaining).steps⟩

theorem invalidate_cone_bounded_by_dirty_cut (cone : DirtyCone) :
    (invalidate cone).steps ≤ dirtyNodes cone + 2 * touchedEdges cone := by
  induction cone with
  | empty => simp [invalidate, dirtyNodes, touchedEdges]
  | resolve changed next bounded =>
    cases changed <;> simp [invalidate, dirtyNodes, touchedEdges] at * <;> omega
  | edge consumer remaining consumerBound remainingBound =>
    simp only [invalidate, dirtyNodes, touchedEdges]
    omega

structure OverlayEntryKey where
  node : Nat
  dependencies : Nat
  scope : Nat
  schema : Nat
  deriving DecidableEq

def lookupOverlay (key : OverlayEntryKey) : List (OverlayEntryKey × α) → Option α
  | [] => none
  | (recorded, value) :: rest =>
    if key = recorded then some value else lookupOverlay key rest

def lookupOrInherited (key : OverlayEntryKey) (rows : List (OverlayEntryKey × α))
    (inherited : Option α) : Option α :=
  (lookupOverlay key rows).orElse (fun _ => inherited)

theorem lookup_overlay_refines_base_fallback (key : OverlayEntryKey)
    (rows : List (OverlayEntryKey × α)) (inherited : Option α) :
    lookupOrInherited key rows inherited =
      ((rows.find? (fun row => decide (key = row.1))).map Prod.snd).orElse
        (fun _ => inherited) := by
  induction rows with
  | nil => rfl
  | cons row rest ih =>
    obtain ⟨recorded, value⟩ := row
    by_cases hit : key = recorded
    · simp [lookupOrInherited, lookupOverlay, List.find?, hit]
    · simpa [lookupOrInherited, lookupOverlay, List.find?, hit] using ih

structure SidecarBasis where
  branch : Nat
  commit : Nat
  schema : Nat
  scope : Nat
  deriving DecidableEq

structure Sidecar (α : Type) where
  basis : SidecarBasis
  checksum : Nat
  body : α

def readmitSidecar (expected : SidecarBasis) (digest : SidecarBasis → α → Nat)
    (page : Sidecar α) : Option α :=
  if page.checksum = digest page.basis page.body then
    if page.basis = expected then some page.body else none
  else none

theorem corrupted_or_mismatched_sidecar_fails_closed (expected : SidecarBasis)
    (digest : SidecarBasis → α → Nat) (page : Sidecar α) :
    readmitSidecar expected digest page = none ↔
      page.checksum ≠ digest page.basis page.body ∨
      page.basis.branch ≠ expected.branch ∨
      page.basis.commit ≠ expected.commit ∨
      page.basis.schema ≠ expected.schema ∨
      page.basis.scope ≠ expected.scope := by
  cases page with
  | mk basis checksum body =>
    cases basis
    cases expected
    simp [readmitSidecar, SidecarBasis.mk.injEq]
    omega

end SignalBranchOverlay
