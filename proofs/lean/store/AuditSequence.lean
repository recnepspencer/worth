/- Assumptions & Code-Path Map
System guarantee: witnessed_sequence binds the exact ordered publication
sequence and count, independent of archive segmentation (compose).
Assumptions: injective is a model assumption on the combined record/link
commitment, not a cryptographic theorem. Independent endpoint and count
comparison: worth-devtools/src/audit.rs AuditVerifier.verify. Original bytes
and gap-free positions: worth-store/src/archive/chain.rs VerifiedChain.extend
and worth-relational/src/home/blob_gc.rs Reachability.logged.
Modeled paths: worth-id/src/audit.rs AuditStream.link, framing length modeled
as a Nat denoting its u64 LE field. Omitted previous and dropped length are
mutated. The Bank conformance test binds both optional account suffixes and
the linked digests of the complete original payloads at 29 and 30.
Unmodeled: SHA-256, Ed25519, deployment custody, semantic replay and I/O.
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

def metaVector : Body := [160, 204, 105, 67, 177, 140, 134, 254, 110, 138, 45, 89, 0, 0, 0, 0, 64, 66, 15, 0, 0, 0, 0, 0, 8, 0, 0, 0, 116, 114, 97, 110, 115, 102, 101, 114, 0, 0, 0, 0, 0, 0, 0, 0, 0]
def suffixVector : Body := [1, 160, 204, 105, 67, 177, 140, 134, 254, 110, 138, 45, 89, 0, 0, 0, 0, 64, 66, 15, 0, 0, 0, 0, 0, 8, 0, 0, 0, 116, 114, 97, 110, 115, 102, 101, 114, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
def payload29 : Body := [89, 75, 154, 136, 11, 98, 33, 128, 64, 66, 15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0,
  0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 1, 201, 255, 255, 255, 255, 255, 255, 255, 254, 255, 255, 255, 10, 0, 0, 0, 0, 0, 0,
  0, 0, 0, 0, 0, 1, 0, 0, 0, 251, 255, 255, 255, 155, 182, 109, 188, 124, 181, 145, 51, 0, 0, 0, 0, 0, 0, 1, 12, 0, 0, 0,
  10, 251, 255, 255, 255, 155, 182, 109, 188, 124, 181, 145, 51, 0, 0, 0, 0, 10, 160, 204, 105, 67, 76, 227, 36, 9, 90, 192, 15, 87, 0, 0,
  0, 0, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 9, 64, 201, 162, 3, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 9,
  64, 66, 15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 217, 255, 255, 255, 255, 255,
  255, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
  0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0, 2, 1, 0, 0, 0, 0, 0, 0, 0, 1, 217, 255, 255, 255, 255, 255, 255, 255, 0,
  0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
  0, 0, 0, 0, 0, 1, 6, 0, 0, 0, 2, 144, 208, 3, 0, 0, 0, 0, 0, 2, 0, 135, 147, 3, 0, 0, 0, 0, 2, 5, 0, 0,
  0, 0, 0, 0, 0, 2, 32, 0, 0, 0, 0, 0, 0, 0, 2, 128, 195, 201, 1, 0, 0, 0, 0, 2, 0, 210, 73, 107, 0, 0, 0, 0,
  1, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 1, 0, 0, 0, 0, 0, 0, 0, 7, 99, 0, 0, 0, 248, 154, 245, 178, 108, 31, 228,
  25, 160, 204, 105, 67, 76, 227, 36, 9, 90, 192, 15, 87, 0, 0, 0, 0, 251, 255, 255, 255, 155, 182, 109, 188, 124, 181, 145, 51, 0, 0, 0,
  0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 64, 66, 15, 0, 0, 0, 0,
  0, 64, 201, 162, 3, 0, 0, 0, 0, 15, 0, 0, 0, 115, 101, 97, 108, 101, 100, 32, 105, 110, 99, 105, 100, 101, 110, 116, 24, 48, 173, 181,
  119, 88, 222, 224, 231, 152, 96, 199, 66, 146, 22, 198, 159, 166, 232, 113, 122, 156, 121, 30, 197, 117, 111, 206, 142, 91, 73, 4, 0, 0, 0, 0,
  0, 0]
def payload30 : Body := [89, 75, 154, 136, 11, 98, 33, 128, 64, 66, 15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0,
  0, 0, 0, 0, 10, 0, 0, 0, 0, 187, 39, 236, 192, 37, 173, 141, 229, 139, 40, 202, 102, 158, 243, 113, 98, 211, 189, 212, 15, 0, 0, 0,
  0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 187, 39, 236,
  192, 37, 173, 141, 229, 139, 40, 202, 102, 158, 243, 113, 98, 211, 189, 212, 15, 0, 0, 0, 0, 112, 89, 245, 33, 0, 0, 0, 0, 0, 0, 0,
  0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 3, 0, 0, 0, 10, 251, 244, 151, 141, 252, 164, 55, 199, 33, 144, 118, 18, 0, 0, 0,
  0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 1, 60, 0, 0, 0, 0, 0, 0, 0, 0, 187, 39, 236, 192, 37, 173, 141, 229, 139, 40, 202, 102,
  158, 243, 113, 98, 211, 189, 212, 15, 0, 0, 0, 0, 58, 27, 216, 42, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
  0, 0, 1, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 187, 39, 236, 192, 37, 173, 141, 229, 139, 40, 202, 102, 158, 243, 113,
  98, 211, 189, 212, 15, 0, 0, 0, 0, 191, 197, 177, 62, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1,
  1, 0, 0, 0, 10, 251, 244, 151, 141, 252, 164, 55, 199, 33, 144, 118, 18, 0, 0, 0, 0, 0, 187, 39, 236, 192, 37, 173, 141, 229, 139, 40,
  202, 102, 158, 243, 113, 98, 211, 189, 212, 15, 0, 0, 0, 0, 37, 111, 222, 89, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
  0, 0, 1, 0, 1, 3, 0, 0, 0, 10, 251, 244, 151, 141, 252, 164, 55, 199, 33, 144, 118, 18, 0, 0, 0, 0, 1, 7, 0, 0, 0, 0,
  0, 0, 0, 1, 60, 0, 0, 0, 0, 0, 0, 0, 0, 187, 39, 236, 192, 37, 173, 141, 229, 139, 40, 202, 102, 158, 243, 113, 98, 211, 189, 212,
  15, 0, 0, 0, 0, 62, 0, 113, 96, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0,
  1, 7, 0, 0, 0, 0, 0, 0, 0, 0, 187, 39, 236, 192, 37, 173, 141, 229, 139, 40, 202, 102, 158, 243, 113, 98, 211, 189, 212, 15, 0, 0,
  0, 0, 85, 61, 235, 125, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0, 1, 60, 0,
  0, 0, 0, 0, 0, 0, 0, 192, 255, 255, 255, 255, 255, 255, 255, 139, 40, 202, 102, 158, 243, 113, 98, 211, 189, 212, 15, 0, 0, 0, 0, 0,
  0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 0, 0, 0, 2, 187, 39, 236, 192, 37,
  173, 141, 229, 2, 10, 0, 0, 0, 0, 0, 0, 0, 0, 193, 255, 255, 255, 255, 255, 255, 255, 139, 40, 202, 102, 158, 243, 113, 98, 211, 189, 212,
  15, 0, 0, 0, 0, 229, 67, 18, 229, 251, 244, 151, 141, 252, 164, 55, 199, 33, 144, 118, 18, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0,
  0, 194, 255, 255, 255, 255, 255, 255, 255, 251, 244, 151, 141, 252, 164, 55, 199, 33, 144, 118, 18, 0, 0, 0, 0, 229, 67, 18, 229, 139, 40, 202,
  102, 158, 243, 113, 98, 211, 189, 212, 15, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 7, 0, 0, 0,
  0, 0, 0, 0, 60, 0, 0, 0, 0, 0, 0, 0, 7, 14, 0, 0, 0, 112, 97, 103, 101, 32, 116, 104, 101, 32, 111, 119, 110, 101, 114, 24,
  48, 173, 181, 119, 88, 222, 224, 231, 152, 96, 199, 66, 146, 22, 198, 159, 166, 232, 113, 122, 156, 121, 30, 197, 117, 111, 206, 142, 91, 73, 4, 1,
  160, 204, 105, 67, 177, 140, 134, 254, 110, 138, 45, 89, 0, 0, 0, 0, 64, 66, 15, 0, 0, 0, 0, 0, 8, 0, 0, 0, 116, 114, 97, 110,
  115, 102, 101, 114, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]

def digestVector : Body := [79, 79, 15, 88, 99, 25, 188, 45, 172, 185, 180, 127, 50, 252, 103, 83, 59, 108, 29, 111, 86, 40, 204, 66, 3, 189, 171, 219, 165, 156, 169, 212, 210, 149, 214, 154, 107, 248, 2, 99, 199, 120, 37, 36, 194, 163, 207, 72, 31, 145, 58, 124, 111, 223, 81, 210, 41, 60, 152, 46, 51, 252, 53, 125]

set_option maxRecDepth 4096 in
theorem vector_conforms :
    frame payload29 = 514 :: payload29 ∧ frame payload30 = 818 :: payload30 ∧
    suffix none = [0,0,0,0,0,0] ∧ suffix (some metaVector) = suffixVector ∧
    frame (suffix (some metaVector)) = 51 :: suffixVector ∧
    roll (fun a p => a + p.length) 7 [suffix none, suffix (some metaVector)] = 66 := by
  decide

#print axioms witnessed_sequence
end AuditSequence
