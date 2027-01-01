/-
Why a step-up assertion proves one fresh authentication, for the principal,
intent and coverage its passkey signed, exactly once.

Conformance: `stepUpVector` is the exact challenge preimage
`worth_sso::step_up_challenge` hashes for `fixtureKey`, `fixtureIntent`,
`fixtureCoverage` and `fixtureNonce`. The worth-sso suite
(`crates/worth-sso/tests/suite/formal_vectors.rs`) parses the list from this
file and compares its SHA-256 with the production challenge, and
`step_up_vector` proves the model produces the same list.
-/

/- Assumptions & Code-Path Map
System guarantee: when the step-up verifier accepts an assertion its
passkey signed for an intent, coverage and nonce, the request is for that
very intent and coverage, by the principal the passkey's active subject
names, over a step-up challenge drawn for that subject and still
unexpired; and the state the acceptance lands refuses the same assertion
for every request ever after (`stepup_single_use_intent_bound`).
For ordinary actions, `step_up_payload_binding` rules out admission of a
different payload under the same proof.

Assumptions:
  A1 The challenge is SHA-256 of the domain separator, the subject's
     principal key, the intent, the canonical coverage and the nonce:
     `step_up_challenge` (crates/worth-sso/src/identity/stepup.rs). The
     intent and the nonce are 32 bytes each (`IntentDigest`, the nonce of
     `StepUpAssertion`), so the coverage between them is framed. Mutant: the
     intent left out of the challenge.
  A2 SHA-256 is collision resistant and a passkey signature verifies only
     the bytes its holder signed (environment), so a verifying assertion's
     signed challenge is the one the model calls `signed`.
  A3 The verifier answers the nonce's ceremony first, which must be a
     step-up drawn for a subject, unexpired and unanswered, and only an
     accepted answer spends it and deletes the ceremony; then the subject
     must name the requested principal, the assertion must sign the
     request's challenge, its passkey must be the subject's and the subject
     active: `IdentityHome::step_up` (crates/worth-sso/src/identity/stepup.rs)
     and `answer` (crates/worth-sso/src/identity/passkeys.rs). Mutants: the
     challenge check skipped, the nonce not spent, a lapsed ceremony
     answered, the principal not checked.
  A4 The issuer records exactly the requested principal, intent and
     coverage in the proof it mints: `FreshAuthIssuer::issue`
     (crates/worth-authz/src/reauth/issuer.rs).
  A5 Model the two framed derivations by their tuples under A2. Nat labels
     stand for subjects and distinct canonical payloads. Rust binds the
     encoded slots in ActionPlan::canonical_input, shared by Core::bind_action
     and action_intent. The action domain adds the program name and version.
     AuthChallengePolicy::check requires equality with the issued intent.
     Mutant: omit the payload from the action input. The positive and
     negative cases in action_vector exercise the same subject and action.
  Reachability: `accepts_its_own_challenge` is an accepted step-up, and
  `stepUpVector` is the production preimage.

Modeled Rust paths: crates/worth-sso/src/identity/stepup.rs,
  crates/worth-sso/src/identity/passkeys.rs,
  crates/worth-relational/src/approval.rs (ActionPlan::canonical_input),
  crates/worth-query-runtime/src/core/cases.rs (Core::bind_action),
  crates/worth-query-host/src/write/action.rs (action_intent, ActionRun::admit),
  crates/worth-query-host/src/write/run.rs (Request::intent),
  crates/worth-authz/src/reauth/policy.rs (AuthChallengePolicy::check).

Unmodeled Rust paths: column encoding, quorum proposals, the WebAuthn checks of origin, relying party, flags
  and counter (crates/worth-sso/src/webauthn/ceremony.rs), and the proof's
  consumption by a reveal: its age, coverage and single spend
  (crates/worth-relational/src/commit/fresh_auth.rs).

Rust witnesses:
  crates/worth-query-open/tests/suite/actions_and_producers.rs::step_up_checks_the_lean_action_vector
  crates/worth-sso/tests/suite/formal_vectors.rs::the_step_up_challenge_hashes_the_lean_preimage
-/

namespace StepUpSoundness

/-- The domain separator, with its terminating zero byte. -/
def domain : List UInt8 := "worth.sso.stepup.v1".toUTF8.data.toList ++ [0]

/-- What the step-up challenge hashes. -/
def preimage (key intent coverage nonce : List UInt8) : List UInt8 :=
  domain ++ key ++ intent ++ coverage ++ nonce

inductive Kind where
  | register
  | login
  | stepUp
  deriving DecidableEq, Repr

/-- A drawn challenge: its nonce, its ceremony, whom it was drawn for and
when it lapses. -/
structure Ceremony where
  nonce : List UInt8
  kind : Kind
  subject : Option (List UInt8)
  expiresAt : Nat
  deriving DecidableEq, Repr

structure State where
  ceremonies : List Ceremony
  spent : List (List UInt8)
  deriving DecidableEq, Repr

def spend (state : State) (nonce : List UInt8) : State :=
  { ceremonies := state.ceremonies.filter (fun c => c.nonce != nonce),
    spent := nonce :: state.spent }

/-- Answers the ceremony drawn as `nonce` for `kind`: whom it was drawn
for, and the state that spent it. -/
def answer (state : State) (kind : Kind) (nonce : List UInt8) (now : Nat) :
    Option (Option (List UInt8) × State) :=
  match state.ceremonies.find? (fun c => c.nonce == nonce) with
  | none => none
  | some c =>
    if c.kind ≠ kind ∨ c.expiresAt ≤ now ∨ nonce ∈ state.spent then none
    else some (c.subject, spend state nonce)

structure Request where
  principal : Nat
  intent : List UInt8
  coverage : List UInt8

/-- A step-up assertion: the nonce it answers, the challenge its passkey's
holder signed, and the subject that passkey belongs to. -/
structure Assertion where
  nonce : List UInt8
  signed : List UInt8
  signer : List UInt8

/-- The state an accepted assertion lands, or `none` when it is refused. -/
def verify (resolve : List UInt8 → Option Nat) (active : List UInt8 → Bool)
    (state : State) (now : Nat) (request : Request) (presented : Assertion) : Option State :=
  match answer state .stepUp presented.nonce now with
  | none => none
  | some (none, _) => none
  | some (some subject, next) =>
    if resolve subject ≠ some request.principal then none
    else if presented.signed ≠ preimage subject request.intent request.coverage presented.nonce
    then none
    else if presented.signer ≠ subject then none
    else if active subject = false then none
    else some next

theorem preimage_cancel {key intent intent' coverage coverage' nonce nonce' : List UInt8}
    (same : preimage key intent coverage nonce = preimage key intent' coverage' nonce')
    (intentWidth : intent.length = intent'.length) (nonceWidth : nonce.length = nonce'.length) :
    intent = intent' ∧ coverage = coverage' ∧ nonce = nonce' := by
  unfold preimage at same
  obtain ⟨throughCoverage, rfl⟩ := List.append_inj' same nonceWidth
  have throughIntentWidth : (domain ++ key ++ intent).length = (domain ++ key ++ intent').length := by
    simp [intentWidth]
  obtain ⟨throughIntent, rfl⟩ := List.append_inj throughCoverage throughIntentWidth
  exact ⟨List.append_cancel_left throughIntent, rfl, rfl⟩

theorem answer_accepts {state next : State} {kind : Kind} {nonce : List UInt8} {now : Nat}
    {subject : Option (List UInt8)}
    (accepted : answer state kind nonce now = some (subject, next)) :
    (∃ c ∈ state.ceremonies, c.nonce = nonce ∧ c.kind = kind ∧ c.subject = subject ∧
      now < c.expiresAt) ∧ next = spend state nonce := by
  unfold answer at accepted
  split at accepted
  · simp at accepted
  · rename_i c found
    split at accepted
    · simp at accepted
    · rename_i fresh
      simp only [Option.some.injEq, Prod.mk.injEq] at accepted
      obtain ⟨rfl, rfl⟩ := accepted
      have member := List.mem_of_find?_eq_some found
      have named := List.find?_some found
      simp only [beq_iff_eq] at named
      simp only [not_or, Decidable.not_not, Nat.not_le] at fresh
      exact ⟨⟨c, member, named, fresh.1, rfl, fresh.2.1⟩, rfl⟩

theorem answer_spent (state : State) (kind : Kind) (nonce : List UInt8) (now : Nat) :
    answer (spend state nonce) kind nonce now = none := by
  have gone : (spend state nonce).ceremonies.find? (fun c => c.nonce == nonce) = none := by
    rw [List.find?_eq_none]
    intro c member
    simp only [spend, List.mem_filter, bne_iff_ne, ne_eq] at member
    simpa using member.2
  simp [answer, gone]

theorem stepup_single_use_intent_bound {resolve : List UInt8 → Option Nat}
    {active : List UInt8 → Bool} {state next : State} {now : Nat} {request : Request}
    {presented : Assertion} {intent coverage nonce : List UInt8}
    (signedFor : presented.signed = preimage presented.signer intent coverage nonce)
    (intentWidth : intent.length = request.intent.length)
    (nonceWidth : nonce.length = presented.nonce.length)
    (accepted : verify resolve active state now request presented = some next) :
    intent = request.intent ∧ coverage = request.coverage ∧ nonce = presented.nonce ∧
    resolve presented.signer = some request.principal ∧ active presented.signer = true ∧
    (∃ c ∈ state.ceremonies, c.nonce = presented.nonce ∧ c.kind = .stepUp ∧
      c.subject = some presented.signer ∧ now < c.expiresAt) ∧
    ∀ later other, verify resolve active next later other presented = none := by
  unfold verify at accepted
  split at accepted
  · simp at accepted
  · simp at accepted
  · rename_i subject after answered
    obtain ⟨drawn, rfl⟩ := answer_accepts answered
    split at accepted
    · simp at accepted
    split at accepted
    · simp at accepted
    split at accepted
    · simp at accepted
    split at accepted
    · simp at accepted
    rename_i principal challenge signer isActive
    simp only [Decidable.not_not] at principal challenge signer
    simp only [Bool.not_eq_false] at isActive
    simp only [Option.some.injEq] at accepted
    subst accepted
    rw [signer] at signedFor
    rw [signedFor] at challenge
    obtain ⟨rfl, rfl, rfl⟩ := preimage_cancel challenge intentWidth nonceWidth
    refine ⟨rfl, rfl, rfl, signer ▸ principal, signer ▸ isActive, signer ▸ drawn, ?_⟩
    intro later other
    simp [verify, answer_spent]

/-- The subject `worth:org:<sixteen 01 bytes>:sub:<sixteen 02 bytes>`. -/
def fixtureKey : List UInt8 :=
  ("worth:org:" ++ "01010101010101010101010101010101" ++ ":sub:" ++
    "02020202020202020202020202020202").toUTF8.data.toList

def fixtureIntent : List UInt8 := List.replicate 32 9

/-- The canonical coverage of `GrantTarget::Scope(7)`. -/
def fixtureCoverage : List UInt8 := [1, 7, 0, 0, 0, 0, 0, 0, 0]

def fixtureNonce : List UInt8 := List.replicate 32 3

def stepUpVector : Array UInt8 :=
  #[119,111,114,116,104,46,115,115,111,46,115,116,101,112,117,112,46,118,49,0,
    119,111,114,116,104,58,111,114,103,58,
    48,49,48,49,48,49,48,49,48,49,48,49,48,49,48,49,
    48,49,48,49,48,49,48,49,48,49,48,49,48,49,48,49,
    58,115,117,98,58,
    48,50,48,50,48,50,48,50,48,50,48,50,48,50,48,50,
    48,50,48,50,48,50,48,50,48,50,48,50,48,50,48,50,
    9,9,9,9,9,9,9,9,9,9,9,9,9,9,9,9,9,9,9,9,9,9,9,9,9,9,9,9,9,9,9,9,
    1,7,0,0,0,0,0,0,0,
    3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3]

theorem step_up_vector :
    preimage fixtureKey fixtureIntent fixtureCoverage fixtureNonce = stepUpVector.toList := by
  decide

/-- One step-up drawn for the fixture subject, unexpired at time 5. -/
def drawn : State :=
  ⟨[⟨fixtureNonce, .stepUp, some fixtureKey, 10⟩], []⟩

theorem accepts_its_own_challenge :
    verify (fun _ => some 1) (fun _ => true) drawn 5
      { principal := 1, intent := fixtureIntent, coverage := fixtureCoverage }
      { nonce := fixtureNonce,
        signed := preimage fixtureKey fixtureIntent fixtureCoverage fixtureNonce,
        signer := fixtureKey } = some (spend drawn fixtureNonce) := by
  rfl

/-- Framed inputs of the inner ActionPlan and outer Action derivations.
    The proof models digest equality by preimage equality under A2. -/
structure Action where
  program : String
  programVersion : Nat
  name : String
  version : Nat
  deriving DecidableEq

def actionIntent (a : Action) (subject payloadDigest : Nat) :=
  (a.program, a.programVersion, (a.name, a.version, subject, payloadDigest))

def admitsAction (a : Action) (subject issued submitted : Nat) : Bool :=
  decide (actionIntent a subject issued = actionIntent a subject submitted)

theorem step_up_payload_binding (a : Action) (subject issued submitted : Nat)
    (different : issued ≠ submitted) :
    admitsAction a subject issued submitted = false := by
  simp [admitsAction, actionIntent, different]

def actionVector : List (Nat × Nat × Bool) :=
  [(1000, 1000, true), (1000, 100000, false), (100000, 1000, false)]

theorem action_vector :
    actionVector.all (fun (issued, submitted, expected) =>
      admitsAction ⟨"cad.core", 1, "cad.invoice", 1⟩ 1 issued submitted == expected) = true := by
  decide

end StepUpSoundness
