/- Assumptions & Code-Path Map
System guarantee: shape_independent and single_projection reduce the checked
tree computation to a predicate on authored rows. GroupSum.group_range_eq_source
uses both on every reachable head.

Modeled Rust paths (crates/worth-relational/src unless qualified):
* crates/worth-schema/src/group.rs::contribution and
  crates/worth-relational/src/indexes/group.rs::collect_side see one complete live
  child per identity. Missing or mistyped fields fail before publication. Entity
  ids denote ranks in the full 128-bit tuple order.
* crates/worth-relational/src/indexes/ordered.rs::entity_bounds and
  IndexSet::group_total select both endpoints.
  crates/worth-ptree/src/query.rs::summarize combines leaves and covered subtrees.
  A Shape is the binary bracketing of those folds, including empty fragments. We
  allow even arbitrary permutations of entries across fragments.
* crates/worth-relational/src/indexes/group.rs::Measure::combine checks u64 and
  i128. None absorbs an overflow. The saturation mutant narrows a successful
  addition to i64.

Assumptions: the underlying PTree supplies its entries once, and its ordered
separators identify complete subtrees correctly. We model coverage by the
entries it denotes. No assumption about cancellation order or page occupancy.
Unmodeled Rust paths: separator search, balancing, page I/O and byte order,
dependency scheduling and failed stages. GroupSum models the successful feed
and typed wire, GroupPin the disclosure gate. GroupVectors exercises Rust.

Rust witnesses:
  crates/worth-home/tests/suite/formal_vectors/groups.rs::signed_group_cancellation_preserves_zero_members_and_wide_intermediates
-/

namespace GroupSum

abbrev Id := Fin (2^128)
abbrev Key := Id × Int × Id
abbrev Entry := Key × Int64
abbrev Measure := Nat × Int

structure Row where
  memberId : Id
  owner : Id
  bucket : Int
  amount : Int64
  scope : Nat
  memo : Nat := 0
  deriving DecidableEq

def project (r : Row) : Entry := ((r.owner, r.bucket, r.memberId), r.amount)

def keyLE (a b : Key) : Prop :=
  a.1 < b.1 ∨ (a.1 = b.1 ∧ (a.2.1 < b.2.1 ∨
    (a.2.1 = b.2.1 ∧ a.2.2 ≤ b.2.2)))

instance (a b : Key) : Decidable (keyLE a b) := by unfold keyLE; infer_instance

def inside (o : Id) (b : Int) (e : Entry) : Bool :=
  decide (keyLE (o, b, 0) e.1 ∧ keyLE e.1 (o, b, ⟨2^128 - 1, by decide⟩))

def matchesRow (o : Id) (b : Int) (r : Row) : Bool :=
  decide (r.owner = o ∧ r.bucket = b)

theorem interval_exact (o : Id) (b : Int) (r : Row) :
    inside o b (project r) = matchesRow o b r := by
  apply Bool.eq_iff_iff.mpr
  unfold inside matchesRow
  rw [decide_eq_true_eq, decide_eq_true_eq]
  simp only [keyLE, project, Fin.lt_def, Fin.le_def, Fin.ext_iff, Fin.val_zero]
  have bound := r.memberId.isLt
  omega

def source (rs : List Row) (o : Id) (b : Int) : Measure :=
  let live := rs.filter (matchesRow o b)
  (live.length, (live.map fun r => r.amount.toInt).sum)

def exactSum (xs : List Entry) : Measure :=
  (xs.length, (xs.map fun e => e.2.toInt).sum)

theorem single_projection (rs : List Row) (o : Id) (b : Int) :
    exactSum ((rs.map project).filter (inside o b)) = source rs o b := by
  have h : inside o b ∘ project = matchesRow o b := funext (interval_exact o b)
  simp [List.filter_map, h, exactSum, source, List.map_map]
  rfl

def envelope (m : Measure) : Prop :=
  -(m.1 : Int) * 9223372036854775808 ≤ m.2 ∧ m.2 ≤ (m.1 : Int) * 9223372036854775807

instance (m : Measure) : Decidable (envelope m) := by unfold envelope; infer_instance

theorem signed_envelope (xs : List Entry) : envelope (exactSum xs) := by
  induction xs with
  | nil => decide
  | cons x xs ih =>
    have lo := x.2.le_toInt
    have hi := x.2.toInt_lt
    simp only [envelope, exactSum, List.length_cons, List.map_cons, List.sum_cons] at *
    omega

def fits (m : Measure) : Prop :=
  m.1 < 2^64 ∧ -2^127 ≤ m.2 ∧ m.2 < 2^127

instance (m : Measure) : Decidable (fits m) := by unfold fits; infer_instance

theorem fits_of_length (xs : List Entry) (h : xs.length < 2^64) : fits (exactSum xs) := by
  have bounds := signed_envelope xs
  simp only [envelope, exactSum, fits] at *
  omega

def combine : Option Measure → Option Measure → Option Measure
  | some (n, x), some (m, y) =>
    let result := (n + m, x + y)
    if fits result then some result else none
  | _, _ => none

theorem combine_exact (xs ys : List Entry) (h : (xs ++ ys).length < 2^64) :
    combine (some (exactSum xs)) (some (exactSum ys)) = some (exactSum (xs ++ ys)) := by
  have ok := fits_of_length _ h
  simp only [exactSum, List.length_append, List.map_append, List.sum_append] at *
  simp only [combine, ok, ↓reduceIte]

def leaf : List Entry → Option Measure
  | [] => some (0, 0)
  | e :: es => combine (some (1, e.2.toInt)) (leaf es)

theorem leaf_exact (xs : List Entry) (h : xs.length < 2^64) :
    leaf xs = some (exactSum xs) := by
  induction xs with
  | nil => rfl
  | cons e es ih =>
    rw [leaf, ih (by simp only [List.length_cons] at h; omega)]
    simpa [exactSum] using combine_exact [e] es h

inductive Shape where
  | page
  | split (atIndex : Nat) (left right : Shape)

def fold (p : Entry → Bool) : Shape → List Entry → Option Measure
  | .page, xs => leaf (xs.filter p)
  | .split n l r, xs =>
    combine (fold p l (xs.take n)) (fold p r (xs.drop n))

theorem fold_exact (p : Entry → Bool) (s : Shape) (xs : List Entry) (h : xs.length < 2^64) :
    fold p s xs = some (exactSum (xs.filter p)) := by
  induction s generalizing xs with
  | page => exact leaf_exact _ (Nat.lt_of_le_of_lt (List.length_filter_le p xs) h)
  | split n l r il ir =>
    have hl : (xs.take n).length < 2^64 := by simp only [List.length_take]; omega
    have hr : (xs.drop n).length < 2^64 := by simp only [List.length_drop]; omega
    have parts : (xs.take n).filter p ++ (xs.drop n).filter p = xs.filter p := by
      rw [← List.filter_append, List.take_append_drop]
    have bound := Nat.lt_of_le_of_lt (List.length_filter_le p xs) h
    rw [fold, il _ hl, ir _ hr, combine_exact _ _ (by rw [parts]; exact bound), parts]

theorem sum_permutation {xs ys : List Entry} (perm : xs.Perm ys) :
    exactSum xs = exactSum ys := by
  have counts := perm.length_eq
  refine Prod.ext counts ?_
  change (xs.map fun e => e.2.toInt).sum = (ys.map fun e => e.2.toInt).sum
  clear counts
  induction perm with
  | nil => rfl
  | cons _ _ ih => simp only [List.map_cons, List.sum_cons, ih]
  | swap => simp only [List.map_cons, List.sum_cons]; omega
  | trans _ _ ih jk => exact ih.trans jk

theorem shape_independent (p : Entry → Bool) (l r : Shape) (xs ys : List Entry)
    (perm : xs.Perm ys) (h : xs.length < 2^64) : fold p l xs = fold p r ys := by
  rw [fold_exact _ _ _ h, fold_exact _ _ _ (by rwa [← perm.length_eq]),
      sum_permutation (perm.filter p)]

end GroupSum
