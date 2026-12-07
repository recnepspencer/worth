/-!
# No effect leaves a fork (`ForkIsolation`)

proof-mirror: crates/worth-foundational/src/durability/environment_fork/isolation.rs:9-14 sha256:244b3a9a666764a2681f20e2589d28a69c573e5d3bc6c8bfa18b9e78b657d88e
proof-mirror: crates/worth-foundational/src/durability/environment_fork/isolation.rs:18-29 sha256:3c6655158539afed16681655ae8f77f374989000ffaa16dd2415c9c471855b3b
proof-mirror: crates/worth-foundational/src/durability/environment_fork/isolation.rs:40-48 sha256:75fea221da897eba9bf9df993887c41a4043773807441e759634e309a56a41dd
proof-mirror: crates/worth-foundational/src/durability/environment_fork/isolation.rs:52-55 sha256:cf4b2fe085cd70de3a99057248ac926311905a0df122cc7b83438a1073eeb8d5
proof-mirror: crates/worth-foundational/src/durability/environment_fork/isolation.rs:58-63 sha256:2b135ee0bcc2bc385373f4a3b4f1c250d0142d1b01db2179e917b075bd9fefd4
proof-mirror: crates/worth-foundational/src/durability/environment_fork/isolation.rs:66-71 sha256:62de6ebd9b6fbb46bb9072c88effe95cad54e22d89e283767d889ec87a6c8e74
proof-mirror: crates/worth-foundational/src/durability/environment_fork/isolation.rs:82-87 sha256:9ff7a953885f366bc824523931482c722c764655f27cb344dec1851513de6c0d
proof-mirror: crates/worth-foundational/src/durability/environment_fork/isolation.rs:92-111 sha256:38cbfb7051173b82b3babc4e72e2476a7df70b10cf265d9cae3c55835c5cb4b6
proof-mirror: crates/worth-foundational/src/durability/environment_fork/isolation.rs:117-139 sha256:d3afdf2910ab689e4e2215fc702d2912da35480245271ad975a7d02c74f1bbe1
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/provider_execution/external_dispatch/environment.rs:16-27 sha256:de6608ccfc64ca50cf73f85adb4e19c94f6f94d33a7f40a6c4403b3b50ccd2f7
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/provider_execution/external_dispatch/environment.rs:31-50 sha256:3877f1b2c02936c6479772f10e5af90502b142bd8cdad3d643ea47d9db88c178
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/provider_execution/external_dispatch/environment.rs:54-84 sha256:9831930f2d154b618bef9e1c7c98dc1401f7f1d9a2a36e7829d1636756532cb9

Models `EnvironmentIsolation::decide` and `admits_under`
(`crates/worth-foundational/src/durability/environment_fork/isolation.rs`) and
the door every external contact passes
(`worth-query-execution-query`, `external_dispatch/environment.rs`).

An environment is production or one fork of it. Its isolation and, for a
scoped fork, the classes its scope admits are recorded when it is declared and
never change, so a Home is a function from environments to isolations and from
environments and effects to admission, and reopening one is the identity on
both. The model covers the immutable scope. Live authority can further refuse a
contact while preserving reservations for effects that could have been sent. A run is
any list of committed effects and requests to send one, in any order and from
any environment, with reopenings between them.

* `dispatch_iff`: an effect is sent exactly by the environment that committed
  it, when that environment sends effects of its class at all.
* `inherited_is_quarantined`: no environment sends an effect another committed,
  whatever either one's posture or scope.
* `unadmitted_class_is_held`: a scoped environment holds every effect whose
  class it does not admit, and releases only its own reservation for it.
* `contained_run_contacts_nothing`: no run sends any effect of an environment
  that sends none of its effects, across every reopening.
* `scoped_run_contacts_only_admitted`: every effect a run sends for a scoped
  environment is of a class it admits.
* `contacts_ignore_other_environments`: what one environment sends does not
  depend on what any other environment does.
* `captured_effects_are_kept`: every effect a contained environment committed is
  still among its committed effects after the run.
* `contained_descendants`: every descendant of an environment that can send
  nothing can send nothing, and every descendant of a sandbox is a sandbox.
* `scoped_children_send_nothing`: a fork of a scoped environment sends nothing.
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
  | scoped
deriving DecidableEq, Repr

/-- Rust `OutboundDecision`. -/
inductive Decision where
  | dispatch
  | capture
  | block
  | quarantine
  | quarantinedByForkPolicy
deriving DecidableEq, Repr

/-- Rust `EnvironmentIsolation`; production has none. -/
structure Isolation where
  posture : Posture
  outbound : Outbound
deriving DecidableEq, Repr

/-- Rust `EnvironmentIsolation::decide`. `admitted` is whether the owner's
scope admits the effect's class; only a scoped owner reads it. -/
def decide {Environment : Type} [DecidableEq Environment]
    (acting owner : Environment) (isolation : Option Isolation) (admitted : Bool) :
    Decision :=
  if acting = owner then
    match isolation with
    | none => .dispatch
    | some isolation =>
      match isolation.outbound with
      | .captured => .capture
      | .blocked => .block
      | .liveOutboundOverride => .dispatch
      | .scoped => if admitted then .dispatch else .quarantinedByForkPolicy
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
      | _, .scoped => false
      | _, _ => true)

/-- The posture sends an effect whose class its scope admits as `admitted`. -/
def SendsOutbound (outbound : Outbound) (admitted : Bool) : Prop :=
  outbound = .liveOutboundOverride ∨ (outbound = .scoped ∧ admitted = true)

instance (outbound : Outbound) (admitted : Bool) : Decidable (SendsOutbound outbound admitted) :=
  inferInstanceAs (Decidable (_ ∨ _))

/-- The environment sends an effect whose class its scope admits as `admitted`. -/
def Sends (isolation : Option Isolation) (admitted : Bool) : Prop :=
  ∀ i, isolation = some i → SendsOutbound i.outbound admitted

instance (isolation : Option Isolation) (admitted : Bool) : Decidable (Sends isolation admitted) :=
  match isolation with
  | none => .isTrue (by intro i h; cases h)
  | some i =>
    if h : SendsOutbound i.outbound admitted then
      .isTrue (by intro j hj; cases hj; exact h)
    else .isFalse (fun s => h (s i rfl))

/-- The isolation lets any class at all leave. -/
def MaySend (i : Isolation) : Prop :=
  i.outbound = .liveOutboundOverride ∨ i.outbound = .scoped

section Door
variable {Environment : Type} [DecidableEq Environment]

/-- An effect is sent exactly by the environment that committed it, when that
environment sends effects of its class at all. -/
theorem dispatch_iff (acting owner : Environment) (isolation : Option Isolation)
    (admitted : Bool) :
    decide acting owner isolation admitted = .dispatch ↔
      acting = owner ∧ Sends isolation admitted := by
  unfold decide Sends SendsOutbound
  by_cases h : acting = owner
  · simp only [h, ite_true, true_and]
    cases isolation with
    | none => simp
    | some i => cases hout : i.outbound <;> cases admitted <;> simp [hout]
  · simp [h]

/-- No environment sends an effect another committed. -/
theorem inherited_is_quarantined {acting owner : Environment} (h : acting ≠ owner)
    (isolation : Option Isolation) (admitted : Bool) :
    decide acting owner isolation admitted = .quarantine := by
  simp [decide, h]

/-- A dispatch refusal releases the reservation only for a locally contained effect. -/
def releasesReservation : Decision → Bool
  | .capture | .block | .quarantinedByForkPolicy => true
  | .dispatch | .quarantine => false

theorem quarantine_preserves_reservation {acting owner : Environment} (h : acting ≠ owner)
    (isolation : Option Isolation) (admitted : Bool) :
    releasesReservation (decide acting owner isolation admitted) = false := by
  rw [inherited_is_quarantined h isolation admitted]
  rfl

/-- A scoped environment holds every effect whose class it does not admit, and
releases only its own reservation for it. -/
theorem unadmitted_class_is_held (owner : Environment) {i : Isolation}
    (narrowed : i.outbound = .scoped) :
    decide owner owner (some i) false = .quarantinedByForkPolicy ∧
      releasesReservation (decide owner owner (some i) false) = true := by
  simp [decide, narrowed, releasesReservation]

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

/-- Reopening rebuilds the recorded effects, the same isolations and the same
scopes. A door contacts a provider for a committed effect `decide` dispatches. -/
def step (isolations : Environment → Option Isolation) (admits : Environment → Nat → Bool)
    (home : Home Environment) : Event Environment → Home Environment
  | .commit owner effect => { home with committed := home.committed ++ [(owner, effect)] }
  | .ask acting owner effect =>
    if (owner, effect) ∈ home.committed ∧
        decide acting owner (isolations owner) (admits owner effect) = .dispatch then
      { home with contacts := home.contacts ++ [(owner, effect)] }
    else home
  | .reopen => home

/-- The run of every event, in order. -/
def run (isolations : Environment → Option Isolation) (admits : Environment → Nat → Bool)
    (home : Home Environment) (events : List (Event Environment)) : Home Environment :=
  events.foldl (step isolations admits) home

/-- The effects of `owner` a provider received. -/
def contactsOf (owner : Environment) (home : Home Environment) : List Nat :=
  (home.contacts.filter (·.1 = owner)).map (·.2)

/-- A step sends nothing of an environment that sends none of its effects. -/
theorem step_contacts_nothing {isolations : Environment → Option Isolation}
    {admits : Environment → Nat → Bool} {owner : Environment}
    (contained : ∀ effect, ¬ Sends (isolations owner) (admits owner effect))
    (home : Home Environment) (event : Event Environment) :
    contactsOf owner (step isolations admits home event) = contactsOf owner home := by
  cases event with
  | commit _ _ => rfl
  | reopen => rfl
  | ask acting other effect =>
    simp only [step]
    split
    · rename_i sent
      have sends :=
        ((dispatch_iff acting other (isolations other) (admits other effect)).mp sent.2).2
      have different : other ≠ owner := fun same => contained effect (same ▸ sends)
      simp [contactsOf, List.filter_append, different]
    · rfl

/-- No run sends any effect of an environment that sends none of its effects,
across every reopening. -/
theorem contained_run_contacts_nothing {isolations : Environment → Option Isolation}
    {admits : Environment → Nat → Bool} {owner : Environment}
    (contained : ∀ effect, ¬ Sends (isolations owner) (admits owner effect))
    (home : Home Environment) (events : List (Event Environment)) :
    contactsOf owner (run isolations admits home events) = contactsOf owner home := by
  unfold run
  induction events generalizing home with
  | nil => rfl
  | cons event rest ih =>
    rw [List.foldl_cons, ih, step_contacts_nothing contained]

/-- Every effect of `owner` a step has sent was sent before or is one `owner`
sends. -/
theorem step_contacts_sent (isolations : Environment → Option Isolation)
    (admits : Environment → Nat → Bool) {owner : Environment} (home : Home Environment)
    (event : Event Environment) {effect : Nat}
    (sent : effect ∈ contactsOf owner (step isolations admits home event)) :
    effect ∈ contactsOf owner home ∨ Sends (isolations owner) (admits owner effect) := by
  cases event with
  | commit _ _ => exact .inl sent
  | reopen => exact .inl sent
  | ask acting other asked =>
    simp only [step] at sent
    split at sent
    · rename_i ok
      simp only [contactsOf, List.filter_append, List.map_append, List.mem_append] at sent
      rcases sent with old | new
      · exact .inl old
      · by_cases same : other = owner
        · subst same
          have sends :=
            ((dispatch_iff acting other (isolations other) (admits other asked)).mp ok.2).2
          have equal : effect = asked := by simpa using new
          exact .inr (equal ▸ sends)
        · simp [same] at new
    · exact .inl sent

/-- Every effect a run sends for a scoped environment is of a class it admits. -/
theorem scoped_run_contacts_only_admitted {isolations : Environment → Option Isolation}
    {admits : Environment → Nat → Bool} {owner : Environment} {i : Isolation}
    (isolated : isolations owner = some i) (narrowed : i.outbound = .scoped)
    (home : Home Environment) (events : List (Event Environment)) {effect : Nat}
    (sent : effect ∈ contactsOf owner (run isolations admits home events)) :
    effect ∈ contactsOf owner home ∨ admits owner effect = true := by
  have sent_or : effect ∈ contactsOf owner home ∨
      Sends (isolations owner) (admits owner effect) := by
    unfold run at sent
    induction events generalizing home with
    | nil => exact .inl sent
    | cons event rest ih =>
      rw [List.foldl_cons] at sent
      rcases ih (step isolations admits home event) sent with old | sends
      · exact step_contacts_sent isolations admits home event old
      · exact .inr sends
  rcases sent_or with old | sends
  · exact .inl old
  · have outbound := sends i isolated
    unfold SendsOutbound at outbound
    rw [narrowed] at outbound
    simp at outbound
    exact .inr outbound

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
theorem step_of_other (isolations : Environment → Option Isolation)
    (admits : Environment → Nat → Bool) {owner : Environment}
    {event : Event Environment} (other : ownedBy owner event = false)
    (home : Home Environment) :
    contactsOf owner (step isolations admits home event) = contactsOf owner home ∧
      committedOf owner (step isolations admits home event) = committedOf owner home := by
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
theorem step_of_owner (isolations : Environment → Option Isolation)
    (admits : Environment → Nat → Bool) {owner : Environment}
    {event : Event Environment} (own : ownedBy owner event = true) {a b : Home Environment}
    (contacts : contactsOf owner a = contactsOf owner b)
    (committed : committedOf owner a = committedOf owner b) :
    contactsOf owner (step isolations admits a event) =
        contactsOf owner (step isolations admits b event) ∧
      committedOf owner (step isolations admits a event) =
        committedOf owner (step isolations admits b event) := by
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
        (who, effect) ∈ a.committed ∧
          decide acting who (isolations who) (admits who effect) = .dispatch
    · have sentB := And.intro (known.mp sent.1) sent.2
      simp only [contactsOf] at contacts
      simp only [step, ite_eq_left sent, ite_eq_left sentB]
      exact ⟨by simp [contactsOf, List.filter_append, contacts], committed⟩
    · have sentB : ¬ ((who, effect) ∈ b.committed ∧
          decide acting who (isolations who) (admits who effect) = .dispatch) :=
        fun both => sent ⟨known.mpr both.1, both.2⟩
      simp only [step, ite_eq_right sent, ite_eq_right sentB]
      exact ⟨contacts, committed⟩

theorem runs_agree (isolations : Environment → Option Isolation)
    (admits : Environment → Nat → Bool) (owner : Environment)
    (events : List (Event Environment)) {a b : Home Environment}
    (contacts : contactsOf owner a = contactsOf owner b)
    (committed : committedOf owner a = committedOf owner b) :
    contactsOf owner (run isolations admits a events) =
        contactsOf owner (run isolations admits b (events.filter (ownedBy owner))) ∧
      committedOf owner (run isolations admits a events) =
        committedOf owner (run isolations admits b (events.filter (ownedBy owner))) := by
  induction events generalizing a b with
  | nil => exact ⟨contacts, committed⟩
  | cons event rest ih =>
    cases own : ownedBy owner event with
    | true =>
      have agree := step_of_owner isolations admits own contacts committed
      rw [List.filter_cons_of_pos own]
      exact ih agree.1 agree.2
    | false =>
      have unchanged := step_of_other isolations admits own a
      rw [List.filter_cons_of_neg (by simp [own])]
      exact ih (unchanged.1.trans contacts) (unchanged.2.trans committed)

/-- What one environment sends and commits does not depend on what any other
environment does. -/
theorem contacts_ignore_other_environments (isolations : Environment → Option Isolation)
    (admits : Environment → Nat → Bool) (owner : Environment) (home : Home Environment)
    (events : List (Event Environment)) :
    contactsOf owner (run isolations admits home events) =
        contactsOf owner (run isolations admits home (events.filter (ownedBy owner))) ∧
      committedOf owner (run isolations admits home events) =
        committedOf owner (run isolations admits home (events.filter (ownedBy owner))) :=
  runs_agree isolations admits owner events rfl rfl

/-- Every committed effect stays committed, sent or not. -/
theorem captured_effects_are_kept (isolations : Environment → Option Isolation)
    (admits : Environment → Nat → Bool) (home : Home Environment)
    (events : List (Event Environment)) {effect : Environment × Nat}
    (kept : effect ∈ home.committed) :
    effect ∈ (run isolations admits home events).committed := by
  unfold run
  induction events generalizing home with
  | nil => exact kept
  | cons event rest ih =>
    refine ih (step isolations admits home event) ?_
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
    (contained : ¬ MaySend parent) : ¬ MaySend child := by
  intro sends
  unfold MaySend at contained sends
  cases hp : parent.outbound <;> cases hc : child.outbound <;> simp_all [admitsUnder]

/-- A fork of a scoped environment sends nothing: one scope is not compared
with another, so none is inherited. -/
theorem scoped_children_send_nothing {child parent : Isolation}
    (admitted : admitsUnder child (some parent) = true) (narrowed : parent.outbound = .scoped) :
    ¬ MaySend child := by
  intro sends
  unfold MaySend at sends
  cases hc : child.outbound <;> simp_all [admitsUnder]

/-- Every descendant of an environment that can send nothing can send nothing,
and every descendant of a sandbox is a sandbox. -/
theorem contained_descendants {ancestor descendant : Isolation}
    (chain : Descends ancestor descendant) :
    (ancestor.posture = .sandboxed → descendant.posture = .sandboxed) ∧
      (¬ MaySend ancestor → ¬ MaySend descendant) := by
  induction chain with
  | here => exact ⟨id, id⟩
  | fork _ admitted ih =>
    exact ⟨fun sandbox => admitted_posture admitted (ih.1 sandbox),
      fun contained => admitted_outbound admitted (ih.2 contained)⟩

/-- The hypotheses are met and can fail: a sandbox that captures is contained,
one with the override sends, a scoped fork sends exactly what it admits, and a
scoped fork's child may only be contained. -/
theorem containment_is_reachable :
    ¬ Sends (some ⟨.sandboxed, .captured⟩) true ∧
      Sends (some ⟨.sandboxed, .liveOutboundOverride⟩) false ∧ Sends none false ∧
      Sends (some ⟨.live, .scoped⟩) true ∧ ¬ Sends (some ⟨.live, .scoped⟩) false ∧
      admitsUnder ⟨.live, .liveOutboundOverride⟩ (some ⟨.sandboxed, .captured⟩) = false ∧
      admitsUnder ⟨.live, .scoped⟩ (some ⟨.live, .liveOutboundOverride⟩) = true ∧
      admitsUnder ⟨.sandboxed, .captured⟩ (some ⟨.live, .scoped⟩) = true ∧
      admitsUnder ⟨.live, .scoped⟩ (some ⟨.live, .scoped⟩) = false :=
  by decide

end SemanticGit.ForkIsolation
