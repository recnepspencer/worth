/-
Lease-only branch admission for the warm `session.run` auto-key seed.

Mirrors
  workspaces/worth-query/crates/worth-query-host/src/session/auto_key.rs
      `durable_branch_seed_in_advancement`              -> `runWith admitLease`
      (before: the same seed over a full `select`)      -> `runWith select`
  workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/
    primary_graph/product_operation/context.rs
      `WorthQueryProductEntry::admit_lease`             -> `admitLease`
      `WorthQueryProductEntry::admit_occurrence`        -> `ownedOccurrence`
      `WorthQueryProductEntry::select_with_request`     -> `select`
  workspaces/worth-query/crates/worth-query-execution/src/domain_computation/
    primary_graph/product_operation/context.rs
      `WorthQueryProductEntry::admit_lease` (forwarding)

`session.run` derives its automatic idempotency key from the durable branch
coordinates of the selected head: branch name, lifecycle incarnation,
reference generation and selected commit. It used to obtain them through a
full selection (admit the occurrence, check the owner, retain an application
basis, bind the selected program interpretation) and then dropped everything
except those four values. The first preparation step of probe 0 performs the
same full selection again in the same advancement, maps its refusal the same
way (`Request(ProductSelection(_))`), and nothing fallible runs in between.

The seed now admits only the occurrence's lease. The model shows:

  * `admit_of_select`, `admit_refusal_is_select_refusal`: whenever selection
    yields a lease, lease admission yields the same lease (so the same seed),
    and every lease-admission refusal is selection's refusal;
  * `admit_ignores_query_basis`: lease admission reads no application basis
    and binds no program, so it cannot depend on either;
  * `run_equiv`: the whole call (seed, then probe 0's selection) has exactly
    the same outcome either way, including every basis or program refusal,
    which now surfaces from probe 0's selection with the same denial;
  * `seed_tracks_head`: a lease admitted after a commit names the new head,
    so the seed never repeats a consumed head's coordinates;
  * `warm_run_saves`: on the warm path the call does one application basis
    retention and one program binding fewer.

Standing principal reuse requires the selected World head to agree with
contiguous canonical publications and the global registry revision to remain
current. A missing publication, changed authority, or absent calendar
boundary requires fresh resolution. Scope and operation admission still run
against the newly selected basis. Attempt scratch releases its elements
before retaining the empty buffer and discards capacity above 128 KiB.
-/

-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/auto_key.rs:120-142 sha256:6bc1ce893d2fe8123592c8b07e938d58d374e73a1ade7e4d5b3b18267505974e
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/product_operation/context.rs:247-297 sha256:144d686d6b2b8e48da555c6d280b972f67c8a3d6e5669cc822353739456d002e
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/context.rs:220-230 sha256:172675dede7ca3c6ec54782b42c500f925a463c128aeaf20bbe6ba71744aa604

-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/application_attempt/provider_binding/attempt_scratch.rs:6-50 sha256:c3cb34a667f05fb85d86624a27b2e77156db38b9b03c8b0597222b709011f72f

-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/product_operation/warm_principal_admission.rs:1-330 sha256:e487d63cd2f0e2ac88c3ab7f84296faf9bd5bc70dd35bd4f60dafbdd3e0ad1d0
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/product_operation/warm_principal_admission/epoch.rs:1-85 sha256:fe0406677803735fdde84d2f7ee2d9b5a4696b89638a27265e0c71d2d675ad56
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/authenticated_principal/global_currentness.rs:65-72 sha256:a1e1878ecb2e388077220d7e6da66ec0ef5cfedd37b0faeeaf8f19be007f5507
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-contracts/src/runtime_time/capability_calendar.rs:20-35 sha256:96f245443a8a8ee14c45329dd5e97c446a6b1a26943eb9cf2a15cee22281d709
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/local_calendar/capability_calendar.rs:13-57 sha256:40a0b742cf522caa44026e9ad8dae81a8cccba6b4a29e60d03634ddeffc5109a

namespace WarmSessionPrep

inductive Denial where
  | foreignPhase
  | admission (code : Nat)
  | foreignOwner
  | basis (code : Nat)
  | program (code : Nat)
  deriving DecidableEq, Repr

/-- An admitted branch lease: its durable coordinates and its World owner. -/
structure Lease where
  name : Nat
  lifecycle : Nat
  generation : Nat
  commit : Nat
  owner : Nat
  deriving DecidableEq, Repr

/-- What one advancement's selection reads, and what each step costs. -/
structure World where
  phaseOwned : Bool
  occurrence : Except Denial Lease
  homeOwner : Nat
  basis : Option Denial
  program : Option Denial
  admitCost : Nat
  basisCost : Nat
  programCost : Nat

/-- The foreign-phase check, occurrence admission and owner check that both
`admit_lease` and `select` perform first. -/
def ownedOccurrence (w : World) : Except Denial Lease :=
  if w.phaseOwned then
    match w.occurrence with
    | .error d => .error d
    | .ok l => if l.owner = w.homeOwner then .ok l else .error .foreignOwner
  else .error .foreignPhase

def admitLease (w : World) : Except Denial Lease := ownedOccurrence w

def select (w : World) : Except Denial Lease :=
  match ownedOccurrence w with
  | .error d => .error d
  | .ok l =>
    match w.basis with
    | some d => .error d
    | none =>
      match w.program with
      | some d => .error d
      | none => .ok l

abbrev Seed := Nat × Nat × Nat × Nat

/-- The digest input; SHA-256 over equal inputs is equal. -/
def seed (l : Lease) : Seed := (l.name, l.lifecycle, l.generation, l.commit)

inductive Outcome where
  | refused (d : Denial)
  | prepared (s : Seed) (selected : Lease)
  deriving DecidableEq, Repr

/-- Probe 0: its first fallible step is the same full selection. -/
def prepare (w : World) (s : Seed) : Outcome :=
  match select w with
  | .error d => .refused d
  | .ok l => .prepared s l

def runWith (seedLease : World → Except Denial Lease) (w : World) : Outcome :=
  match seedLease w with
  | .error d => .refused d
  | .ok l => prepare w (seed l)

theorem admit_of_select (w : World) (l : Lease) (h : select w = .ok l) :
    admitLease w = .ok l := by
  unfold select at h
  unfold admitLease
  cases ho : ownedOccurrence w with
  | error d => rw [ho] at h; cases h
  | ok l' =>
    rw [ho] at h
    cases hb : w.basis with
    | some d => rw [hb] at h; cases h
    | none =>
      rw [hb] at h
      cases hp : w.program with
      | some d => rw [hp] at h; cases h
      | none => rw [hp] at h; exact h

theorem admit_refusal_is_select_refusal (w : World) (d : Denial)
    (h : admitLease w = .error d) : select w = .error d := by
  unfold admitLease at h
  unfold select
  rw [h]

theorem admit_ignores_query_basis (w : World) (b p : Option Denial) :
    admitLease { w with basis := b, program := p } = admitLease w := by
  rfl

theorem run_equiv (w : World) : runWith admitLease w = runWith select w := by
  unfold runWith prepare admitLease select
  cases ho : ownedOccurrence w with
  | error d => rfl
  | ok l =>
    cases hb : w.basis with
    | some d => rfl
    | none =>
      cases hp : w.program with
      | some d => rfl
      | none => rfl

theorem seed_tracks_head (l l' : Lease) (h : l.commit ≠ l'.commit) :
    seed l ≠ seed l' := by
  intro hs
  unfold seed at hs
  injection hs with _ hs
  injection hs with _ hs
  injection hs with _ hs
  exact h hs

/-- Steps of one selection. -/
def selectSteps (w : World) : Nat :=
  match ownedOccurrence w with
  | .error _ => w.admitCost
  | .ok _ =>
    match w.basis with
    | some _ => w.admitCost + w.basisCost
    | none => w.admitCost + w.basisCost + w.programCost

def admitSteps (w : World) : Nat := w.admitCost

/-- The seed's admission, then probe 0's selection when the seed succeeded. -/
def runSteps (seedSteps : World → Nat) (seedLease : World → Except Denial Lease)
    (w : World) : Nat :=
  seedSteps w +
    match seedLease w with
    | .error _ => 0
    | .ok _ => selectSteps w

theorem warm_run_saves (w : World) (l : Lease) (ho : ownedOccurrence w = .ok l)
    (hb : w.basis = none) (hp : w.program = none) :
    runSteps selectSteps select w
      = runSteps admitSteps admitLease w + w.basisCost + w.programCost := by
  unfold runSteps selectSteps admitSteps admitLease select
  rw [ho, hb, hp]
  simp only []
  omega

/-- A decided warm trace: one owned live branch, then a commit moves its head. -/
def warmWorld (commit : Nat) : World :=
  { phaseOwned := true
    occurrence := .ok { name := 7, lifecycle := 1, generation := 2, commit := commit, owner := 3 }
    homeOwner := 3, basis := none, program := none
    admitCost := 2, basisCost := 5, programCost := 4 }

theorem vector_outcomes :
    runWith admitLease (warmWorld 10) = .prepared (7, 1, 2, 10)
        { name := 7, lifecycle := 1, generation := 2, commit := 10, owner := 3 }
    ∧ runWith admitLease (warmWorld 11) ≠ runWith admitLease (warmWorld 10)
    ∧ runWith admitLease { warmWorld 10 with homeOwner := 4 } = .refused .foreignOwner
    ∧ runWith admitLease { warmWorld 10 with basis := some (.basis 1) }
        = .refused (.basis 1) := by
  decide

theorem vector_steps :
    runSteps selectSteps select (warmWorld 10) = 22
    ∧ runSteps admitSteps admitLease (warmWorld 10) = 13 := by
  decide

namespace AdmissionEpoch

inductive GrantPosture where
  | standing | recordScoped | emergency
  deriving DecidableEq

structure Custody where
  homeIncarnation : Nat
  branch : Nat
  principal : Nat
  deriving DecidableEq

structure Epoch where
  branchAuthority : Nat
  globalAuthority : Nat
  deriving DecidableEq

structure Admitted where
  custody : Custody
  epoch : Epoch
  posture : GrantPosture
  observedAt : Int
  validUntil : Int

def accepts (entry : Admitted) (custody : Custody) (epoch : Epoch) (now : Int) : Prop :=
  entry.posture = .standing ∧
    entry.custody = custody ∧
    entry.epoch = epoch ∧
    entry.observedAt ≤ now ∧ now < entry.validUntil

instance (entry : Admitted) (custody : Custody) (epoch : Epoch) (now : Int) :
    Decidable (accepts entry custody epoch now) := by
  unfold accepts
  infer_instance

def branchCommit (epoch : Epoch) : Epoch :=
  { epoch with branchAuthority := epoch.branchAuthority + 1 }

def globalCommit (epoch : Epoch) : Epoch :=
  { epoch with globalAuthority := epoch.globalAuthority + 1 }

theorem branch_revocation_refuses (entry : Admitted) (now : Int) :
    ¬ accepts entry entry.custody (branchCommit entry.epoch) now := by
  intro h
  have replaced := congrArg Epoch.branchAuthority h.2.2.1
  simp [branchCommit] at replaced

theorem global_revocation_refuses (entry : Admitted) (now : Int) :
    ¬ accepts entry entry.custody (globalCommit entry.epoch) now := by
  intro h
  have replaced := congrArg Epoch.globalAuthority h.2.2.1
  simp [globalCommit] at replaced

theorem exact_expiry_refuses (entry : Admitted) (custody : Custody) (epoch : Epoch) :
    ¬ accepts entry custody epoch entry.validUntil := by
  intro h
  exact Int.lt_irrefl _ h.2.2.2.2

theorem branch_stays_scoped (entry : Admitted) (custody : Custody) (epoch : Epoch)
    (now : Int) (different : entry.custody.branch ≠ custody.branch) :
    ¬ accepts entry custody epoch now := by
  intro h
  exact different (congrArg Custody.branch h.2.1)

theorem non_standing_refuses (entry : Admitted) (custody : Custody) (epoch : Epoch)
    (now : Int) (posture : entry.posture ≠ .standing) :
    ¬ accepts entry custody epoch now := by
  intro h
  exact posture h.1

/-- The publication listener can carry an epoch only when it has a contiguous,
exact, authority-preserving first-parent delta. -/
def observe (tracked firstParent : Option Nat) (head : Nat)
    (authorityPreserved : Bool) : Option Nat :=
  match tracked with
  | none => none
  | some parent =>
    if head = parent then tracked
    else if tracked = firstParent ∧ authorityPreserved then some head else none

theorem pending_publication_refuses (old new : Nat) (changed : old ≠ new) :
    some old ≠ some new := by
  exact fun same => changed (Option.some.inj same)

theorem authority_touch_invalidates (old new : Nat) (changed : new ≠ old) :
    observe (some old) (some old) new false = none := by
  simp [observe, changed]

theorem discontinuous_delivery_invalidates (old parent new : Nat)
    (discontinuous : old ≠ parent) (changed : new ≠ old) :
    observe (some old) (some parent) new true = none := by
  simp [observe, discontinuous, changed]

def acceptsAtHead (entry : Admitted) (custody : Custody) (epoch : Epoch)
    (coveredHead : Option Nat) (selectedHead : Nat) (now : Int) : Prop :=
  coveredHead = some selectedHead ∧ accepts entry custody epoch now

theorem publication_before_delivery_never_accepts (entry : Admitted)
    (custody : Custody) (epoch : Epoch) (old new : Nat) (now : Int)
    (changed : old ≠ new) :
    ¬ acceptsAtHead entry custody epoch (some old) new now := by
  exact fun h => pending_publication_refuses old new changed h.1

theorem revocation_after_delivery_never_accepts (entry : Admitted)
    (custody : Custody) (epoch : Epoch) (old new : Nat) (now : Int)
    (changed : new ≠ old) :
    ¬ acceptsAtHead entry custody epoch (observe (some old) (some old) new false) new now := by
  simp [acceptsAtHead, authority_touch_invalidates old new changed]

theorem ordinary_successor_preserves_admission (entry : Admitted)
    (old new : Nat) (now : Int) (changed : new ≠ old)
    (current : accepts entry entry.custody entry.epoch now) :
    acceptsAtHead entry entry.custody entry.epoch (observe (some old) (some old) new true) new now := by
  simp [acceptsAtHead, observe, changed, current]

def admissionWindow (boundary : Option Int) (observedAt now : Int) : Prop :=
  match boundary with
  | none => False
  | some limit => observedAt ≤ now ∧ now < limit

theorem opaque_calendar_requires_fresh_admission (observedAt now : Int) :
    ¬ admissionWindow none observedAt now := by
  simp [admissionWindow]

theorem emitted_calendar_boundary_is_exclusive (observedAt limit : Int) :
    ¬ admissionWindow (some limit) observedAt limit := by
  exact fun h => Int.lt_irrefl _ h.2

theorem calendar_vectors :
    admissionWindow (some 100) 90 99 ∧
    ¬ admissionWindow (some 100) 90 100 ∧
    ¬ admissionWindow none 90 99 := by
  simp [admissionWindow]

def sample : Admitted where
  custody := ⟨1, 4, 7⟩
  epoch := ⟨11, 13⟩
  posture := .standing
  observedAt := 99
  validUntil := 100

theorem decision_vectors :
    accepts sample sample.custody sample.epoch 99 ∧
    ¬ accepts sample sample.custody sample.epoch 100 ∧
    ¬ accepts sample sample.custody (branchCommit sample.epoch) 99 ∧
    ¬ accepts sample sample.custody (globalCommit sample.epoch) 99 ∧
    ¬ accepts sample { sample.custody with branch := 5 } sample.epoch 99 ∧
    ¬ accepts { sample with posture := .recordScoped } sample.custody sample.epoch 99 ∧
    ¬ accepts { sample with posture := .emergency } sample.custody sample.epoch 99 := by
  decide

end AdmissionEpoch

namespace AttemptScratch

def retainCeiling : Nat := 128 * 1024

structure Buffer where
  elements : Nat
  capacityBytes : Nat
  deriving DecidableEq

inductive Exit where
  | success | refusal | unwinding

def release (buffer : Buffer) (_exit : Exit) : Buffer :=
  ⟨0, if buffer.capacityBytes ≤ retainCeiling then buffer.capacityBytes else 0⟩

theorem next_attempt_starts_empty (buffer : Buffer) (exit : Exit) :
    (release buffer exit).elements = 0 := rfl

theorem retention_is_bounded (buffer : Buffer) (exit : Exit) :
    (release buffer exit).capacityBytes ≤ retainCeiling := by
  simp only [release]
  split
  · assumption
  · exact Nat.zero_le _

theorem excess_capacity_is_discarded (buffer : Buffer) (exit : Exit)
    (excess : retainCeiling < buffer.capacityBytes) :
    (release buffer exit).capacityBytes = 0 := by
  simp [release, Nat.not_le.mpr excess]

theorem release_vectors :
    release ⟨8, 131072⟩ .success = ⟨0, 131072⟩ ∧
    release ⟨8, 131072⟩ .refusal = ⟨0, 131072⟩ ∧
    release ⟨8, 131073⟩ .unwinding = ⟨0, 0⟩ := by
  decide

end AttemptScratch

end WarmSessionPrep
