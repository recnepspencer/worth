/-
Canonical warm point read: exact-snapshot access reuse, the shared Query name
and carried seal verification.

Mirrors
  workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/
    primary_graph/application_query/authorized_read/validation.rs
                                `exact_public_access`                -> `exactPublicAccess`
                                (the full security re-admission)     -> `coldRead`
                                (the reused admitted decision)       -> `reuseRead`
    primary_graph/application_query/one_shot/outcome.rs
                                observed-source `query_identifier`   -> `identifierAfter`
                                (the per-read `Arc::new(to_owned)`)  -> `identifierBefore`
  workspaces/worth-query/crates/worth-query-installation/src/application_query/binding/
    compiled_contract.rs, compilation.rs
                                `shared_name` built once             -> `install`
  workspaces/worth-query/crates/worth-query-installation/src/application_query/
    installed_contract.rs       `shared_name`                        -> `identifierAfter`
  workspaces/worth-query/crates/worth-query-installation/src/authority_cryptography/
    seal_verification.rs        `sealed_under`                       -> `sealedUnder`
                                `verifies_under`                     -> `verifiesUnder`
  workspaces/worth-query/crates/worth-query-installation/src/
    application_query/binding/compiled_contract.rs, compilation.rs,
    application_principal_binding/installed_contract.rs
                                `authority_matches` (query, principal) -> `verifiesUnder`

There is one read engine. A warm read either reuses the security decision the
plan admitted on the exact registered snapshot it reads, or runs the full cold
admission; `warmRead` is the composition, and nothing else may serve a read.

A `Snapshot` is a registered immutable identity. Every component that can
change what a read discloses is part of it: the branch, the branch's lifecycle
incarnation (delete then recreate under the same name), the head commit, the
pinned-historical flag, the authorization epoch (revocation) and the S8
disclosure epoch. A commit, revocation or disclosure change registers a new
snapshot, never mutates one.

Equivalence:

  * `warm_equiv_cold`: on every admitted plan and every current snapshot the
    warm read's typed outcome (denied, missing, or the projected row) is the
    cold canonical read's;
  * `eligible_reads_its_basis`: reuse only ever fires on the plan's own basis,
    which is also the snapshot security admitted on.

Fail closed. Reuse is refused, so the cold admission decides, when the
current snapshot differs from the basis in
  * lifecycle incarnation (`fail_closed_incarnation`), head commit
    (`fail_closed_head_move`), branch (`fail_closed_wrong_branch`),
    pinned-historical posture (`fail_closed_pin`), authorization epoch
    (`fail_closed_revocation`) or S8 disclosure (`fail_closed_disclosure`);
  * the plan carries history metadata (`fail_closed_history`), the principal
    expired (`fail_closed_expiry`), or security was admitted on a snapshot that
    is not the current one (`fail_closed_foreign_security`).
Missing key, wrong branch and foreign security therefore give the cold read's
exact typed outcome (`missing_key_same_outcome`, `wrong_branch_same_outcome`).

Cost. Each `TimeM` counts Query-owned steps and heap allocations:
  * `warm_steps_bound`: an eligible warm read takes at most
    `predicateSteps + 1 + |projected fields|` steps (eight checks, one keyed
    seek, the projection) and no step depends on the row count
    (`warm_independent_of_rows`);
  * `shared_name_equal`, `shared_name_allocates_nothing`,
    `shared_name_saves_two`: the observed-source Query name is the installed
    name, built once; a read clones it and allocates nothing for it however
    many sources it records.

Carried seal verification. An installed Query or principal binding records
the package key its immutable seal was derived under (`sealedUnder`, sound by
`sealed_under_sound`); a read under that key answers without the keyed
transcript, and any other key runs the full check:
  * `seal_carriage_equiv`: under a sound record the carried verdict is the
    full check's, for every key; `seal_carriage_stays_sound` keeps the record
    sound across calls;
  * `seal_failure_records_nothing`, `seal_foreign_key_runs_full_check`: a
    failed check records nothing and a foreign package key never rides on
    the record;
  * `seal_carried_read_takes_no_step`: the warm read under the installing key
    takes no transcript step and allocates nothing.

Mutants `mutant_*` drop one guard each and exhibit a read whose warm outcome
differs from the cold one, whose name allocations grow with the sources, or
whose seal record accepts a foreign key or a failed check.
-/

-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/authorized_read/validation.rs:52-102 sha256:3785cdeebb84b279091f59127c637e225ca8aea0083f29792a1c4756ff135c77
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/one_shot/outcome.rs:179-180 sha256:dcb3c8025946c8a27cae2a9ecc81a1d720918862183a4044b0e78b9750246224
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_query/binding/compiled_contract.rs:40-43 sha256:dc43cf2fd8a96d949ed7a82b408770a3eac69ea27ca3ed8d5a36b423f7d50a54
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_query/binding/compiled_contract.rs:93-95 sha256:f0c9ee64d6c3450318100280f4aba4c3be2434bde7304c958792efb4fccc96e3
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_query/binding/compilation.rs:119-120 sha256:e83cdbba019a6b7f1bab2d3029bed41dfd8dfa2e6a681949aa1749595aa7c891
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_query/installed_contract.rs:126-129 sha256:855c9735b237101d1ced06958bdef313c836c0c0ca367663d0261a1888e760c9
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/authority_cryptography/seal_verification.rs:20-22 sha256:4a8658603f91e21bfe445b42422a67e8e23869fe9864ca80cee0e235ca566545
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/authority_cryptography/seal_verification.rs:26-41 sha256:19a6e29e5e6e80955a950a59a76bb15d6d95c3d610b5a2a41de31212ad3aa890
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_query/binding/compiled_contract.rs:179-190 sha256:f3ed7565afb922d676735b0ef606cf0862f04c26dddd29c05bcf78d69ca8d6aa
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_query/binding/compilation.rs:116-118 sha256:2858f80ffc0ae2932b4e3ff8b87c063fddcf50bb9f1d45a8c56d7777de7f0ddc
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_principal_binding/installed_contract.rs:128-130 sha256:2858f80ffc0ae2932b4e3ff8b87c063fddcf50bb9f1d45a8c56d7777de7f0ddc
-- proof-mirror: workspaces/worth-query/crates/worth-query-installation/src/application_principal_binding/installed_contract.rs:249-252 sha256:ee4bd8c272972d6b16374862ef5c6a1d32e0bd76c9ff4deeea48b960ab4264ff

namespace CanonicalPointRead

/-- A value with the Query-owned steps and heap allocations producing it took. -/
structure TimeM (α : Type) where
  val : α
  steps : Nat
  allocs : Nat

/-! ## Snapshots, plans and the world -/

structure Snapshot where
  branch : Nat
  incarnation : Nat
  commit : Nat
  pinned : Bool
  authEpoch : Nat
  disclosure : Nat
  deriving DecidableEq, Repr

inductive Authorization where
  | principal
  | abilities
  | capability
  deriving DecidableEq, Repr

inductive Lane where
  | oneShot
  | live
  | continuation
  deriving DecidableEq, Repr

/-- The admitted plan fields `exact_public_access` destructures, plus the read
it carries out. `security` is the snapshot security admission ran on;
`admittedAccess` is the decision it took. -/
structure Plan where
  authorization : Authorization
  governancePermits : Bool
  historyMetadata : Option Nat
  lane : Lane
  interrupted : Bool
  principalExpired : Bool
  exactAccessSnapshot : Option Snapshot
  basis : Snapshot
  security : Snapshot
  admittedAccess : Bool
  key : Nat
  fields : List Nat

/-- Registered snapshots: the principal's security decision, the keyed row and
the row count at each one. -/
structure World where
  access : Snapshot → Bool
  rows : Snapshot → Nat → Option (List Nat)
  size : Snapshot → Nat
  admissionCost : Nat

/-- Admission ran on `security`, recorded its decision, and names the snapshot
it ran on whenever it reports an exact one. -/
structure Admitted (w : World) (p : Plan) : Prop where
  decision : p.admittedAccess = w.access p.security
  exact : ∀ s, p.exactAccessSnapshot = some s → s = p.security

inductive Outcome where
  | denied
  | missing
  | row (values : List Nat)
  deriving DecidableEq, Repr

def project (fields values : List Nat) : List Nat :=
  fields.map (fun i => values.getD i 0)

def disclose : Option Nat → List Nat → List Nat
  | none, values => values
  | some cutoff, values => values.take cutoff

/-! ## The canonical read -/

/-- The cold canonical read: full security admission at the current snapshot,
one keyed seek, history disclosure and the projection. -/
def coldRead (w : World) (p : Plan) (current : Snapshot) : TimeM Outcome :=
  if !p.principalExpired && w.access current then
    match w.rows current p.key with
    | none => ⟨.missing, w.admissionCost + 1, 0⟩
    | some values =>
      ⟨.row (project p.fields (disclose p.historyMetadata values)),
        w.admissionCost + 1 + p.fields.length, 0⟩
  else ⟨.denied, w.admissionCost, 0⟩

/-- `exact_public_access`: eight checks. -/
def predicateSteps : Nat := 8

def exactPublicAccess (p : Plan) (current : Snapshot) : Bool :=
  decide (p.authorization = .principal) && p.governancePermits
    && p.historyMetadata.isNone && decide (p.lane = .oneShot) && !p.interrupted
    && !p.principalExpired && decide (p.exactAccessSnapshot = some current)
    && decide (current = p.basis)

/-- The reused decision: the admitted access, one keyed seek on the basis,
and the projection. -/
def reuseRead (w : World) (p : Plan) : TimeM Outcome :=
  if p.admittedAccess then
    match w.rows p.basis p.key with
    | none => ⟨.missing, predicateSteps + 1, 0⟩
    | some values => ⟨.row (project p.fields values), predicateSteps + 1 + p.fields.length, 0⟩
  else ⟨.denied, predicateSteps, 0⟩

def fallback (r : TimeM Outcome) : TimeM Outcome :=
  ⟨r.val, predicateSteps + r.steps, r.allocs⟩

def warmRead (w : World) (p : Plan) (current : Snapshot) : TimeM Outcome :=
  if exactPublicAccess p current then reuseRead w p else fallback (coldRead w p current)

/-! ## Eligibility -/

structure Eligible (p : Plan) (current : Snapshot) : Prop where
  notExpired : p.principalExpired = false
  noHistory : p.historyMetadata = none
  exact : p.exactAccessSnapshot = some current
  basis : current = p.basis

theorem eligible_of (p : Plan) (current : Snapshot)
    (h : exactPublicAccess p current = true) : Eligible p current := by
  simp only [exactPublicAccess, Bool.and_eq_true, decide_eq_true_eq, Bool.not_eq_true',
    Option.isNone_iff_eq_none] at h
  obtain ⟨⟨⟨⟨⟨⟨⟨_, _⟩, hh⟩, _⟩, _⟩, he⟩, hx⟩, hb⟩ := h
  exact ⟨he, hh, hx, hb⟩

theorem eligible_reads_its_basis (w : World) (p : Plan) (current : Snapshot)
    (ha : Admitted w p) (h : exactPublicAccess p current = true) :
    current = p.basis ∧ current = p.security := by
  have e := eligible_of p current h
  exact ⟨e.basis, ha.exact current e.exact⟩

/-! ## Equivalence -/

theorem warm_equiv_cold (w : World) (p : Plan) (current : Snapshot) (ha : Admitted w p) :
    (warmRead w p current).val = (coldRead w p current).val := by
  unfold warmRead
  by_cases h : exactPublicAccess p current = true
  · have e := eligible_of p current h
    have hs := ha.exact current e.exact
    have hd := ha.decision
    simp only [h, ↓reduceIte]
    unfold reuseRead coldRead
    rw [e.notExpired, e.noHistory, ← e.basis, hd, ← hs]
    cases w.access current <;> simp only [Bool.not_false, Bool.true_and,
      Bool.false_eq_true, ↓reduceIte]
    cases w.rows current p.key <;> rfl
  · simp only [h]
    rfl

/-! ## Fail closed -/

theorem not_eligible_of_ne (p : Plan) (current : Snapshot) (h : current ≠ p.basis) :
    exactPublicAccess p current = false := by
  cases hx : exactPublicAccess p current
  · rfl
  · exact absurd (eligible_of p current hx).basis h

theorem fail_closed_incarnation (p : Plan) (current : Snapshot)
    (h : current.incarnation ≠ p.basis.incarnation) : exactPublicAccess p current = false :=
  not_eligible_of_ne p current (fun e => h (congrArg Snapshot.incarnation e))

theorem fail_closed_head_move (p : Plan) (current : Snapshot)
    (h : current.commit ≠ p.basis.commit) : exactPublicAccess p current = false :=
  not_eligible_of_ne p current (fun e => h (congrArg Snapshot.commit e))

theorem fail_closed_wrong_branch (p : Plan) (current : Snapshot)
    (h : current.branch ≠ p.basis.branch) : exactPublicAccess p current = false :=
  not_eligible_of_ne p current (fun e => h (congrArg Snapshot.branch e))

theorem fail_closed_pin (p : Plan) (current : Snapshot)
    (h : current.pinned ≠ p.basis.pinned) : exactPublicAccess p current = false :=
  not_eligible_of_ne p current (fun e => h (congrArg Snapshot.pinned e))

theorem fail_closed_revocation (p : Plan) (current : Snapshot)
    (h : current.authEpoch ≠ p.basis.authEpoch) : exactPublicAccess p current = false :=
  not_eligible_of_ne p current (fun e => h (congrArg Snapshot.authEpoch e))

theorem fail_closed_disclosure (p : Plan) (current : Snapshot)
    (h : current.disclosure ≠ p.basis.disclosure) : exactPublicAccess p current = false :=
  not_eligible_of_ne p current (fun e => h (congrArg Snapshot.disclosure e))

theorem fail_closed_history (p : Plan) (current : Snapshot) (cutoff : Nat)
    (h : p.historyMetadata = some cutoff) : exactPublicAccess p current = false := by
  cases hx : exactPublicAccess p current
  · rfl
  · have := (eligible_of p current hx).noHistory
    rw [h] at this
    cases this

theorem fail_closed_expiry (p : Plan) (current : Snapshot)
    (h : p.principalExpired = true) : exactPublicAccess p current = false := by
  cases hx : exactPublicAccess p current
  · rfl
  · have := (eligible_of p current hx).notExpired
    rw [h] at this
    cases this

theorem fail_closed_foreign_security (w : World) (p : Plan) (current : Snapshot)
    (ha : Admitted w p) (h : current ≠ p.security) : exactPublicAccess p current = false := by
  cases hx : exactPublicAccess p current
  · rfl
  · exact absurd (eligible_reads_its_basis w p current ha hx).2 h

/-- A refused reuse is the cold read, steps aside. -/
theorem refused_is_cold (w : World) (p : Plan) (current : Snapshot)
    (h : exactPublicAccess p current = false) :
    warmRead w p current = fallback (coldRead w p current) := by
  unfold warmRead
  rw [h]
  rfl

theorem missing_key_same_outcome (w : World) (p : Plan) (current : Snapshot)
    (ha : Admitted w p) (hm : coldRead w p current = ⟨.missing, w.admissionCost + 1, 0⟩) :
    (warmRead w p current).val = .missing := by
  rw [warm_equiv_cold w p current ha, hm]

theorem wrong_branch_same_outcome (w : World) (p : Plan) (current : Snapshot)
    (h : current.branch ≠ p.basis.branch) :
    warmRead w p current = fallback (coldRead w p current) :=
  refused_is_cold w p current (fail_closed_wrong_branch p current h)

/-! ## Cost -/

theorem warm_steps_bound (w : World) (p : Plan) (current : Snapshot)
    (h : exactPublicAccess p current = true) :
    (warmRead w p current).steps ≤ predicateSteps + 1 + p.fields.length := by
  unfold warmRead reuseRead
  simp only [h, ↓reduceIte]
  cases p.admittedAccess
  · simp only [Bool.false_eq_true, ↓reduceIte]
    omega
  · simp only [↓reduceIte]
    cases w.rows p.basis p.key
    · simp only
      omega
    · simp only
      omega

/-- An eligible warm read touches the world only through the one keyed row on
its basis: two Homes of any sizes with that row equal give the same read,
steps and allocations. -/
theorem warm_independent_of_rows (w₁ w₂ : World) (p : Plan) (current : Snapshot)
    (h : exactPublicAccess p current = true)
    (hrow : w₁.rows p.basis p.key = w₂.rows p.basis p.key) :
    warmRead w₁ p current = warmRead w₂ p current := by
  unfold warmRead reuseRead
  simp only [h, ↓reduceIte, hrow]

theorem warm_allocates_nothing (w : World) (p : Plan) (current : Snapshot) :
    (warmRead w p current).allocs = 0 := by
  unfold warmRead reuseRead fallback coldRead
  split
  · split
    · split <;> rfl
    · rfl
  · split
    · split <;> rfl
    · rfl

/-! ## Shared Query name -/

structure Installed where
  name : String
  sharedName : String

/-- `compilation.rs`: the shared name is built once from the definition name. -/
def install (name : String) : TimeM Installed := ⟨⟨name, name⟩, 0, 2⟩

/-- Before: each completed read built `Arc::new(name.to_owned())`. -/
def identifierBefore (q : Installed) : TimeM String := ⟨q.name, 0, 2⟩

/-- After: each completed read clones the installed Arc. -/
def identifierAfter (q : Installed) : TimeM String := ⟨q.sharedName, 0, 0⟩

/-- Every observed source and the result set clone one identifier. -/
def observedNames (identifier : TimeM String) (sources : Nat) : TimeM (List String) :=
  ⟨List.replicate (sources + 1) identifier.val, 0, identifier.allocs⟩

theorem shared_name_equal (name : String) (sources : Nat) :
    (observedNames (identifierAfter (install name).val) sources).val
      = (observedNames (identifierBefore (install name).val) sources).val := rfl

theorem shared_name_allocates_nothing (name : String) (sources : Nat) :
    (observedNames (identifierAfter (install name).val) sources).allocs = 0 := rfl

theorem shared_name_saves_two (name : String) (sources : Nat) :
    (observedNames (identifierBefore (install name).val) sources).allocs
      = (observedNames (identifierAfter (install name).val) sources).allocs + 2 := rfl

/-! ## Carried seal verification -/

/-- `seal_verification.rs`: the package key an installed object's immutable
seal is known to verify under, or none. `verify` is the full keyed transcript
check over that same immutable object, so it is a fixed function of the key. -/
structure SealRecord where
  verified : Option Nat

/-- A record is sound when its key passes the full check. -/
def SealSound (verify : Nat → Bool) (r : SealRecord) : Prop :=
  ∀ k, r.verified = some k → verify k = true

/-- `sealed_under`: compilation derives the seal under `key` and records it. -/
def sealedUnder (key : Nat) : SealRecord := ⟨some key⟩

/-- `verifies_under`: the recorded key answers without the transcript; any
other key runs the full check, and only a first success is recorded. The
result carries the verdict and the record after the call; a full check is one
step. -/
def verifiesUnder (verify : Nat → Bool) (r : SealRecord) (key : Nat) :
    TimeM (Bool × SealRecord) :=
  if r.verified = some key then ⟨(true, r), 0, 0⟩
  else
    let ok := verify key
    ⟨(ok, if ok && r.verified.isNone then ⟨some key⟩ else r), 1, 0⟩

theorem sealed_under_sound (verify : Nat → Bool) (key : Nat) (h : verify key = true) :
    SealSound verify (sealedUnder key) := by
  intro k hk
  cases hk
  exact h

theorem seal_carriage_equiv (verify : Nat → Bool) (r : SealRecord) (key : Nat)
    (hs : SealSound verify r) :
    (verifiesUnder verify r key).val.1 = verify key := by
  unfold verifiesUnder
  by_cases h : r.verified = some key
  · simp [h, hs key h]
  · simp [h]

theorem seal_carriage_stays_sound (verify : Nat → Bool) (r : SealRecord) (key : Nat)
    (hs : SealSound verify r) :
    SealSound verify (verifiesUnder verify r key).val.2 := by
  unfold verifiesUnder
  by_cases h : r.verified = some key
  · simp [h]; exact hs
  · simp only [h, ite_false]
    by_cases hv : verify key = true
    · by_cases hn : r.verified.isNone = true
      · simp [hv, hn]
        intro k hk
        cases hk
        exact hv
      · simp [hv, hn]; exact hs
    · simp [hv]; exact hs

theorem seal_failure_records_nothing (verify : Nat → Bool) (r : SealRecord) (key : Nat)
    (h : verify key = false) :
    (verifiesUnder verify r key).val.2 = r := by
  unfold verifiesUnder
  by_cases hk : r.verified = some key
  · simp [hk]
  · simp [hk, h]

/-- A different package key never rides on the record: the full check runs. -/
theorem seal_foreign_key_runs_full_check (verify : Nat → Bool) (r : SealRecord)
    (key other : Nat) (hr : r.verified = some key) (hne : other ≠ key) :
    (verifiesUnder verify r other).steps = 1
      ∧ (verifiesUnder verify r other).val.1 = verify other := by
  unfold verifiesUnder
  have : r.verified ≠ some other := by
    rw [hr]; intro h; exact hne (Option.some.inj h).symm
  simp [this]

/-- The warm read under the installing key skips the transcript entirely. -/
theorem seal_carried_read_takes_no_step (verify : Nat → Bool) (key : Nat) :
    (verifiesUnder verify (sealedUnder key) key).steps = 0
      ∧ (verifiesUnder verify (sealedUnder key) key).allocs = 0 := by
  simp [verifiesUnder, sealedUnder]

/-! ## Mutants -/

def warmWith (eligible : Plan → Snapshot → Bool) (w : World) (p : Plan) (current : Snapshot) :
    TimeM Outcome :=
  if eligible p current then reuseRead w p else fallback (coldRead w p current)

def base : Snapshot := ⟨1, 1, 1, false, 1, 1⟩

def plan (exact : Option Snapshot) (security : Snapshot) (history : Option Nat)
    (expired : Bool) : Plan :=
  ⟨.principal, true, history, .oneShot, false, expired, exact, base, security, true, 7, [0]⟩

/-- A Home whose row 7 reads `[5]` on `base` and `[6]` elsewhere, and where
the principal sees only snapshots with authorization epoch 1. -/
def home : World :=
  ⟨fun s => decide (s.authEpoch = 1),
    fun s k => if k = 7 then (if s = base then some [5] else some [6]) else none,
    fun _ => 1000, 3⟩

/-- Without `current == basis` a moved head serves the basis row. -/
def noBasisCheck (p : Plan) (current : Snapshot) : Bool :=
  decide (p.authorization = .principal) && p.governancePermits
    && p.historyMetadata.isNone && decide (p.lane = .oneShot) && !p.interrupted
    && !p.principalExpired && decide (p.exactAccessSnapshot = some current)

theorem mutant_no_basis_check_serves_a_moved_head :
    let moved : Snapshot := { base with commit := 2 }
    let p := plan (some moved) moved none false
    Admitted home p ∧
      (warmWith noBasisCheck home p moved).val ≠ (coldRead home p moved).val := by
  refine ⟨⟨by decide, fun s hs => by cases hs; rfl⟩, by decide⟩

/-- Without the exact-snapshot check a revoked principal keeps reading. -/
def noExactCheck (p : Plan) (current : Snapshot) : Bool :=
  decide (p.authorization = .principal) && p.governancePermits
    && p.historyMetadata.isNone && decide (p.lane = .oneShot) && !p.interrupted
    && !p.principalExpired && decide (current = p.basis)

theorem mutant_no_exact_check_reads_after_revocation :
    let p : Plan := { plan none base none false with basis := { base with authEpoch := 2 } }
    Admitted home p ∧
      (warmWith noExactCheck home p p.basis).val ≠ (coldRead home p p.basis).val := by
  refine ⟨⟨by decide, fun s hs => by cases hs⟩, by decide⟩

/-- Without the expiry check an expired principal keeps reading. -/
def noExpiryCheck (p : Plan) (current : Snapshot) : Bool :=
  decide (p.authorization = .principal) && p.governancePermits
    && p.historyMetadata.isNone && decide (p.lane = .oneShot) && !p.interrupted
    && decide (p.exactAccessSnapshot = some current) && decide (current = p.basis)

theorem mutant_no_expiry_check_reads_after_expiry :
    let p := plan (some base) base none true
    Admitted home p ∧
      (warmWith noExpiryCheck home p base).val ≠ (coldRead home p base).val := by
  refine ⟨⟨by decide, fun s hs => by cases hs; rfl⟩, by decide⟩

/-- Without the history check a pinned read skips its disclosure cutoff. -/
def noHistoryCheck (p : Plan) (current : Snapshot) : Bool :=
  decide (p.authorization = .principal) && p.governancePermits
    && decide (p.lane = .oneShot) && !p.interrupted && !p.principalExpired
    && decide (p.exactAccessSnapshot = some current) && decide (current = p.basis)

theorem mutant_no_history_check_skips_the_cutoff :
    let p := plan (some base) base (some 0) false
    Admitted home p ∧
      (warmWith noHistoryCheck home p base).val ≠ (coldRead home p base).val := by
  refine ⟨⟨by decide, fun s hs => by cases hs; rfl⟩, by decide⟩

/-- A per-source `Arc::new(name.to_owned())` grows with the sources. -/
def perSourceNames (q : Installed) (sources : Nat) : TimeM (List String) :=
  ⟨List.replicate (sources + 1) q.name, 0, 2 * (sources + 1)⟩

theorem mutant_per_source_name_grows :
    (perSourceNames (install "AccountRead").val 3).allocs
      ≠ (perSourceNames (install "AccountRead").val 0).allocs := by
  decide

/-- Without the key comparison any record answers for any key: an object
sealed under one package passes under a package whose full check fails. -/
def anyRecordVerifies (verify : Nat → Bool) (r : SealRecord) (key : Nat) : Bool :=
  r.verified.isSome || verify key

theorem mutant_any_record_accepts_a_foreign_key :
    let verify := fun k => k == 1
    SealSound verify (sealedUnder 1) ∧
      anyRecordVerifies verify (sealedUnder 1) 2
        ≠ (verifiesUnder verify (sealedUnder 1) 2).val.1 := by
  refine ⟨sealed_under_sound _ 1 rfl, by decide⟩

/-- Recording a failed check would let a later read skip a failing transcript. -/
def recordFailures (r : SealRecord) (key : Nat) : SealRecord :=
  if r.verified = some key then r else ⟨some key⟩

theorem mutant_record_failure_breaks_soundness :
    ¬ SealSound (fun k => k == 1) (recordFailures ⟨none⟩ 2) := by
  intro h
  exact absurd (h 2 rfl) (by decide)

end CanonicalPointRead
