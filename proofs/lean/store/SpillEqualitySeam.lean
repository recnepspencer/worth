/-!
# A long field is compared as it is stored

A `Bytes` or `Text` field of sixteen kibibytes or more leaves its row for a
blob, and the row keeps a reference: the field's kind, the hash of its bytes
and their length. A row read back from disk holds only that reference. So
whether a write changes a row, and which of two concurrent writes a merge
keeps, must be decided from references alone, and must come out as it would
have from the bytes.

`classify_eq_iff_logical_eq` is the first: a field is classified the moment
it enters a row, so two stored fields are equal exactly when the fields
written were, whichever of them still holds its bytes.
`lww_canonical_image_comm_assoc_idemp` is the second: the last-writer-wins
law orders two writes by stamp, then by the bytes the codec writes for the
stored field, which name a reference and never what it refers to. The winner
is the same on every replica and in either merge direction, and choosing it
opens no blob.
-/

/- Assumptions & Code-Path Map
System guarantee: `classify_eq_iff_logical_eq` and
`lww_canonical_image_comm_assoc_idemp`.

Assumptions:
  A1 A reference names its bytes by a hash without collisions, SHA-256 over
     the whole content: `blob_ref`
     (crates/worth-relational/src/rows/spill.rs). `free`.
  A2 A field spills by its kind and length alone, at one threshold:
     `classify_spill` (crates/worth-relational/src/kernel/spill.rs), read by
     `disposition` (crates/worth-relational/src/rows/spill.rs). `spills`.
  A3 Every field an application or a producer writes is classified before a
     row holds it: `from_values` and `cell`
     (crates/worth-relational/src/rows/cell.rs). `put`.
  A4 The codec writes one image for one stored field, a spilled field as its
     reference: `StoredValueWire`
     (crates/worth-relational/src/rows/codec/wire.rs). The law compares those
     bytes; here they are a number, and `key` is one-to-one.
  A5 A stamp is a Lamport clock, compared before the image: `write`
     (crates/worth-relational/src/git/laws.rs).

Modeled Rust paths:
  - crates/worth-relational/src/rows/spill.rs (`disposition`, `resident`,
    `StoredValue`)
  - crates/worth-relational/src/rows/cell.rs (`cell`, `from_values`)
  - crates/worth-relational/src/git/laws.rs (`image`, `write`)

Unmodeled Rust paths:
  - The other merge laws. Counters and manual fields read inline values
    only, and an additive set orders its members by the same image:
    `members` (crates/worth-relational/src/git/laws.rs).
  - A field beyond the stored budget, which no row admits.

Conformance: crates/worth-relational/tests/suite/stored_value_conformance.rs
  replays `equalityVector` at the production threshold.

Rust witnesses:
  crates/worth-relational/tests/suite/stored_value_conformance.rs::stored_fields_are_equal_as_their_values_are_in_memory_or_out
-/

namespace SpillEqualitySeam

inductive Kind
  | bytes | text | other
deriving Repr, DecidableEq

/-- A field as its writer gave it. -/
structure Logical where
  kind : Kind
  content : List Nat
deriving Repr, DecidableEq

def spillable : Kind → Bool
  | .bytes | .text => true
  | .other => false

/-- A field spills when its kind can and it is at least `limit` bytes. -/
def spills (limit : Nat) (v : Logical) : Bool :=
  spillable v.kind && decide (limit ≤ v.content.length)

/-- What the codec writes for a stored field. A spilled field is its kind,
the hash of its bytes and their length. -/
inductive Image
  | inline (v : Logical)
  | spilled (kind : Kind) (id : Nat) (length : Nat)
deriving Repr, DecidableEq

/-- A stored field. A spilled one may still hold its bytes. -/
inductive Stored
  | inline (v : Logical)
  | resident (kind : Kind) (id : Nat) (length : Nat) (bytes : List Nat)
  | cold (kind : Kind) (id : Nat) (length : Nat)
deriving Repr, DecidableEq

def classify (limit : Nat) (hash : List Nat → Nat) (v : Logical) : Stored :=
  if spills limit v then .resident v.kind (hash v.content) v.content.length v.content else .inline v

/-- What a transaction hands the row for a field it was given. -/
def put (limit : Nat) (hash : List Nat → Nat) (v : Logical) : Stored := classify limit hash v

/-- A checkpoint and a reopen leave the reference and drop the bytes. -/
def evict : Stored → Stored
  | .resident kind id length _ => .cold kind id length
  | field => field

/-- Where a stored field is in its life. -/
inductive Residency
  | entered | sealed | reopened
deriving Repr, DecidableEq

def stored (at_ : Residency) (limit : Nat) (hash : List Nat → Nat) (v : Logical) : Stored :=
  match at_ with
  | .entered => put limit hash v
  | .sealed => classify limit hash v
  | .reopened => evict (classify limit hash v)

def image : Stored → Image
  | .inline v => .inline v
  | .resident kind id length _ => .spilled kind id length
  | .cold kind id length => .spilled kind id length

/-- Two stored fields are equal when their images are. -/
def storedEq (a b : Stored) : Bool := decide (image a = image b)

/-! ## Equality -/

theorem image_evict (field : Stored) : image (evict field) = image field := by
  cases field <;> rfl

theorem image_stored (at_ : Residency) (limit : Nat) (hash : List Nat → Nat) (v : Logical) :
    image (stored at_ limit hash v) =
      if spills limit v then .spilled v.kind (hash v.content) v.content.length else .inline v := by
  cases at_ <;> simp only [stored, put, image_evict, classify] <;> split <;> rfl

/-- Stored fields are equal exactly when the fields written were, across
every pair of residencies: just entered, sealed in memory, or read back
cold. -/
theorem classify_eq_iff_logical_eq (limit : Nat) (hash : List Nat → Nat)
    (free : ∀ a b, hash a = hash b → a = b) (first second : Residency) (a b : Logical) :
    storedEq (stored first limit hash a) (stored second limit hash b) = true ↔ a = b := by
  simp only [storedEq, decide_eq_true_eq, image_stored]
  constructor
  · intro same
    by_cases long : spills limit a = true <;> by_cases other : spills limit b = true
    · simp only [long, other, ite_true, Image.spilled.injEq] at same
      obtain ⟨kind, id, _⟩ := same
      cases a
      cases b
      simp only at kind id
      simp [kind, free _ _ id]
    · simp [long, other] at same
    · simp [long, other] at same
    · simp only [long, other, Bool.false_eq_true, ite_false, Image.inline.injEq] at same
      exact same
  · rintro rfl
    rfl

/-! ## Last writer wins -/

/-- One side of a merge: the stamp of its write and the field it holds. -/
structure Side where
  stamp : Nat
  value : Stored
deriving Repr, DecidableEq

/-- What of a side a replica that never loaded the blob can see. -/
structure Canon where
  stamp : Nat
  image : Image
deriving Repr, DecidableEq

def Side.canon (side : Side) : Canon := ⟨side.stamp, image side.value⟩

/-- The same side with its bytes out of memory. -/
def Side.evicted (side : Side) : Side := ⟨side.stamp, evict side.value⟩

/-- The tiebreak key of a stored field: its image, as the codec writes it. -/
def tieKey (key : Image → Nat) (field : Stored) : Nat := key (image field)

/-- The second write wins: its stamp is later, or the stamps tie and its
image is not the smaller. -/
def later (stamp key otherStamp otherKey : Nat) : Bool :=
  decide (stamp < otherStamp ∨ (stamp = otherStamp ∧ key ≤ otherKey))

/-- The law, over the sides a merge holds. -/
def win (key : Image → Nat) (a b : Side) : Side :=
  if later a.stamp (tieKey key a.value) b.stamp (tieKey key b.value) then b else a

/-- The law, over what every replica sees of them. -/
def winCanon (key : Image → Nat) (a b : Canon) : Canon :=
  if later a.stamp (key a.image) b.stamp (key b.image) then b else a

/-- The winner is decided from the images alone: the law has no bytes of a
spilled field to read, so it opens no blob. -/
theorem win_reads_images_alone (key : Image → Nat) (a b : Side) :
    (win key a b).canon = winCanon key a.canon b.canon := by
  by_cases won : later a.stamp (key (image a.value)) b.stamp (key (image b.value)) = true <;>
    simp [win, winCanon, tieKey, Side.canon, won]

/-- Dropping either side's bytes from memory changes nothing. -/
theorem win_ignores_residency (key : Image → Nat) (a b : Side) :
    (win key a.evicted b).canon = (win key a b).canon ∧
      (win key a b.evicted).canon = (win key a b).canon := by
  constructor <;> rw [win_reads_images_alone, win_reads_images_alone] <;>
    simp only [Side.canon, Side.evicted, image_evict]

theorem win_picks_a_side (key : Image → Nat) (a b : Side) : win key a b = a ∨ win key a b = b := by
  simp only [win]
  split
  · exact .inr rfl
  · exact .inl rfl

theorem winCanon_comm (key : Image → Nat) (free : ∀ a b, key a = key b → a = b) (a b : Canon) :
    winCanon key a b = winCanon key b a := by
  by_cases ab : later a.stamp (key a.image) b.stamp (key b.image) = true <;>
    by_cases ba : later b.stamp (key b.image) a.stamp (key a.image) = true <;>
    simp only [winCanon, ab, ba, ite_true, Bool.false_eq_true, ite_false]
  · simp only [later, decide_eq_true_eq] at ab ba
    obtain ⟨stamp, mine⟩ := a
    obtain ⟨other, theirs⟩ := b
    simp only at ab ba
    have stamps : stamp = other := by omega
    have keys : key mine = key theirs := by omega
    rw [stamps, free _ _ keys]
  · simp only [later, decide_eq_true_eq] at ab ba
    omega

theorem winCanon_assoc (key : Image → Nat) (a b c : Canon) :
    winCanon key (winCanon key a b) c = winCanon key a (winCanon key b c) := by
  by_cases ab : later a.stamp (key a.image) b.stamp (key b.image) = true <;>
    by_cases bc : later b.stamp (key b.image) c.stamp (key c.image) = true <;>
    by_cases ac : later a.stamp (key a.image) c.stamp (key c.image) = true <;>
    simp only [winCanon, ab, bc, ac, ite_true, Bool.false_eq_true, ite_false] <;>
    simp only [later, decide_eq_true_eq] at ab bc ac <;>
    omega

theorem winCanon_idem (key : Image → Nat) (a : Canon) : winCanon key a a = a := by
  simp only [winCanon, ite_self]

/-- The last-writer-wins law over stored fields is a function of their
images, whichever side still holds its bytes, picks one of its sides, and is
commutative, associative and idempotent. -/
theorem lww_canonical_image_comm_assoc_idemp (key : Image → Nat)
    (free : ∀ a b, key a = key b → a = b) :
    (∀ a b : Side, (win key a b).canon = winCanon key a.canon b.canon) ∧
      (∀ a b : Side, (win key a.evicted b).canon = (win key a b).canon ∧
        (win key a b.evicted).canon = (win key a b).canon) ∧
      (∀ a b : Side, win key a b = a ∨ win key a b = b) ∧
      (∀ a b : Canon, winCanon key a b = winCanon key b a) ∧
      (∀ a b c : Canon, winCanon key (winCanon key a b) c = winCanon key a (winCanon key b c)) ∧
      ∀ a : Canon, winCanon key a a = a :=
  ⟨win_reads_images_alone key, win_ignores_residency key, win_picks_a_side key,
    winCanon_comm key free, winCanon_assoc key, winCanon_idem key⟩

/-! ## Conformance -/

/-- The suite's fields, around a threshold of `limit` bytes: bytes one short
of it, bytes at it, other bytes at it, the first bytes again as text, bytes
one past it, and text one short. -/
def samples (limit : Nat) : List Logical :=
  [ ⟨.bytes, List.replicate (limit - 1) 1⟩, ⟨.bytes, List.replicate limit 1⟩,
    ⟨.bytes, List.replicate limit 2⟩, ⟨.text, List.replicate limit 1⟩,
    ⟨.bytes, List.replicate (limit + 1) 1⟩, ⟨.text, List.replicate (limit - 1) 1⟩ ]

/-- A hash good enough to tell the suite's fields apart. -/
def digest (content : List Nat) : Nat := content.foldl (fun sum byte => sum * 3 + byte) 0

def flag (yes : Bool) : Nat := if yes then 1 else 0

/-- Whether each field just written equals each field read back cold, row by
row. Then whether each spills, and whether its image is the same in memory
and read back cold. -/
def equalityVector : List Nat :=
  [ 1, 0, 0, 0, 0, 0,
    0, 1, 0, 0, 0, 0,
    0, 0, 1, 0, 0, 0,
    0, 0, 0, 1, 0, 0,
    0, 0, 0, 0, 1, 0,
    0, 0, 0, 0, 0, 1,
    0, 1, 1, 1, 1, 0,
    1, 1, 1, 1, 1, 1 ]

theorem equality_vector :
    ((samples 4).flatMap fun a => (samples 4).map fun b =>
        flag (storedEq (stored .entered 4 digest a) (stored .reopened 4 digest b))) ++
      (samples 4).map (fun v => flag (spills 4 v)) ++
      (samples 4).map (fun v =>
        flag (decide (image (stored .sealed 4 digest v) = image (stored .reopened 4 digest v)))) =
      equalityVector := by decide

end SpillEqualitySeam
