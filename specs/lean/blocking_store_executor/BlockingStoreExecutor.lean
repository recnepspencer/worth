/-
Store's blocking physical executor: one fair permit gate in place of the
embedded Signal readiness thread and fail-fast scheduler turns.

Mirrors (worth-store `physical_runtime/executor/`)
  permit_gate.rs
      `GateState::{background_owed, has_free_permit, admits, grant}`
                                          -> `owed`, `free`, `admits`, `grant`
      `IoPermitGate::acquire` (refusal before effects; queue, wait, grant)
                                          -> `acquire`
      `IoPermitGate::acquire_settlement_priority`
                                          -> `settle`
      `IoPermitGate::{enter_maintenance, leave_maintenance}`
                                          -> `enter`, `leave`
  maintenance_scope.rs
      `MaintenanceScope::enter` (fenced by the gate) and its `Drop`
                                          -> `enter`, `leave`

Work reaches media through one of two doors. `AdmissibleWork` may be refused,
but only before effects: by cancellation, an expired deadline or shutdown.
`CommittedSettlement` is minted once a commit point is crossed and is never
refused or queued, whatever the gate's capacity, fairness or shutdown state.
Between waiting lanes the gate is fair: once a background caller waits behind
three consecutive foreground grants, no fourth foreground grant precedes it.
Maintenance scopes are counted by the gate, so a quiescent gate has no open
scope and shutdown fences new ones.

  * `admissible_refusal_is_pre_effect`, `refusal_grants_nothing`: refusing
    admissible work names cancellation, deadline or shutdown and leaves every
    grant counter unchanged;
  * `settlement_never_refused`, `settlement_ignores_shutdown_and_saturation`:
    committed settlement is granted in every gate state;
  * `foreground_turns_bounded`, `owed_background_is_admitted`: a waiting
    background caller sees at most three foreground grants before its own,
    and once owed it is the caller the gate admits;
  * `mutant_unfair_gate_is_caught`: a gate that never owes background lets
    a fourth foreground grant overtake it;
  * `maintenance_count_conserved`, `shutdown_fences_maintenance`,
    `quiescent_after_every_scope_closes`: the open-scope count is exactly
    entered minus closed, shutdown refuses new scopes, and a run whose scopes
    all close leaves none open.
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/executor/permit_gate.rs:100-143 sha256:7474f39b7f60708cfccb3581fd457396825a15ae0ecc8dc09aada1d713ed733a
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/executor/permit_gate.rs:157-219 sha256:187648622133a1ef1150485df23eead9cc563179a30075edbca3d458e9c0a527
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/executor/permit_gate.rs:253-267 sha256:91e2b114b912a4199eb108f4c6868e7ec014a8b44e80c37250f3d1e78ca98487
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/executor/maintenance_scope.rs:77-93 sha256:5d722a3cc8bb5ae5bea35b8bcabd436c5f0628e938899cb8aa99a38a09b8538c
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/executor/maintenance_scope.rs:150-154 sha256:d25243d130ce2105cfad799431fff9070ba9eb07df29b1ab12e55745887d3e95

namespace BlockingStoreExecutor

/-! ## Gate state -/

/-- Foreground grants a waiting background caller tolerates before it is owed. -/
def turns : Nat := 3

structure Limits where
  total : Nat
  background : Nat

structure Gate where
  activeFg : Nat
  activeBg : Nat
  settlements : Nat
  waitingFg : Nat
  waitingBg : Nat
  fgSinceBg : Nat
  maintenance : Nat
  shuttingDown : Bool
  fgGrants : Nat
  bgGrants : Nat
  settlementGrants : Nat

def owed (l : Limits) (g : Gate) : Prop :=
  g.waitingBg > 0 ∧ g.fgSinceBg ≥ turns ∧ g.activeBg < l.background

def free (l : Limits) (g : Gate) : Prop :=
  g.activeFg + g.activeBg < l.total

def admits (l : Limits) (g : Gate) : Bool → Prop
  | true => free l g ∧ ¬ owed l g
  | false => free l g ∧ g.activeBg < l.background ∧ (g.waitingFg = 0 ∨ g.fgSinceBg ≥ turns)

instance (l : Limits) (g : Gate) (f : Bool) : Decidable (admits l g f) := by
  cases f <;> unfold admits owed free <;> infer_instance

/-- `GateState::grant`, after the caller left its queue. -/
def grant (g : Gate) (foreground : Bool) : Gate :=
  if foreground then
    { g with activeFg := g.activeFg + 1, fgGrants := g.fgGrants + 1,
             fgSinceBg := if g.waitingBg > 0 then g.fgSinceBg + 1 else g.fgSinceBg }
  else
    { g with activeBg := g.activeBg + 1, bgGrants := g.bgGrants + 1, fgSinceBg := 0 }

/-! ## The two doors -/

/-- What admissible work observes at one safe point before effects. -/
structure Observed where
  cancelled : Bool
  deadlineElapsed : Bool

inductive Refusal | cancelled | deadlineExpired | shuttingDown
  deriving DecidableEq, Repr

inductive Admission | granted | waiting | refused (r : Refusal)
  deriving DecidableEq, Repr

/-- One evaluation of the `acquire` loop for a caller already queued. -/
def acquireStep (l : Limits) (g : Gate) (o : Observed) (foreground : Bool) : Admission × Gate :=
  if g.shuttingDown then (.refused .shuttingDown, g)
  else if o.cancelled then (.refused .cancelled, g)
  else if o.deadlineElapsed then (.refused .deadlineExpired, g)
  else if admits l g foreground then (.granted, grant g foreground)
  else (.waiting, g)

/-- `acquire_settlement_priority`: no queue, no capacity or shutdown test. -/
def settle (g : Gate) : Admission × Gate :=
  (.granted, { g with settlements := g.settlements + 1,
                      settlementGrants := g.settlementGrants + 1 })

theorem admissible_refusal_is_pre_effect (l : Limits) (g : Gate) (o : Observed) (f : Bool)
    (r : Refusal) (h : (acquireStep l g o f).1 = .refused r) :
    (r = .shuttingDown ∧ g.shuttingDown = true) ∨ (r = .cancelled ∧ o.cancelled = true) ∨
      (r = .deadlineExpired ∧ o.deadlineElapsed = true) := by
  unfold acquireStep at h
  by_cases hs : g.shuttingDown <;> by_cases hc : o.cancelled <;>
    by_cases hd : o.deadlineElapsed <;> by_cases ha : admits l g f <;> simp_all

theorem refusal_grants_nothing (l : Limits) (g : Gate) (o : Observed) (f : Bool) (r : Refusal)
    (h : (acquireStep l g o f).1 = .refused r) : (acquireStep l g o f).2 = g := by
  unfold acquireStep at *
  by_cases hs : g.shuttingDown <;> by_cases hc : o.cancelled <;>
    by_cases hd : o.deadlineElapsed <;> by_cases ha : admits l g f <;> simp_all

theorem settlement_never_refused (g : Gate) : (settle g).1 = .granted := rfl

theorem settlement_ignores_shutdown_and_saturation (l : Limits) (g : Gate)
    (_hs : g.shuttingDown = true) (_hfull : ¬ free l g) :
    (settle g).1 = .granted ∧ (settle g).2.settlementGrants = g.settlementGrants + 1 :=
  ⟨rfl, rfl⟩

/-! ## Bounded fairness between waiting lanes -/

/-- `n` consecutive foreground grants, each admitted at its turn, while a
background caller keeps waiting and background capacity stays free. -/
def fgRun (l : Limits) : Nat → Gate → Prop
  | 0, _ => True
  | n + 1, g => admits l g true ∧ fgRun l n (grant g true)

theorem grant_fg_keeps_waiter (g : Gate) :
    (grant g true).waitingBg = g.waitingBg ∧ (grant g true).activeBg = g.activeBg := by
  simp [grant]

theorem fgRun_bound (l : Limits) :
    ∀ n (g : Gate), g.waitingBg > 0 → g.activeBg < l.background →
      fgRun l n g → g.fgSinceBg + n ≤ turns ∨ n = 0
  | 0, _, _, _, _ => Or.inr rfl
  | n + 1, g, hw, hb, ⟨hadm, hrest⟩ => by
    have hnot : ¬ owed l g := hadm.2
    have hlt : g.fgSinceBg < turns := by
      unfold owed at hnot; omega
    have hw' : (grant g true).waitingBg > 0 := by simp [grant]; omega
    have hb' : (grant g true).activeBg < l.background := by simp [grant]; omega
    have hsince : (grant g true).fgSinceBg = g.fgSinceBg + 1 := by
      simp only [grant, ite_true]; simp [hw]
    rcases fgRun_bound l n (grant g true) hw' hb' hrest with h | h
    · left; omega
    · left; subst h; omega

/-- A waiting background caller sees at most three foreground grants. -/
theorem foreground_turns_bounded (l : Limits) (g : Gate) (n : Nat)
    (hw : g.waitingBg > 0) (hb : g.activeBg < l.background) (hrun : fgRun l n g) :
    n ≤ turns := by
  rcases fgRun_bound l n g hw hb hrun with h | h <;> omega

/-- Once owed, foreground is not admitted and background is, given a permit. -/
theorem owed_background_is_admitted (l : Limits) (g : Gate) (h : owed l g) (hf : free l g) :
    ¬ admits l g true ∧ admits l g false := by
  unfold owed at h
  refine ⟨fun ha => ha.2 (by unfold owed; omega), ⟨hf, ?_, ?_⟩⟩ <;> omega

/-- The mutant gate admits foreground whenever a permit is free. -/
def mutantAdmits (l : Limits) (g : Gate) : Prop := free l g

def mutantRun (l : Limits) : Nat → Gate → Prop
  | 0, _ => True
  | n + 1, g => mutantAdmits l g ∧ mutantRun l n (grant g true)

/-- A waiting background caller, one permit always free again: the mutant
lets four foreground grants pass, which the real gate forbids. -/
def vectorGate : Gate :=
  { activeFg := 0, activeBg := 0, settlements := 0, waitingFg := 4, waitingBg := 1,
    fgSinceBg := 0, maintenance := 0, shuttingDown := false, fgGrants := 0,
    bgGrants := 0, settlementGrants := 0 }

def vectorLimits : Limits := { total := 8, background := 1 }

theorem mutant_unfair_gate_is_caught :
    mutantRun vectorLimits 4 vectorGate ∧ ¬ fgRun vectorLimits 4 vectorGate := by
  refine ⟨by simp [mutantRun, mutantAdmits, free, grant, vectorGate, vectorLimits], ?_⟩
  intro h
  have := foreground_turns_bounded vectorLimits vectorGate 4
    (by simp [vectorGate]) (by simp [vectorGate, vectorLimits]) h
  simp [turns] at this

/-! ## Maintenance scope lifecycle -/

inductive Step | enter | leave | shutdown

/-- Applies one step; `leave` closes a scope that a successful `enter` opened. -/
def stepM : Gate → Step → Gate × Bool
  | g, .enter => if g.shuttingDown then (g, false)
                 else ({ g with maintenance := g.maintenance + 1 }, true)
  | g, .leave => ({ g with maintenance := g.maintenance - 1 }, true)
  | g, .shutdown => ({ g with shuttingDown := true }, true)

/-- The gate after a trace. -/
def finalM : Gate → List Step → Gate
  | g, [] => g
  | g, s :: rest => finalM (stepM g s).1 rest

/-- Scopes a trace opened: successful `enter` steps. -/
def entered : Gate → List Step → Nat
  | _, [] => 0
  | g, s :: rest =>
    (match s with
      | .enter => if (stepM g s).2 then 1 else 0
      | _ => 0) + entered (stepM g s).1 rest

/-- Scopes a trace closed: `leave` steps. -/
def closed : List Step → Nat
  | [] => 0
  | .leave :: rest => closed rest + 1
  | _ :: rest => closed rest

/-- Every `leave` closes an open scope. -/
def bracketed : Gate → List Step → Prop
  | _, [] => True
  | g, s :: rest =>
    (match s with
      | .leave => g.maintenance > 0
      | _ => True) ∧ bracketed (stepM g s).1 rest

theorem maintenance_count_conserved :
    ∀ (trace : List Step) (g : Gate), bracketed g trace →
      (finalM g trace).maintenance + closed trace = g.maintenance + entered g trace
  | [], g, _ => by simp [finalM, closed, entered]
  | .enter :: rest, g, h => by
    have ih := maintenance_count_conserved rest (stepM g .enter).1 h.2
    by_cases hs : g.shuttingDown
    · simp [finalM, closed, entered, stepM, hs] at ih ⊢; omega
    · simp [finalM, closed, entered, stepM, hs] at ih ⊢; omega
  | .leave :: rest, g, h => by
    have hpos : g.maintenance > 0 := h.1
    have ih := maintenance_count_conserved rest (stepM g .leave).1 h.2
    simp [finalM, closed, entered, stepM] at ih ⊢; omega
  | .shutdown :: rest, g, h => by
    have ih := maintenance_count_conserved rest (stepM g .shutdown).1 h.2
    simp [finalM, closed, entered, stepM] at ih ⊢; omega

theorem shutdown_fences_maintenance (g : Gate) (h : g.shuttingDown = true) :
    stepM g .enter = (g, false) := by
  simp [stepM, h]

/-- A run from no open scope whose scopes all close leaves none open. -/
theorem quiescent_after_every_scope_closes (trace : List Step) (g : Gate)
    (h0 : g.maintenance = 0) (hb : bracketed g trace)
    (hclosed : closed trace = entered g trace) :
    (finalM g trace).maintenance = 0 := by
  have := maintenance_count_conserved trace g hb
  omega

end BlockingStoreExecutor
