/- Assumptions & Code-Path Map
System guarantee: witnessed_sequence binds the exact ordered publication
sequence and count, independent of archive segmentation (compose).
Assumptions: injective is a model assumption on the combined record/link
commitment, not a cryptographic theorem. Independent endpoint and count
comparison: crates/worth-devtools/src/audit.rs AuditVerifier.verify. Original bytes
and gap-free positions: crates/worth-store/src/archive/chain.rs VerifiedChain.extend
and crates/worth-home/src/blob_gc.rs Reachability.logged.
Modeled paths: crates/worth-id/src/audit.rs AuditStream.link, framing length modeled
as a Nat denoting its u64 LE field. Omitted previous and dropped length are
mutated. The Bank conformance test binds both optional account suffixes
inside the commit operation (before the publication writes and effects) and
the linked digests of the complete original payloads at 29 and 30.
Unmodeled: SHA-256, Ed25519, deployment custody, semantic replay and I/O.

Rust witnesses:
  crates/worth-store/tests/suite/formal_vectors/audit.rs::audit_links_bind_optional_metadata_and_framed_original_bytes
-/
namespace AuditSequence

abbrev Body := List Nat
abbrev Hash := Nat → Body → Nat

def frame (p : Body) : Body := p.length :: p
def step (h : Hash) (prev : Nat) (p : Body) := h prev (frame p)

def roll (h : Hash) (seed : Nat) (xs : List Body) :=
  xs.foldl (step h) seed

def InjectiveLink (h : Hash) := ∀ a b x y, h a x = h b y → a = b ∧ x = y

theorem compose (h : Hash) (a : Nat) (xs ys : List Body) :
    roll h a (xs ++ ys) = roll h (roll h a xs) ys := by
  induction xs generalizing a with
  | nil => rfl
  | cons x xs ih => exact ih (step h a x)

theorem count_bound (base : Nat) (xs : List Body) :
    xs.foldl (fun pos _ => pos + 1) base = base + xs.length := by
  induction xs generalizing base with
  | nil => simp
  | cons x xs ih =>
    simp only [List.foldl_cons, List.length_cons, ih]
    omega

theorem exact_order (h : Hash) (inj : InjectiveLink h) (xs ys : List Body)
    (a b : Nat) (len : xs.length = ys.length)
    (same : roll h a xs = roll h b ys) : a = b ∧ xs = ys := by
  induction xs generalizing ys a b with
  | nil =>
    cases ys with
    | nil => exact ⟨same, rfl⟩
    | cons => simp at len
  | cons x xs ih =>
    cases ys with
    | nil => simp at len
    | cons y ys =>
      have ⟨heads, tails⟩ := ih ys (step h a x) (step h b y) (by simpa using len) same
      have ⟨seeds, bodies⟩ := inj a b (frame x) (frame y) heads
      simp [frame] at bodies
      exact ⟨seeds, by rw [tails, bodies.2]⟩

theorem witnessed_sequence (h : Hash) (inj : InjectiveLink h) (base seed : Nat)
    (xs ys : List Body)
    (endpoints : xs.foldl (fun n _ => n+1) base = ys.foldl (fun n _ => n+1) base)
    (trusted : roll h seed xs = roll h seed ys) :
    xs = ys ∧ xs.foldl (fun n _ => n+1) base - base = ys.length := by
  rw [count_bound, count_bound] at endpoints
  have len : xs.length = ys.length := by omega
  exact ⟨(exact_order h inj xs ys seed seed len trusted).2, by rw [count_bound]; omega⟩

def account (metadata : Option Body) : Body :=
  match metadata with
  | none => [0]
  | some bytes => 1 :: bytes

def suffix (metadata : Option Body) := account metadata ++ [0,0,0,0,0]

def metaVector : Body := [0, 160, 204, 105, 67, 177, 140, 134, 254, 110, 138, 45, 89, 0, 0, 0, 0, 64, 66, 15, 0, 0, 0, 0, 0, 8, 0, 0, 0, 116, 114, 97, 110, 115, 102, 101, 114, 0, 0, 0, 0, 0, 0, 0, 0, 0]
def suffixVector : Body := [1, 0, 160, 204, 105, 67, 177, 140, 134, 254, 110, 138, 45, 89, 0, 0, 0, 0, 64, 66, 15, 0, 0, 0, 0, 0, 8, 0, 0, 0, 116, 114, 97, 110, 115, 102, 101, 114, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
-- RootDelta::Transaction carries two publication writes after the first
-- commit and none after the second. These offsets locate the account tag.
def accountOffsets : Body := [355, 785]
def lengthVector : Body := [543, 845]
def digestVector : Body := [123, 142, 23, 191, 35, 234, 132, 133, 193, 182, 167, 39, 192, 97, 19, 174, 204, 240, 164, 146, 122, 157, 178, 124, 1, 156, 209, 143, 95, 66, 69, 115, 163, 174, 93, 117, 144, 64, 208, 11, 10, 201, 50, 184, 86, 140, 166, 243, 157, 61, 218, 181, 181, 177, 210, 101, 95, 218, 37, 255, 244, 56, 181, 61]

theorem vector_conforms :
    suffix none = [0,0,0,0,0,0] ∧ suffix (some metaVector) = suffixVector ∧
    frame (suffix (some metaVector)) = 52 :: suffixVector ∧
    roll (fun a p => a + p.length) 7 [suffix none, suffix (some metaVector)] = 67 := by
  decide

#print axioms witnessed_sequence
end AuditSequence
