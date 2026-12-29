/-
Why a session opened by an access token acts only as its principal and
only for the purpose its token names.

Conformance: `admitsVector` is the exact table of `PurposeId::admits` over
unbound, first and second purposes, bound against acting. The worth-sso
suite (`crates/worth-sso/tests/suite/formal_vectors.rs`) parses the list
from this file and compares it with production, and `admits_vector` proves
the model produces the same table.
-/

/- Assumptions & Code-Path Map
System guarantee: whatever a token's session is permitted is permitted by
an allow its active principal holds that is unbound or bound to exactly
the token's purpose, against no deny that principal holds, and the session
acts for the token's purpose and no other
(`token_purpose_refines_principal`); an allow bound to another purpose
opens nothing (`another_purpose_opens_nothing`).

Assumptions:
  A1 A caller is admitted only while its token is unexpired, its family
     active and its principal key names an active principal, and it acts
     for the purpose its claims name: `SsoAuthenticator::verify`
     (crates/worth-sso/src/identity/authenticator.rs) and `active`
     (crates/worth-http/src/admission.rs), whose session takes the
     caller's purpose in `WorthHttpServer` (crates/worth-http/src/server.rs).
     Mutants: the standing check dropped, the purpose not carried.
  A2 An unbound allow applies to every purpose and a bound one only to
     exactly its purpose: `PurposeId::admits`
     (crates/worth-authz/src/facts/purpose.rs). Mutant: a bound allow
     opens for any declared purpose.
  A3 A deny applies whatever purpose is declared: `Grant::applies_to`
     (crates/worth-authz/src/facts/grant.rs). Mutant: a purpose lifts a
     deny.
  A4 The token's claims are the ones its issuer signed (HybridSig.lean).
  Reachability: `token_session_is_reachable` opens a bound allow for a
  token naming its purpose; `admitsVector` is the production table.

Modeled Rust paths: crates/worth-sso/src/identity/authenticator.rs,
  crates/worth-http/src/admission.rs, crates/worth-authz/src/facts/purpose.rs,
  crates/worth-authz/src/facts/grant.rs.

Unmodeled Rust paths: which scopes a client may ask and the purpose they
  name (`OidcClient::purpose_of`, crates/worth-sso/src/oidc/client.rs, tested
  by the worth-sso suite), relationship paths and delegation in worth-authz
  (authz/RebacReachability.lean), grant windows and emergency branches.

Rust witnesses:
  crates/worth-sso/tests/suite/formal_vectors.rs::a_purpose_admits_what_the_lean_model_admits
-/

namespace PurposeAttenuation

/-- Whether something bound to `bound` applies to a caller acting for `acting`. -/
def admits (bound acting : Option Nat) : Bool :=
  match bound with
  | none => true
  | some purpose => acting == some purpose

inductive Effect where
  | allow
  | deny
  deriving DecidableEq, Repr

structure Grant where
  holder : Nat
  target : Nat
  effect : Effect
  purpose : Option Nat
  deriving DecidableEq, Repr

/-- A deny applies whatever purpose is declared; an allow only as `admits` says. -/
def appliesTo (grant : Grant) (acting : Option Nat) : Bool :=
  grant.effect == .deny || admits grant.purpose acting

/-- Whether `principal`, acting for `acting`, holds an applicable allow on
`target` and no applicable deny. -/
def permits (grants : List Grant) (principal : Nat) (acting : Option Nat) (target : Nat) : Bool :=
  let applies (effect : Effect) (grant : Grant) : Bool :=
    grant.holder == principal && grant.target == target && grant.effect == effect &&
      appliesTo grant acting
  grants.any (applies .allow) && !grants.any (applies .deny)

inductive Standing where
  | active
  | suspended
  | deactivated
  deriving DecidableEq, Repr

structure Claims where
  principalKey : Nat
  purpose : Option Nat
  expiresAt : Nat

structure Caller where
  principal : Nat
  purpose : Option Nat
  deriving DecidableEq

/-- The session a token's claims open, if any: unexpired, of an active
family, naming an active principal, acting for the claimed purpose. -/
def callerOf (resolve : Nat → Option (Nat × Standing)) (claims : Claims) (now : Nat)
    (familyActive : Bool) : Option Caller :=
  if claims.expiresAt ≤ now then none
  else if !familyActive then none
  else
    match resolve claims.principalKey with
    | some (principal, standing) =>
      if standing = .active then some { principal := principal, purpose := claims.purpose }
      else none
    | none => none

theorem token_purpose_refines_principal {resolve : Nat → Option (Nat × Standing)}
    {claims : Claims} {now : Nat} {familyActive : Bool} {caller : Caller}
    {grants : List Grant} {target : Nat}
    (admitted : callerOf resolve claims now familyActive = some caller)
    (permitted : permits grants caller.principal caller.purpose target = true) :
    resolve claims.principalKey = some (caller.principal, .active) ∧
    caller.purpose = claims.purpose ∧
    (∃ grant ∈ grants, grant.holder = caller.principal ∧ grant.target = target ∧
      grant.effect = .allow ∧ (grant.purpose = none ∨ grant.purpose = claims.purpose)) ∧
    ∀ grant ∈ grants, grant.holder = caller.principal → grant.target = target →
      grant.effect ≠ .deny := by
  simp only [callerOf] at admitted
  split at admitted
  · simp at admitted
  split at admitted
  · simp at admitted
  split at admitted
  · rename_i principal standing found
    split at admitted
    · rename_i isActive
      simp only [Option.some.injEq] at admitted
      subst admitted isActive
      simp only [permits, Bool.and_eq_true, List.any_eq_true, Bool.not_eq_true',
        List.any_eq_false, beq_iff_eq, appliesTo, Bool.or_eq_true, admits] at permitted
      obtain ⟨⟨grant, member, ⟨⟨⟨holder, aimed⟩, allow⟩, applies⟩⟩, denies⟩ := permitted
      refine ⟨found, rfl, ⟨grant, member, holder, aimed, allow, ?_⟩, ?_⟩
      · rcases applies with deny | bound
        · rw [allow] at deny; cases deny
        · cases h : grant.purpose with
          | none => exact Or.inl rfl
          | some purpose =>
            rw [h] at bound
            simp only [beq_iff_eq] at bound
            exact Or.inr bound.symm
      · intro other member' holder' aimed' deny
        have := denies other member'
        simp_all
    · simp at admitted
  · simp at admitted

/-- A session acts for exactly the purpose its token's claims name. -/
theorem caller_acts_for_its_token {resolve : Nat → Option (Nat × Standing)}
    {claims : Claims} {now : Nat} {familyActive : Bool} {caller : Caller}
    (admitted : callerOf resolve claims now familyActive = some caller) :
    caller.purpose = claims.purpose := by
  simp only [callerOf] at admitted
  split at admitted
  · simp at admitted
  split at admitted
  · simp at admitted
  split at admitted
  · split at admitted
    · simp only [Option.some.injEq] at admitted
      rw [← admitted]
    · simp at admitted
  · simp at admitted

/-- An allow bound to a purpose other than the token's opens nothing. -/
theorem another_purpose_opens_nothing {resolve : Nat → Option (Nat × Standing)}
    {claims : Claims} {now : Nat} {familyActive : Bool} {caller : Caller}
    {grant : Grant} {purpose : Nat}
    (admitted : callerOf resolve claims now familyActive = some caller)
    (allow : grant.effect = .allow) (bound : grant.purpose = some purpose)
    (other : claims.purpose ≠ some purpose) :
    permits [grant] caller.principal caller.purpose grant.target = false := by
  have acting := caller_acts_for_its_token admitted
  cases grant with
  | mk holder target effect bound' =>
    simp only at allow bound
    subst allow bound
    simp only [permits, appliesTo, admits, acting, List.any_cons, List.any_nil]
    have foreign : (claims.purpose == some purpose) = false := beq_eq_false_iff_ne.mpr other
    have allowIsNotDeny : (Effect.allow == Effect.deny) = false := rfl
    simp only [foreign, allowIsNotDeny, Bool.or_false, Bool.and_false, Bool.false_and]

/-- A token naming a purpose opens an allow bound to it. -/
theorem token_session_is_reachable :
    callerOf (fun key => if key = 7 then some (1, .active) else none)
      { principalKey := 7, purpose := some 3, expiresAt := 10 } 5 true =
        some { principal := 1, purpose := some 3 } ∧
    permits [{ holder := 1, target := 2, effect := .allow, purpose := some 3 }] 1 (some 3) 2 =
      true := by
  decide

/-- Bound in order none, first, second; acting in the same order, row by row. -/
def admitsVector : Array UInt8 :=
  #[1,1,1, 0,1,0, 0,0,1]

theorem admits_vector :
    (([none, some 1, some 2] : List (Option Nat)).flatMap fun bound =>
      ([none, some 1, some 2] : List (Option Nat)).map fun acting =>
        if admits bound acting then (1 : UInt8) else 0) = admitsVector.toList := by
  decide

end PurposeAttenuation
