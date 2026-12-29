/-
The four-inequality storage budget of `worth_store::StorageBudgetEnvelope`.

The envelope bounds resident frame bytes together with decoded node bytes,
pinned bytes, dirty bytes and the unflushed WAL tail. Rust computes every admission over `u64` with
`checked_add`; this model states the same check over `Nat`, proves that an
admission keeps all four inequalities, that a valid envelope always leaves
the frames that cannot be evicted (pinned or dirty) inside the cache, and
that the overflow guard never refuses an admission that fits.

Conformance: `admitsVector` and `validVector` are rows the worth-store suite
(`crates/worth-store/tests/suite/formal_vectors.rs`) parses from this file and
replays against `StorageBudgetEnvelope::new` and `StorageBudgetEnvelope::admits`;
`admits_vector_conforms` and `valid_vector_conforms` prove the model
produces the recorded answers.
-/

/- Assumptions & Code-Path Map
System guarantee: an admitted request keeps all four budget inequalities
(`admission_keeps_the_envelope`), unevictable frames fit the cache
(`unevictable_frames_fit_the_cache`), every shard holds a page
(`every_shard_holds_a_page`), and shards that each keep their slice keep the
whole cache's limit (`shard_slices_fit_the_cache`).

Assumptions:
  A1 Admission is the four `checked_add` comparisons, the first of which
     adds the request to the `checked_add` of frame and node bytes:
     `StorageBudgetEnvelope::admits` (crates/worth-store/src/cache/budget.rs).
  A2 Validity is decided once at construction: `StorageBudgetEnvelope::new`
     (crates/worth-store/src/cache/budget.rs).
  A3 Environment: `u64` overflow is refused by `checked_add`; the model
     works over `Nat`.
  A4 Pool geometry comes from StorageBudgetEnvelope::shard_count, checked by
     shardVector and the fixed-count mutant. Index metadata is outside the
     resident frame and decoded node accounting.
  Reachability: `admitsVector` and `validVector` contain admitted and refused
  rows, replayed by crates/worth-store/tests/suite/formal_vectors.rs.

Modeled Rust paths: crates/worth-store/src/cache/budget.rs.

Unmodeled Rust paths: how usage is measured and released by the frame cache
  (crates/worth-store/src/cache/**), shared cache pools across stores,
  eviction policy.

Rust witnesses:
  crates/worth-store/tests/suite/formal_vectors.rs::shard_geometry_matches_the_lean_vector
  crates/worth-store/tests/suite/formal_vectors.rs::envelope_validity_matches_the_lean_vector
  crates/worth-store/tests/suite/formal_vectors.rs::envelope_admission_matches_the_lean_vector
-/

namespace StoreBudgetEnvelope

/-- One more than the largest `u64`. -/
def word : Nat := 2 ^ 64
def shards (cache : Nat) : Nat := min 64 (max 4 (cache / 4194304))
def slotBytes : Nat := 4096

structure Envelope where
  cache : Nat
  pinned : Nat
  dirty : Nat
  walTail : Nat
  deriving DecidableEq

structure Usage where
  resident : Nat
  decoded : Nat
  pinned : Nat
  dirty : Nat
  walTail : Nat
  deriving DecidableEq

inductive Request where
  | resident (bytes : Nat)
  | decoded (bytes : Nat)
  | pin (bytes : Nat)
  | dirty (bytes : Nat)
  | walTail (bytes : Nat)

/-- `StorageBudgetEnvelope::new`: a page per shard, and room for clean frames. -/
def valid (e : Envelope) : Bool :=
  decide (65536 ≤ e.cache) && decide (e.pinned + e.dirty < word) &&
    decide (e.pinned + e.dirty ≤ e.cache)

/-- What a request adds to, and the limit it is checked against. -/
def terms (e : Envelope) (u : Usage) : Request → Nat × Nat × Nat
  | .resident bytes => (u.resident + u.decoded, bytes, e.cache)
  | .decoded bytes => (u.resident + u.decoded, bytes, e.cache)
  | .pin bytes => (u.pinned, bytes, e.pinned)
  | .dirty bytes => (u.dirty, bytes, e.dirty)
  | .walTail bytes => (u.walTail, bytes, e.walTail)

/-- `held.checked_add(more).is_some_and(|total| total <= limit)`. Where `held`
is itself a checked sum, its overflow is an overflow of the total. -/
def admits (e : Envelope) (u : Usage) (r : Request) : Bool :=
  match terms e u r with
  | (held, more, limit) => decide (held + more < word ∧ held + more ≤ limit)

def apply (u : Usage) : Request → Usage
  | .resident bytes => { u with resident := u.resident + bytes }
  | .decoded bytes => { u with decoded := u.decoded + bytes }
  | .pin bytes => { u with pinned := u.pinned + bytes }
  | .dirty bytes => { u with dirty := u.dirty + bytes }
  | .walTail bytes => { u with walTail := u.walTail + bytes }

/-- All four inequalities. -/
def Within (e : Envelope) (u : Usage) : Prop :=
  u.resident + u.decoded ≤ e.cache ∧ u.pinned ≤ e.pinned ∧ u.dirty ≤ e.dirty ∧ u.walTail ≤ e.walTail

/-- An admitted request keeps every inequality true. -/
theorem admission_keeps_the_envelope {e : Envelope} {u : Usage} {r : Request}
    (within : Within e u) (admitted : admits e u r = true) : Within e (apply u r) := by
  obtain ⟨hr, hp, hd, hw⟩ := within
  cases r <;> simp only [admits, terms] at admitted <;> have fits := of_decide_eq_true admitted <;>
    simp only [apply, Within] <;> refine ⟨?_, ?_, ?_, ?_⟩ <;> omega

/-- Frames that cannot be evicted (pinned or dirty) never fill a valid
envelope's cache, whatever the usage. -/
theorem unevictable_frames_fit_the_cache {e : Envelope} {u : Usage}
    (fits : valid e = true) (within : Within e u) : u.pinned + u.dirty ≤ e.cache := by
  simp only [valid, Bool.and_eq_true, decide_eq_true_eq] at fits
  obtain ⟨_, hp, hd, _⟩ := within
  omega

/-- Every shard of a valid envelope holds at least one full page slot. -/
theorem every_shard_holds_a_page {e : Envelope} (fits : valid e = true) :
    slotBytes ≤ e.cache / shards e.cache := by
  simp only [valid, Bool.and_eq_true, decide_eq_true_eq] at fits
  have pos : 0 < shards e.cache := by unfold shards; omega
  apply (Nat.le_div_iff_mul_le pos).mpr
  unfold shards slotBytes
  omega

/-- Bytes held over a list of shards. -/
def total : List Nat → Nat
  | [] => 0
  | held :: rest => held + total rest

theorem total_le {limit : Nat} : ∀ (held : List Nat), (∀ h ∈ held, h ≤ limit) →
    total held ≤ held.length * limit
  | [], _ => by simp [total]
  | h :: rest, each => by
    have first := each h (by simp)
    have others := total_le rest (fun x inRest => each x (by simp [inRest]))
    simp only [total, List.length_cons, Nat.succ_mul]
    omega

/-- When each shard keeps frames and nodes within its slice of the cache, all
of them together fit the cache, whichever homes they belong to. -/
theorem shard_slices_fit_the_cache {cache : Nat} {held : List Nat}
    (count : held.length = shards cache) (each : ∀ h ∈ held, h ≤ cache / shards cache) :
    total held ≤ cache := by
  have sum := total_le held each
  rw [count] at sum
  exact Nat.le_trans sum (Nat.mul_div_le cache (shards cache))

/-- With every value a `u64` (as in Rust), the overflow guard never refuses
an admission that fits its limit: refusal means a genuine overrun. -/
theorem refusal_is_an_overrun {e : Envelope} {u : Usage} {r : Request}
    (limits : e.cache < word ∧ e.pinned < word ∧ e.dirty < word ∧ e.walTail < word)
    (refused : admits e u r = false) :
    match terms e u r with
    | (held, more, limit) => limit < held + more := by
  obtain ⟨hc, hp, hd, hw⟩ := limits
  cases r <;> simp only [admits, terms] at refused ⊢ <;> have over := of_decide_eq_false refused <;>
    simp only [word] at * <;> omega

/-- Rows `cache, pinned, dirty, walTail, resident, decodedHeld, pinnedHeld,
dirtyHeld, tailHeld, kind (0 resident, 1 pin, 2 dirty, 3 walTail, 4 decoded),
bytes, admitted`. -/
def admitsVector : Array Nat :=
  #[65536, 16384, 16384, 4096, 0, 0, 0, 0, 0, 0, 65536, 1,
    65536, 16384, 16384, 4096, 1, 0, 0, 0, 0, 0, 65536, 0,
    65536, 16384, 16384, 4096, 0, 0, 16000, 0, 0, 1, 384, 1,
    65536, 16384, 16384, 4096, 0, 0, 16000, 0, 0, 1, 385, 0,
    65536, 16384, 16384, 4096, 0, 0, 0, 16384, 0, 2, 0, 1,
    65536, 16384, 16384, 4096, 0, 0, 0, 16384, 0, 2, 1, 0,
    65536, 16384, 16384, 4096, 0, 0, 0, 0, 4000, 3, 96, 1,
    65536, 16384, 16384, 4096, 0, 0, 0, 0, 4000, 3, 97, 0,
    18446744073709551615, 0, 0, 18446744073709551615, 18446744073709551615, 0, 0, 0, 0, 0, 1, 0,
    18446744073709551615, 0, 0, 18446744073709551615, 0, 0, 0, 0, 18446744073709551614, 3, 1, 1,
    18446744073709551615, 0, 0, 18446744073709551615, 0, 0, 0, 0, 18446744073709551615, 3, 1, 0,
    65536, 16384, 16384, 4096, 40000, 25536, 0, 0, 0, 0, 0, 1,
    65536, 16384, 16384, 4096, 40000, 25536, 0, 0, 0, 0, 1, 0,
    65536, 16384, 16384, 4096, 40000, 0, 0, 0, 0, 4, 25536, 1,
    65536, 16384, 16384, 4096, 40000, 0, 0, 0, 0, 4, 25537, 0,
    65536, 16384, 16384, 4096, 0, 65536, 0, 0, 0, 4, 1, 0,
    18446744073709551615, 0, 0, 18446744073709551615, 18446744073709551615, 1, 0, 0, 0, 4, 0, 0]

def request (kind bytes : Nat) : Request :=
  match kind with
  | 0 => .resident bytes
  | 1 => .pin bytes
  | 2 => .dirty bytes
  | 3 => .walTail bytes
  | _ => .decoded bytes

def admitsRow (row : List Nat) : Bool :=
  match row with
  | [c, p, d, w, ur, un, up, ud, uw, kind, bytes, expected] =>
    admits ⟨c, p, d, w⟩ ⟨ur, un, up, ud, uw⟩ (request kind bytes) == (expected == 1)
  | _ => false

/-- `flat` cut into rows of `width` (the last may be short). -/
def rowsWithin (width : Nat) : Nat → List Nat → List (List Nat)
  | 0, _ => []
  | fuel + 1, flat => if flat.isEmpty then [] else flat.take width :: rowsWithin width fuel (flat.drop width)

def rows (width : Nat) (flat : List Nat) : List (List Nat) :=
  rowsWithin width flat.length flat

set_option maxRecDepth 2048 in
theorem admits_vector_conforms :
    (rows 12 admitsVector.toList).all admitsRow = true := by decide

/-- Rows `cache, pinned, dirty, walTail, valid`. -/
def validVector : Array Nat :=
  #[65536, 0, 0, 0, 1,
    65535, 0, 0, 0, 0,
    65536, 32768, 32768, 0, 1,
    65536, 32768, 32769, 0, 0,
    18446744073709551615, 18446744073709551615, 1, 0, 0]

def validRow (row : List Nat) : Bool :=
  match row with
  | [c, p, d, w, expected] => valid ⟨c, p, d, w⟩ == (expected == 1)
  | _ => false

theorem valid_vector_conforms : (rows 5 validVector.toList).all validRow = true := by decide

/-- Rows of cache bytes and shard count, including both clamps. -/
def shardVector : Array Nat :=
  #[65536, 4, 20971519, 4, 20971520, 5, 67108864, 16, 536870912, 64, 18446744073709551615, 64]

def shardRow (row : List Nat) : Bool :=
  match row with
  | [cache, expected] => shards cache == expected
  | _ => false

theorem shard_vector_conforms : (rows 2 shardVector.toList).all shardRow = true := by decide

end StoreBudgetEnvelope
