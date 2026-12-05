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
-/

-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/auto_key.rs:120-142 sha256:6bc1ce893d2fe8123592c8b07e938d58d374e73a1ade7e4d5b3b18267505974e
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/product_operation/context.rs:247-297 sha256:144d686d6b2b8e48da555c6d280b972f67c8a3d6e5669cc822353739456d002e
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/context.rs:220-230 sha256:172675dede7ca3c6ec54782b42c500f925a463c128aeaf20bbe6ba71744aa604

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

end WarmSessionPrep
