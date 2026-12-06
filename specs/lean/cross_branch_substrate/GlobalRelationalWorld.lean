-- proof-mirror: crates/worth-global-substrate/src/revision.rs:18-22 sha256:3ec43862ae2e95b0ae9effe06fdfc7333d03f4a3c001e8b833f1751510a68b13
-- proof-mirror: crates/worth-global-substrate/src/admission.rs:23-31 sha256:7d7b3e5658124b11c34e5e9d19c2ee4e9c0c1682d1b4300ed9939e054ff011a8
-- proof-mirror: crates/worth-global-substrate/src/admission.rs:33-45 sha256:42727035a0115a5b1f626760980d22a2e09f231b194c4378c416f6a794b306d6
-- proof-mirror: workspaces/worth-query/crates/worth-query-declaration/src/application_schema/fragment/truth.rs:51-61 sha256:144755c20aec752e0f4675dc7f32c7a12362477cb4a8fc75436f7c6bcadec116
-- proof-mirror: crates/worth-runtime-world/src/global_relational/mod.rs:73-76 sha256:c5e5103ba330a6e9cb194ec1ea0eecf995640b11d662361f9ca4c278c2b91f34
-- proof-mirror: crates/worth-runtime-world/src/global_relational/mod.rs:114-118 sha256:8b572ef34602704d8037aa40b3c077d6aa30e1f4a318ab3a379eee291746b585
-- proof-mirror: crates/worth-runtime-world/src/global_relational/mod.rs:120-123 sha256:5299e94aeb372a66280f75f619975a6c0544ae220115650d3632e9d3345b28b6
-- proof-mirror: crates/worth-runtime-world/src/global_relational/mod.rs:125-132 sha256:0534eae02c953f6a73264b0293e26c11724e8ce43ca9bb83ec7b08a7c365664d
-- proof-mirror: crates/worth-runtime-world/src/global_relational/read.rs:43-58 sha256:7e225e03351f206750fd2a8baa9bce08412fab4852c35137d720f5d6de1c083a
-- proof-mirror: crates/worth-runtime-world/src/global_relational/read.rs:97-127 sha256:1983ef6c95cc31e2364c168a30138be5e91ae817727a614fce3cd4e5b56b5ad0
-- proof-mirror: crates/worth-runtime-world/src/global_relational/write.rs:29-33 sha256:ecb0a0e1da64c79ee4649c0b17dd1a2a3c638f6681208710650a13b53db54313
-- proof-mirror: crates/worth-runtime-world/src/global_relational/write.rs:42-55 sha256:393d1477e208f1e67600a06ef8dd4411d597f2cb82dd0b00a4932c086d07b871
-- proof-mirror: crates/worth-runtime-world/src/global_relational/write.rs:65-67 sha256:e0666ff50f3980788b92752bdf063b916aec4b4784254314e8a5b33e6a76ff74
-- proof-mirror: crates/worth-runtime-world/src/global_relational/write.rs:79-104 sha256:98e9886054c713375471425789abc7b95b9f33638f2fa0735e0cb3cbda89bd6d
-- proof-mirror: crates/worth-runtime-world/src/global_relational/write.rs:108-110 sha256:5a69abc943f6527094970f30ab9cfa7c7e4ea76c073a64b69e93b008d283ff94
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/application_installation/global_relational/action.rs:144-195 sha256:d77e9cd46284f51a9e3fd35b3aefe57872df696b1efb46b53d59f4e2b497e8fe
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/application_installation/global_relational/authorization.rs:74-189 sha256:cb4dbca6856d7469533649685256d31ee18a2b9f5247ca758dfe83f787fd6612
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/application_installation/global_relational/typed_read.rs:26-102 sha256:93c517352c9c0cb4bb9b0882b1c2001ae385129062a9d29bc3d5be777efe3236
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/global.rs:119-156 sha256:6cfcaeecfec5d34ebf5893710059627a42f63397549fca7ccba5972eca2a7bb6
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/global.rs:166-192 sha256:64152f2873c54709b18270ed7ab73bcd7b218aa8b6c87de2c6ccc0a3c853f99e
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/global/reader.rs:5-17 sha256:6bc1d496f599d881ea41198c8f128cac3a1d50a990e357b0c24d889d2f0fa0f6
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/global/reader.rs:34-66 sha256:3c078896c7906f907b1618c9bc55727d71ebe84b0ce63bce032998210cf77c30

namespace GlobalRelationalWorld

inductive Truth where
  | branched
  | global
  deriving DecidableEq

inductive Placement where
  | inherited
  | declared (truth : Truth)

def nativeTargetAllowed (source : Truth) (target : Placement) : Prop :=
  match target with
  | .inherited => source = .branched
  | .declared truth => source = truth

theorem admittedDeclaredTargetHasSameTruth (source target : Truth)
    (allowed : nativeTargetAllowed source (.declared target)) : source = target :=
  allowed

theorem globalRequiresDeclaredGlobalTarget (target : Placement)
    (allowed : nativeTargetAllowed .global target) : target = .declared .global := by
  cases target with
  | inherited => simp [nativeTargetAllowed] at allowed
  | declared truth =>
    change Truth.global = truth at allowed
    rw [← allowed]

structure Revision where
  home : Nat
  position : Nat
  deriving DecidableEq

structure World where
  revision : Revision
  rows : Nat → Nat
  globalGrant : Bool
  journal : List Nat

structure Session where
  sandbox : Bool
  branchGrant : Bool
  branchRows : Nat → Nat

inductive Outcome where
  | sandbox
  | stale
  | unauthorized
  | committed
  deriving DecidableEq

def admission (sandbox : Bool) (expected : Option Revision) (current : Revision)
    (grant : Bool) : Outcome :=
  if sandbox then .sandbox
  else if !grant then .unauthorized
  else if expected ≠ none ∧ expected ≠ some current then .stale
  else .committed

def applyWrite (world : World) (key : Nat) : World :=
  { world with
    revision := { world.revision with position := world.revision.position + 1 }
    rows := fun row => if row = key then world.rows row + 1 else world.rows row
    journal := key :: world.journal }

def publish (world : World) (session : Session) (expected : Option Revision)
    (key : Nat) : Outcome × World :=
  let result := admission session.sandbox expected world.revision world.globalGrant
  (result, if result = .committed then applyWrite world key else world)

def observeRow (world : World) (session : Session) (truth : Truth) (key : Nat) : Nat :=
  match truth with
  | .global => world.rows key
  | .branched => session.branchRows key

theorem sandboxKeepsState (world : World) (session : Session)
    (expected : Option Revision) (key : Nat) :
    publish world { session with sandbox := true } expected key = (.sandbox, world) := by
  simp [publish, admission]

theorem branchGrantCannotPublishOrDiscloseHead (world : World) (session : Session)
    (live : session.sandbox = false) (denied : world.globalGrant = false)
    (expected : Option Revision) (key : Nat) :
    publish world { session with branchGrant := true } expected key = (.unauthorized, world) := by
  simp [publish, admission, live, denied]

theorem branchChangesPreserveGlobalPublication (world : World) (session : Session)
    (granted : Bool) (rows : Nat → Nat) (expected : Option Revision) (key : Nat) :
    publish world { session with branchGrant := granted, branchRows := rows } expected key =
      publish world session expected key :=
  rfl

theorem staleRevisionKeepsState (world : World) (session : Session)
    (live : session.sandbox = false) (grant : world.globalGrant = true) (expected : Revision) (key : Nat)
    (moved : expected ≠ world.revision) :
    publish world session (some expected) key = (.stale, world) := by
  simp [publish, admission, live, grant, moved]

theorem foreignHomeKeepsState (world : World) (session : Session) (home : Nat)
    (live : session.sandbox = false) (grant : world.globalGrant = true)
    (foreign : home ≠ world.revision.home) (key : Nat) :
    publish world session (some ⟨home, world.revision.position⟩) key = (.stale, world) := by
  apply staleRevisionKeepsState world session live grant
  intro same
  exact foreign (congrArg Revision.home same)

theorem refusalPreservesWorld (world : World) (session : Session) (expected : Option Revision)
    (key : Nat) (refused : (publish world session expected key).1 ≠ .committed) :
    (publish world session expected key).2 = world := by
  simp only [publish] at refused ⊢
  rw [ite_eq_right refused]

theorem competingCompareAndSetRefused (world : World) (first second : Session)
    (firstLive : first.sandbox = false) (secondLive : second.sandbox = false)
    (grant : world.globalGrant = true) (firstKey secondKey : Nat) :
    let published := (publish world first (some world.revision) firstKey).2
    publish published second (some world.revision) secondKey = (.stale, published) := by
  have moved : world.revision ≠
      { world.revision with position := world.revision.position + 1 } := by
    intro equal
    exact Nat.ne_of_lt (Nat.lt_succ_self _) (congrArg Revision.position equal)
  simp [publish, admission, applyWrite, firstLive, secondLive, grant, moved]

theorem disjointWritesBothArrive (world : World) (first second : Session)
    (firstLive : first.sandbox = false) (secondLive : second.sandbox = false)
    (grant : world.globalGrant = true) (firstKey secondKey : Nat) (different : firstKey ≠ secondKey) :
    let successor := (publish (publish world first none firstKey).2 second none secondKey).2
    successor.revision.position = world.revision.position + 2 ∧
      observeRow successor first .global firstKey = world.rows firstKey + 1 ∧
      observeRow successor second .global secondKey = world.rows secondKey + 1 := by
  simp [publish, admission, applyWrite, observeRow, firstLive, secondLive, grant,
    different, Ne.symm different, Nat.add_assoc]

theorem globalPublicationIsVisibleAcrossBranches (world : World) (writer reader : Session)
    (live : writer.sandbox = false) (grant : world.globalGrant = true) (key : Nat) :
    let published := (publish world writer none key).2
    observeRow published reader .global key = observeRow world writer .global key + 1 ∧
      observeRow published reader .branched key = observeRow world reader .branched key := by
  simp [publish, admission, applyWrite, observeRow, live, grant]

def recordedWrites (key : Nat) : List Nat → Nat
  | [] => 0
  | written :: earlier => if key = written then recordedWrites key earlier + 1
    else recordedWrites key earlier

def AgreesWithJournal (world : World) : Prop :=
  world.revision.position = world.journal.length ∧
    ∀ key, world.rows key = recordedWrites key world.journal

theorem publicationPreservesJournal (world : World) (agrees : AgreesWithJournal world)
    (session : Session) (expected : Option Revision) (key : Nat) :
    AgreesWithJournal (publish world session expected key).2 := by
  rcases agrees with ⟨position, rows⟩
  simp only [publish]
  split
  · exact ⟨by simp [applyWrite, position], by intro row; simp [applyWrite, recordedWrites, rows]⟩
  · exact ⟨position, rows⟩

structure Write where
  session : Session
  expected : Option Revision
  key : Nat

def run (initial : World) (writes : List Write) : World :=
  writes.foldl (fun world write => (publish world write.session write.expected write.key).2) initial

theorem everyPublicationOrderAgreesWithJournal (initial : World) (agrees : AgreesWithJournal initial)
    (writes : List Write) : AgreesWithJournal (run initial writes) := by
  induction writes generalizing initial with
  | nil => exact agrees
  | cons write rest ih =>
    exact ih _ (publicationPreservesJournal initial agrees write.session write.expected write.key)

end GlobalRelationalWorld

open GlobalRelationalWorld in
def main : IO Unit := do
  for sandbox in [false, true] do
    for home in [1, 2] do
      for position in [3, 4, 18446744073709551615] do
        let outcome := admission sandbox (some ⟨home, position⟩) ⟨1, 3⟩ true
        let tag := match outcome with
          | .sandbox => "sandbox"
          | .stale => "stale"
          | .unauthorized => "unauthorized"
          | .committed => "admitted"
        IO.println s!"{sandbox} {home} {position} {tag}"
