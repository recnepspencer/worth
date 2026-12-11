/- Assumptions & Code-Path Map
System guarantee: for a fixed parent and role, the preimage determines the
whole discriminator (column_exact). Its typed payload has bounded size
(payload_bound). Any permutation of the parts persists the same successor
list (successors_independent). split_vector_conforms witnesses a high byte
beyond the first word and pins the entire child preimage.

Modeled Rust paths in crates/worth-relational/src:
  schema/naming.rs NamingScheme::label frames the program, scheme, role
  namespace and fingerprint. Mutants omit a field or relax the column bound.
  naming/name.rs Grammar::mint binds the 32-byte parent and length-framed
  column. Mutants drop the parent, remove the length or truncate the column.
  naming/split.rs Naming::split sorts successors. Mutant keeps caller order.
Assumptions: canonical worth_value::encode_column bytes and fixed-width
little-endian fields, including the schema digest and wire tag supplied by
worth-value. The digest is deterministic (represented by a Nat in sort order).
Identity after hashing assumes SHA-256 collision resistance. The host suite
typed_splits replays splitVector against a real Draft::split_entity.
Unmodeled Rust paths: authorization, holder availability, commit fencing,
merge precedence, descendant disclosure, storage and SHA-256 itself.
-/

namespace TypedSplit

abbrev Bytes := List Nat

def leBytes (width n : Nat) : Bytes :=
  (List.range width).map fun i => (n / 256 ^ i) % 256

def frame (xs : Bytes) : Bytes := leBytes 8 xs.length ++ xs

def context (program scheme roles ty : Bytes) (version tag revision schema : Nat) : Bytes :=
  frame program ++ frame scheme ++ frame roles ++ frame ty ++
  leBytes 2 version ++ leBytes 2 tag ++ leBytes 2 revision ++ leBytes 8 schema

def child (base parent ctx column : Bytes) : Bytes :=
  base ++ parent ++ [1] ++ frame ctx ++ frame column

theorem column_exact (base parent ctx a b : Bytes)
    (h : child base parent ctx a = child base parent ctx b) : a = b := by
  unfold child at h
  have eq := List.append_cancel_left h
  have tail := congrArg (List.drop 8) eq
  simp [frame, leBytes] at tail
  exact tail

def allowed (size : Nat) : Bool := decide (size ≤ 4096)

theorem payload_bound (base parent ctx col : Bytes) (h : allowed col.length = true) :
    (child base parent ctx col).length ≤ base.length + parent.length + ctx.length + 4113 := by
  simp [allowed] at h
  simp [child, frame, leBytes]
  omega

def successors (mint : Bytes → Nat) (xs : List Bytes) : List Nat :=
  (xs.map mint).mergeSort (fun a b => decide (a ≤ b))

theorem successors_independent (mint : Bytes → Nat) (xs ys : List Bytes)
    (permutation : xs.Perm ys) : successors mint xs = successors mint ys := by
  let cmp := fun a b : Nat => decide (a ≤ b)
  have sorted (l : List Nat) : (l.mergeSort cmp).Pairwise (fun a b => cmp a b) :=
    List.pairwise_mergeSort (le := cmp) (by simp [cmp]; omega) (by simp [cmp]; omega) l
  exact List.Perm.eq_of_pairwise (le := fun a b => cmp a b)
    (by simp [cmp]; intros; omega) (sorted _) (sorted _)
    ((List.mergeSort_perm _ cmp).trans ((permutation.map mint).trans (List.mergeSort_perm _ cmp).symm))

def baseBytes : Bytes := [0, 246, 162, 117, 172, 139, 205, 108, 184, 244, 126, 77, 34, 26, 230, 104, 133, 51, 104, 110, 132, 188, 206, 23, 147, 9, 47, 239, 46, 96, 26, 17, 240, 252, 138, 169, 34, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]
def parentBytes : Bytes := [207, 253, 52, 23, 35, 202, 205, 113, 220, 78, 106, 5, 95, 42, 9, 141, 80, 180, 60, 203, 186, 31, 208, 100, 29, 88, 248, 168, 101, 43, 157, 135]
def exampleContext : Bytes := context [108, 111, 116, 46, 112, 108, 97, 110]
  [108, 111, 116, 46, 110, 97, 109, 101, 115] [108, 111, 116, 46, 114, 111, 108, 101, 115]
  [108, 111, 116, 46, 111, 114, 100, 105, 110, 97, 108] 2 7 3 5064810376058454409
def exampleColumn : Bytes := leBytes 8 6041190562699245449 ++ leBytes 16 (2^96 + 1)

def splitVector : Bytes := [
  0, 246, 162, 117, 172, 139, 205, 108, 184, 244, 126, 77, 34, 26, 230, 104, 133, 51, 104, 110,
  132, 188, 206, 23, 147, 9, 47, 239, 46, 96, 26, 17, 240, 252, 138, 169, 34, 0, 0, 0,
  0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 207, 253, 52, 23, 35, 202, 205,
  113, 220, 78, 106, 5, 95, 42, 9, 141, 80, 180, 60, 203, 186, 31, 208, 100, 29, 88, 248,
  168, 101, 43, 157, 135, 1, 83, 0, 0, 0, 0, 0, 0, 0, 8, 0, 0, 0, 0, 0,
  0, 0, 108, 111, 116, 46, 112, 108, 97, 110, 9, 0, 0, 0, 0, 0, 0, 0, 108, 111,
  116, 46, 110, 97, 109, 101, 115, 9, 0, 0, 0, 0, 0, 0, 0, 108, 111, 116, 46, 114,
  111, 108, 101, 115, 11, 0, 0, 0, 0, 0, 0, 0, 108, 111, 116, 46, 111, 114, 100, 105,
  110, 97, 108, 2, 0, 7, 0, 3, 0, 137, 65, 173, 215, 51, 210, 73, 70, 24, 0, 0,
  0, 0, 0, 0, 0, 137, 119, 33, 38, 207, 158, 214, 83, 1, 0, 0, 0, 0, 0, 0,
  0, 0, 0, 0, 0, 1, 0, 0, 0]

set_option maxRecDepth 4096 in
theorem split_vector_conforms :
    child baseBytes parentBytes exampleContext exampleColumn = splitVector ∧
    allowed 4096 = true ∧ allowed 4097 = false := by decide

end TypedSplit
