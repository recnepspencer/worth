/-
Why a token verified under the hybrid-only policy carries both halves of
the hybrid signature, whichever one half an adversary has broken.

Conformance: `admissionVector` is the exact table of which token
algorithms each verifier policy lets through when every key verifies. The
worth-sso suite (`crates/worth-sso/tests/suite/algorithms.rs`) parses the
list from this file and compares it with production verifiers, and
`admission_vector` proves the model produces the same table.
-/

/- Assumptions & Code-Path Map
System guarantee: under the hybrid-only policy a token verifies exactly
when its header names the hybrid algorithm and both its ML-DSA-65 half and
its Ed25519 half verify (`hybrid_verify_conjunctive`), so an adversary who
breaks one half, whichever, forges nothing
(`a_broken_classical_half_forges_nothing`,
`a_broken_post_quantum_half_forges_nothing`).

Assumptions:
  A1 The hybrid signature is the ML-DSA-65 signature followed by the
     Ed25519 one, split at the ML-DSA-65 width, and both halves must
     verify: `HybridVerifyingKey::verifies_hybrid`
     (crates/worth-sso/src/keys/verifying.rs). Mutant: a disjunction for
     the conjunction.
  A2 The algorithm a header names picks the check, and a classical
     algorithm is let through only by a verifier that listed it:
     `HybridVerifyingKey::verify` (crates/worth-sso/src/keys/verifying.rs),
     `TokenPolicy` (crates/worth-sso/src/policy.rs). Mutants: a classical
     token let through on the hybrid-only policy, the listed-algorithm
     check dropped.
  A3 No header names an unsigned token: `TokenAlg` has no such variant and
     `TokenAlg::from_wire_name` (crates/worth-sso/src/policy.rs) knows only
     three names, so the model's algorithms are the only ones.
  A4 Each half's verifier is opaque (environment: the dual-adversary
     model; an adversary may make either half accept anything, never both).
  Reachability: `admissionVector` is the production table and the hybrid
  algorithm verifies under every policy.

Modeled Rust paths: crates/worth-sso/src/keys/verifying.rs,
  crates/worth-sso/src/policy.rs.

Unmodeled Rust paths: claims decoding, expiry and audience checks after the
  signature (crates/worth-sso/src/claims.rs), key rotation and retirement
  in the ring (crates/worth-sso/src/ring.rs), token framing
  (crates/worth-sso/src/framing.rs) and the algorithms themselves.

Rust witnesses:
  crates/worth-sso/tests/suite/algorithms.rs::each_policy_lets_through_the_algorithms_the_lean_model_does
-/

namespace HybridSig

/-- The classical algorithms a verifier may opt in to. -/
inductive InteropAlg where
  | edDsa
  | es256
  deriving DecidableEq, Repr

/-- Which algorithms a verifier lets through. -/
inductive TokenPolicy where
  | hybridPqOnly
  | interopAllowed (algs : List InteropAlg)
  deriving DecidableEq, Repr

/-- Every algorithm a token header can name. -/
inductive TokenAlg where
  | hybrid
  | interop (alg : InteropAlg)
  deriving DecidableEq, Repr

/-- Whether a signature verifies a message under one algorithm's key. -/
abbrev Verifier := List UInt8 → List UInt8 → Bool

/-- A ring key: its two hybrid halves and the classical keys attached to it. -/
structure Key where
  mlDsa65 : Verifier
  ed25519 : Verifier
  eddsaInterop : Option Verifier
  es256Interop : Option Verifier

/-- The width of an ML-DSA-65 signature, where the hybrid signature splits. -/
def mlDsa65Signature : Nat := 3309

def verifiesHybrid (key : Key) (signed signature : List UInt8) : Bool :=
  if signature.length < mlDsa65Signature then false
  else key.mlDsa65 signed (signature.take mlDsa65Signature) &&
    key.ed25519 signed (signature.drop mlDsa65Signature)

def interopKey (key : Key) : InteropAlg → Option Verifier
  | .edDsa => key.eddsaInterop
  | .es256 => key.es256Interop

def verifies (key : Key) (policy : TokenPolicy) (alg : TokenAlg)
    (signed signature : List UInt8) : Bool :=
  match alg, policy with
  | .hybrid, _ => verifiesHybrid key signed signature
  | .interop alg, .interopAllowed algs =>
    algs.contains alg && (interopKey key alg).elim false (fun v => v signed signature)
  | .interop _, .hybridPqOnly => false

theorem hybrid_verify_conjunctive (key : Key) (alg : TokenAlg) (signed signature : List UInt8) :
    verifies key .hybridPqOnly alg signed signature = true ↔
      alg = .hybrid ∧ mlDsa65Signature ≤ signature.length ∧
      key.mlDsa65 signed (signature.take mlDsa65Signature) = true ∧
      key.ed25519 signed (signature.drop mlDsa65Signature) = true := by
  cases alg with
  | interop a => simp [verifies]
  | hybrid =>
    simp only [verifies, verifiesHybrid]
    by_cases h : signature.length < mlDsa65Signature
    · simp only [h, ite_true, Bool.false_eq_true, false_iff]
      omega
    · simp [h, Nat.le_of_not_lt h]

/-- `key` once an adversary can make Ed25519 and every classical key
accept anything. -/
def classicalBroken (key : Key) (forged : Verifier) : Key :=
  { mlDsa65 := key.mlDsa65, ed25519 := forged, eddsaInterop := some forged,
    es256Interop := some forged }

/-- `key` once an adversary can make ML-DSA-65 accept anything. -/
def postQuantumBroken (key : Key) (forged : Verifier) : Key :=
  { mlDsa65 := forged, ed25519 := key.ed25519, eddsaInterop := key.eddsaInterop,
    es256Interop := key.es256Interop }

/-- An adversary who broke Ed25519 (and every classical key) still needs
the ML-DSA-65 half. -/
theorem a_broken_classical_half_forges_nothing (key : Key) (forged : Verifier)
    (alg : TokenAlg) (signed signature : List UInt8)
    (pq : key.mlDsa65 signed (signature.take mlDsa65Signature) = false) :
    verifies (classicalBroken key forged) .hybridPqOnly alg signed signature = false := by
  cases h : verifies (classicalBroken key forged) .hybridPqOnly alg signed signature
  · rfl
  · have := ((hybrid_verify_conjunctive _ _ _ _).mp h).2.2.1
    simp_all [classicalBroken]

/-- An adversary who broke ML-DSA-65 still needs the Ed25519 half. -/
theorem a_broken_post_quantum_half_forges_nothing (key : Key) (forged : Verifier)
    (alg : TokenAlg) (signed signature : List UInt8)
    (classical : key.ed25519 signed (signature.drop mlDsa65Signature) = false) :
    verifies (postQuantumBroken key forged) .hybridPqOnly alg signed signature = false := by
  cases h : verifies (postQuantumBroken key forged) .hybridPqOnly alg signed signature
  · rfl
  · have := ((hybrid_verify_conjunctive _ _ _ _).mp h).2.2.2
    simp_all [postQuantumBroken]

/-- A key all of whose halves and attached classical keys verify anything. -/
def everyKeyVerifies : Key :=
  { mlDsa65 := fun _ _ => true, ed25519 := fun _ _ => true,
    eddsaInterop := some (fun _ _ => true), es256Interop := some (fun _ _ => true) }

/-- The policies and algorithms of the conformance table, in its order. -/
def policies : List TokenPolicy :=
  [.hybridPqOnly, .interopAllowed [], .interopAllowed [.edDsa], .interopAllowed [.es256],
    .interopAllowed [.edDsa, .es256]]

def algs : List TokenAlg := [.hybrid, .interop .edDsa, .interop .es256]

/-- Rows are `policies`, columns `algs`; 1 where a genuine token verifies. -/
def admissionVector : Array UInt8 :=
  #[1,0,0, 1,0,0, 1,1,0, 1,0,1, 1,1,1]

theorem admission_vector :
    (policies.flatMap fun policy => algs.map fun alg =>
      if verifies everyKeyVerifies policy alg [] (List.replicate mlDsa65Signature 0)
      then (1 : UInt8) else 0) = admissionVector.toList := by
  simp only [policies, algs, verifies, verifiesHybrid, interopKey, everyKeyVerifies,
    List.length_replicate, Nat.lt_irrefl, ite_false, Bool.and_true, Option.elim,
    List.contains, List.elem, List.flatMap, List.map, List.flatten, List.append,
    admissionVector]
  decide

end HybridSig
