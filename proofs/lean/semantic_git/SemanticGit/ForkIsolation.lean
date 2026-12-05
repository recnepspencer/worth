/-!
# No effect leaves a fork (`ForkIsolation`)

proof-mirror: crates/worth-foundational/src/durability/environment_fork/isolation.rs:9-14 sha256:244b3a9a666764a2681f20e2589d28a69c573e5d3bc6c8bfa18b9e78b657d88e
proof-mirror: crates/worth-foundational/src/durability/environment_fork/isolation.rs:18-26 sha256:f287c5957ddfc0d3c6ed9d11c5055da2c429eee8fd0ec273a25516260dd1b2a9
proof-mirror: crates/worth-foundational/src/durability/environment_fork/isolation.rs:37-43 sha256:37502deda2a271591c931237bbb64f6c15a06d9febd898a90e48062ce0417260
proof-mirror: crates/worth-foundational/src/durability/environment_fork/isolation.rs:47-50 sha256:cf4b2fe085cd70de3a99057248ac926311905a0df122cc7b83438a1073eeb8d5
proof-mirror: crates/worth-foundational/src/durability/environment_fork/isolation.rs:53-58 sha256:2b135ee0bcc2bc385373f4a3b4f1c250d0142d1b01db2179e917b075bd9fefd4
proof-mirror: crates/worth-foundational/src/durability/environment_fork/isolation.rs:61-66 sha256:62de6ebd9b6fbb46bb9072c88effe95cad54e22d89e283767d889ec87a6c8e74
proof-mirror: crates/worth-foundational/src/durability/environment_fork/isolation.rs:78-94 sha256:f83d30c026ab7a52172b3df3a587f296b32f74b34eb5463db58cff899061b80c
proof-mirror: crates/worth-foundational/src/durability/environment_fork/isolation.rs:98-118 sha256:33b2d1a8b20285048a0ef5d805cf195d9c5e3bf01843d08b18757846f697cf16
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/provider_execution/external_dispatch/environment/coordination.rs:11-24 sha256:7fa7d3cc7d5f11bf2059547da0b4dddb52e4e7f0e0e2f5f1c9235b3fdd474566
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/provider_execution/external_dispatch/environment/coordination.rs:28-42 sha256:5e7beef0784fb976afcf307b1eb851e651cccab09f67b87150a88cf9b8ff7ed0

Models `EnvironmentIsolation::decide` and `admits_under`
(`crates/worth-foundational/src/durability/environment_fork/isolation.rs`) and
the door every external contact passes
(`worth-query-execution-query`, `external_dispatch/environment.rs`).

An environment is production or one fork of it. Its isolation is recorded when
it is declared and never changes, so a Home is a function from environments to
isolations, and reopening one is the identity on it. A run is any list of
committed effects and requests to send one, in any order and from any
environment, with reopenings between them.

* `dispatch_iff`: an effect is sent exactly by the environment that committed
  it, when that environment sends effects at all.
* `inherited_is_quarantined`: no environment sends an effect another committed,
  whatever either one's posture.
* `contained_run_contacts_nothing`: no run sends any effect of an environment
  that captures or blocks them, across every reopening.
* `contacts_ignore_other_environments`: what one environment sends does not
  depend on what any other environment does.
* `captured_effects_are_kept`: every effect a contained environment committed is
  still among its committed effects after the run.
* `contained_descendants`: every descendant of an environment that sends nothing
  sends nothing, and every descendant of a sandbox is a sandbox.
* `containment_is_reachable`: the hypotheses are met and can fail.
-/
namespace SemanticGit.ForkIsolation

/-- Rust `EnvironmentPosture`. -/
inductive Posture where
  | sandboxed
  | live
deriving DecidableEq, Repr

/-- Rust `OutboundPosture`. -/
inductive Outbound where
  | captured
  | blocked
  | liveOutboundOverride
deriving DecidableEq, Repr

/-- Rust `OutboundDecision`. -/
inductive Decision where
  | dispatch
  | capture
  | block
  | quarantine
deriving DecidableEq, Repr

/-- Rust `EnvironmentIsolation`; production has none. -/
structure Isolation where
  posture : Posture
  outbound : Outbound
deriving DecidableEq, Repr

/-- Rust `EnvironmentIsolation::decide`. -/
def decide {Environment : Type} [DecidableEq Environment]
    (acting owner : Environment) (isolation : Option Isolation) : Decision :=
  if acting = owner then
    match isolation with
    | none => .dispatch
    | some isolation =>
      match isolation.outbound with
      | .captured => .capture
      | .blocked => .block
      | .liveOutboundOverride => .dispatch
  else .quarantine

/-- Rust `EnvironmentIsolation::admits_under`. -/
def admitsUnder (child : Isolation) (parent : Option Isolation) : Bool :=
  match parent with
  | none => true
  | some parent =>
    (match parent.posture, child.posture with
      | .live, _ => true
      | .sandboxed, .sandboxed => true
      | .sandboxed, .live => false) &&
    (match parent.outbound, child.outbound with
      | .liveOutboundOverride, _ => true
      | _, .liveOutboundOverride => false
      | _, _ => true)

/-- The environment sends effects at all. -/
def Sends (isolation : Option Isolation) : Prop :=
  ∀ i, isolation = some i → i.outbound = .liveOutboundOverride

instance (isolation : Option Isolation) : Decidable (Sends isolation) :=
  match isolation with
  | none => .isTrue (by intro i h; cases h)
  | some i =>
    if h : i.outbound = .liveOutboundOverride then
      .isTrue (by intro j hj; cases hj; exact h)
    else .isFalse (fun s => h (s i rfl))

section Door
variable {Environment : Type} [DecidableEq Environment]

/-- An effect is sent exactly by the environment that committed it, when that
environment sends effects at all. -/
theorem dispatch_iff (acting owner : Environment) (isolation : Option Isolation) :
    decide acting owner isolation = .dispatch ↔ acting = owner ∧ Sends isolation := by
  unfold decide Sends
  by_cases h : acting = owner
  · simp only [h, ite_true, true_and]
    cases isolation with
    | none => simp
    | some i => cases hout : i.outbound <;> simp [hout]
  · simp [h]

/-- No environment sends an effect another committed. -/
theorem inherited_is_quarantined {acting owner : Environment} (h : acting ≠ owner)
    (isolation : Option Isolation) : decide acting owner isolation = .quarantine := by
  simp [decide, h]

/-- A dispatch refusal releases the reservation only for a locally contained effect. -/
def releasesReservation : Decision → Bool
  | .capture | .block => true
  | .dispatch | .quarantine => false

theorem quarantine_preserves_reservation {acting owner : Environment} (h : acting ≠ owner)
    (isolation : Option Isolation) :
    releasesReservation (decide acting owner isolation) = false := by
  rw [inherited_is_quarantined h isolation]
  rfl

/-- What a Home's doors see: an effect committed, an effect some environment
asks to send, or the Home reopened. -/
inductive Event (Environment : Type) where
  | commit (owner : Environment) (effect : Nat)
  | ask (acting owner : Environment) (effect : Nat)
  | reopen
deriving DecidableEq, Repr

/-- What a Home has recorded, and the effects its providers received. -/
structure Home (Environment : Type) where
  committed : List (Environment × Nat)
  contacts : List (Environment × Nat)

/-- Reopening rebuilds the recorded effects and the same isolations. A door
contacts a provider for a committed effect `decide` dispatches. -/
def step (isolations : Environment → Option Isolation) (home : Home Environment) :
    Event Environment → Home Environment
  | .commit owner effect => { home with committed := home.committed ++ [(owner, effect)] }
  | .ask acting owner effect =>
    if (owner, effect) ∈ home.committed ∧ decide acting owner (isolations owner) = .dispatch then
      { home with contacts := home.contacts ++ [(owner, effect)] }
    else home
  | .reopen => home

/-- The run of every event, in order. -/
def run (isolations : Environment → Option Isolation) (home : Home Environment)
    (events : List (Event Environment)) : Home Environment :=
  events.foldl (step isolations) home

/-- The effects of `owner` a provider received. -/
def contactsOf (owner : Environment) (home : Home Environment) : List Nat :=
  (home.contacts.filter (·.1 = owner)).map (·.2)

/-- A step sends nothing of an environment that sends nothing. -/
theorem step_contacts_nothing {isolations : Environment → Option Isolation}
    {owner : Environment} (contained : ¬ Sends (isolations owner))
    (home : Home Environment) (event : Event Environment) :
    contactsOf owner (step isolations home event) = contactsOf owner home := by
  cases event with
  | commit _ _ => rfl
  | reopen => rfl
  | ask acting other effect =>
    simp only [step]
    split
    · rename_i sent
      have sends := ((dispatch_iff acting other (isolations other)).mp sent.2).2
      have different : other ≠ owner := fun same => contained (same ▸ sends)
      simp [contactsOf, List.filter_append, different]
    · rfl

/-- No run sends any effect of an environment that captures or blocks them,
across every reopening. -/
theorem contained_run_contacts_nothing {isolations : Environment → Option Isolation}
    {owner : Environment} (contained : ¬ Sends (isolations owner))
    (home : Home Environment) (events : List (Event Environment)) :
    contactsOf owner (run isolations home events) = contactsOf owner home := by
  unfold run
  induction events generalizing home with
  | nil => rfl
  | cons event rest ih =>
    rw [List.foldl_cons, ih, step_contacts_nothing contained]

/-- The events whose effect `owner` committed. -/
def ownedBy (owner : Environment) : Event Environment → Bool
  | .commit other _ => other = owner
  | .ask _ other _ => other = owner
  | .reopen => true

/-- The effects of `owner` recorded as committed. -/
def committedOf (owner : Environment) (home : Home Environment) : List Nat :=
  (home.committed.filter (·.1 = owner)).map (·.2)

theorem mem_committedOf {owner : Environment} {effect : Nat} {home : Home Environment} :
    effect ∈ committedOf owner home ↔ (owner, effect) ∈ home.committed := by
  constructor
  · intro h
    simp only [committedOf, List.mem_map, List.mem_filter, decide_eq_true_eq] at h
    obtain ⟨⟨other, found⟩, ⟨mem, same⟩, eq⟩ := h
    simp only at same eq
    subst same; subst eq
    exact mem
  · intro h
    simp only [committedOf, List.mem_map, List.mem_filter, decide_eq_true_eq]
    exact ⟨(owner, effect), ⟨h, rfl⟩, rfl⟩

/-- An event of another environment changes nothing `owner` committed or sent. -/
theorem step_of_other (isolations : Environment → Option Isolation) {owner : Environment}
    {event : Event Environment} (other : ownedBy owner event = false)
    (home : Home Environment) :
    contactsOf owner (step isolations home event) = contactsOf owner home ∧
      committedOf owner (step isolations home event) = committedOf owner home := by
  cases event with
  | reopen => simp [ownedBy] at other
  | commit who effect =>
    have different : who ≠ owner := by simpa [ownedBy] using other
    exact ⟨rfl, by simp [step, committedOf, List.filter_append, different]⟩
  | ask acting who effect =>
    have different : who ≠ owner := by simpa [ownedBy] using other
    simp only [step]
    split
    · exact ⟨by simp [contactsOf, List.filter_append, different], rfl⟩
    · exact ⟨rfl, rfl⟩

/-- Homes that agree on `owner` still agree after one of its events. -/
theorem step_of_owner (isolations : Environment → Option Isolation) {owner : Environment}
    {event : Event Environment} (own : ownedBy owner event = true) {a b : Home Environment}
    (contacts : contactsOf owner a = contactsOf owner b)
    (committed : committedOf owner a = committedOf owner b) :
    contactsOf owner (step isolations a event) = contactsOf owner (step isolations b event) ∧
      committedOf owner (step isolations a event) =
        committedOf owner (step isolations b event) := by
  cases event with
  | reopen => exact ⟨contacts, committed⟩
  | commit who effect =>
    refine ⟨contacts, ?_⟩
    simp only [committedOf] at committed
    simp [step, committedOf, List.filter_append, committed]
  | ask acting who effect =>
    have same : who = owner := by simpa [ownedBy] using own
    subst same
    have known : (who, effect) ∈ a.committed ↔ (who, effect) ∈ b.committed := by
      rw [← mem_committedOf, ← mem_committedOf, committed]
    by_cases sent :
        (who, effect) ∈ a.committed ∧ decide acting who (isolations who) = .dispatch
    · have sentB := And.intro (known.mp sent.1) sent.2
      simp only [contactsOf] at contacts
      simp only [step, ite_eq_left sent, ite_eq_left sentB]
      exact ⟨by simp [contactsOf, List.filter_append, contacts], committed⟩
    · have sentB : ¬ ((who, effect) ∈ b.committed ∧
          decide acting who (isolations who) = .dispatch) :=
        fun both => sent ⟨known.mpr both.1, both.2⟩
      simp only [step, ite_eq_right sent, ite_eq_right sentB]
      exact ⟨contacts, committed⟩

theorem runs_agree (isolations : Environment → Option Isolation) (owner : Environment)
    (events : List (Event Environment)) {a b : Home Environment}
    (contacts : contactsOf owner a = contactsOf owner b)
    (committed : committedOf owner a = committedOf owner b) :
    contactsOf owner (run isolations a events) =
        contactsOf owner (run isolations b (events.filter (ownedBy owner))) ∧
      committedOf owner (run isolations a events) =
        committedOf owner (run isolations b (events.filter (ownedBy owner))) := by
  induction events generalizing a b with
  | nil => exact ⟨contacts, committed⟩
  | cons event rest ih =>
    cases own : ownedBy owner event with
    | true =>
      have agree := step_of_owner isolations own contacts committed
      rw [List.filter_cons_of_pos own]
      exact ih agree.1 agree.2
    | false =>
      have unchanged := step_of_other isolations own a
      rw [List.filter_cons_of_neg (by simp [own])]
      exact ih (unchanged.1.trans contacts) (unchanged.2.trans committed)

/-- What one environment sends and commits does not depend on what any other
environment does. -/
theorem contacts_ignore_other_environments (isolations : Environment → Option Isolation)
    (owner : Environment) (home : Home Environment) (events : List (Event Environment)) :
    contactsOf owner (run isolations home events) =
        contactsOf owner (run isolations home (events.filter (ownedBy owner))) ∧
      committedOf owner (run isolations home events) =
        committedOf owner (run isolations home (events.filter (ownedBy owner))) :=
  runs_agree isolations owner events rfl rfl

/-- Every committed effect stays committed, sent or not. -/
theorem captured_effects_are_kept (isolations : Environment → Option Isolation)
    (home : Home Environment) (events : List (Event Environment))
    {effect : Environment × Nat} (kept : effect ∈ home.committed) :
    effect ∈ (run isolations home events).committed := by
  unfold run
  induction events generalizing home with
  | nil => exact kept
  | cons event rest ih =>
    refine ih (step isolations home event) ?_
    cases event with
    | reopen => exact kept
    | commit owner effect => exact List.mem_append_left _ kept
    | ask acting owner effect =>
      simp only [step]
      split <;> exact kept

end Door

/-- A chain of forks, each admitted under the one before it. -/
inductive Descends : Isolation → Isolation → Prop where
  | here (i : Isolation) : Descends i i
  | fork {ancestor parent child : Isolation} (up : Descends ancestor parent)
      (admitted : admitsUnder child (some parent) = true) : Descends ancestor child

theorem admitted_posture {child parent : Isolation}
    (admitted : admitsUnder child (some parent) = true)
    (sandbox : parent.posture = .sandboxed) : child.posture = .sandboxed := by
  cases hp : child.posture with
  | sandboxed => rfl
  | live => simp [admitsUnder, sandbox, hp] at admitted

theorem admitted_outbound {child parent : Isolation}
    (admitted : admitsUnder child (some parent) = true)
    (contained : parent.outbound ≠ .liveOutboundOverride) :
    child.outbound ≠ .liveOutboundOverride := by
  intro sends
  cases hp : parent.outbound <;> simp_all [admitsUnder]

/-- Every descendant of an environment that sends nothing sends nothing, and
every descendant of a sandbox is a sandbox. -/
theorem contained_descendants {ancestor descendant : Isolation}
    (chain : Descends ancestor descendant) :
    (ancestor.posture = .sandboxed → descendant.posture = .sandboxed) ∧
      (¬ Sends (some ancestor) → ¬ Sends (some descendant)) := by
  induction chain with
  | here => exact ⟨id, id⟩
  | fork _ admitted ih =>
    refine ⟨fun sandbox => admitted_posture admitted (ih.1 sandbox), fun contained sends => ?_⟩
    refine admitted_outbound admitted ?_ (sends _ rfl)
    intro parentSends
    exact ih.2 contained (by intro i h; cases h; exact parentSends)

/-- The hypotheses are met and can fail: a sandbox that captures is contained,
and one with the override sends. -/
theorem containment_is_reachable :
    ¬ Sends (some ⟨.sandboxed, .captured⟩) ∧ Sends (some ⟨.sandboxed, .liveOutboundOverride⟩) ∧
      Sends none ∧ admitsUnder ⟨.live, .liveOutboundOverride⟩ (some ⟨.sandboxed, .captured⟩) = false :=
  by decide

end SemanticGit.ForkIsolation
