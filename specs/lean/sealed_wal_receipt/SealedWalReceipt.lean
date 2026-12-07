/-
The backend receipt of a sealed WAL frame reports the digest its encoder
sealed, instead of hashing the written frame a second time; and a commit's
recovery projection shares its data frames' bytes instead of copying them.

Mirrors
  workspaces/worth-store/crates/worth-store-physical-format/src/wal_frame/
    encode.rs     `EncodedWalFrameV1`, built only by `from_sealed`
                                                       -> `SealedFrame`
    assembly.rs   `SealedWalFrameV1::share`            -> `share`
  workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/
    artifact_tree/artifact_write_payload.rs
                  `ArtifactWritePayload::{raw, sealed_wal_frame, receipt_digest}`
                                                       -> `Payload`, `receiptDigest`
    artifact_tree/sealed_wal_frame_write.rs
                  `append_scheduled_wal_frame_at`, `write_scheduled_new_wal_frame`
                                                       -> `write`
  workspaces/worth-store/crates/worth-store/src/physical_runtime/
    work/execution/command/wal.rs
                  `wal_frame_completion_binding`       -> `bindingDigest`
    instance/executor/wal_append.rs, wal_segment_create.rs
                  the effect and its settlement digest -> `settles`
    durability/data/admitted_frame.rs
                  `BoundDataFrame::{shared_bytes, unseal}` (through
                  `SealedDataFrame::unseal`, `Arc::unwrap_or_clone`)
                                                       -> `Admitted`, `restamp`
    durability/wal/group_reservation/member_planning/recovery_projection.rs,
    durability/wal/group_reservation/member_planning.rs
                  projection frames share the admitted bytes; the projection
                  is dropped before an unbinding unseal
                                                       -> `projectShared`
  workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/
    frame.rs      `PersistedPhysicalRecoveryFrame::{new, shared}`, `frame_matches`
                                                       -> `projectCopied`, `projectShared`

Receipt. A sealed frame's digest is the hash of its bytes by construction:
only the sealer builds one, and its one allocation never changes. A write
payload is either raw bytes, hashed after the effect, or a sealed frame,
whose digest is carried. So every receipt reports the hash of exactly the
bytes written (`receipt_is_hash`); a sealed write and the raw write of the
same bytes leave the same bytes and the same receipt (`sealed_write_eq_raw`);
a raw payload's receipt is its own hash and cannot be chosen by the caller,
so frame-shaped or forged raw bytes are still hashed (`raw_receipt_iff`,
`forged_raw_differs`). The command binds the frame's sealed digest, and the
settlement compares it with the receipt: a sealed write settles exactly when
the old raw write of those bytes settled (`settlement_parity`), which is
always (`sealed_write_settles`).

Cost. The raw write hashed every frame byte once more after the effect; the
sealed write hashes none (`sealed_elides_one_pass`), at every frame size
(`elided_bytes_scale`). The maintenance frame path also dropped its own
rehash of the sealed frame before the command (`maintenance_passes`).

Projection. A projection frame built by sharing the admitted bytes is the
frame the copying constructor built, with the same checks
(`shared_eq_copied`), so its wire encoding and every digest over it are
unchanged (`shared_encoding_eq`). Unsealing a bound frame (rewriting its page
LSN and seal) while a projection still shares its bytes writes a private copy: the frame takes exactly the
restamped bytes either way (`restamp_value`) and the projection keeps the
bytes it was planned from (`restamp_keeps_projection`, `restamp_wf`); an
unshared frame is restamped in place (`unshared_restamp_copies_nothing`). Sharing saves one
frame allocation and one frame copy per data frame (`projection_saves_copy`).

Mutants. A payload that accepted a bare digest could report bytes that were
not written (`mutant_bare_digest_launders`); a restamp in place of a shared
cell changes the projection (`mutant_in_place_restamp_corrupts`); a sharing
constructor without `frame_matches` admits a frame the copying one refuses
(`mutant_unchecked_shared_admits_wrong_length`).
-/
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/wal_frame/encode.rs:63-96 sha256:4ce740788390e19c9b1a350bf0b9354a9e8f71f195df893b5fca53fcb9af12e1
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/wal_frame/assembly.rs:132-136 sha256:e99952ec15353a97f7a3620f92f5058b44f619ede61899fea6aa27b617e3c39a
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/artifact_tree/artifact_write_payload.rs:15-56 sha256:b95b3af77ddf4cf55ab2230296e6e8ffec2576dd29098d6ef1b95dfd217b3cc8
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/artifact_tree/sealed_wal_frame_write.rs:16-54 sha256:d261bd2bd94e449ea4a5333f56da2fef78d70fa133fbc31dbc82b0b962937cab
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/work/execution/command/wal.rs:75-89 sha256:a3e03100c39cfd6e06a8bf360acde0cacfd1fb1ff7b1dfcde5b836f019b79cd0
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/instance/executor/wal_append.rs:17-47 sha256:8bf2635a22600453c3fdbad3bdcc214ed33de95465f459208f4fa08181b95325
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/instance/executor/wal_segment_create.rs:17-47 sha256:3ef5bc87c24bec58feb1946992e67a814de92f9a56ce2fb888077fecdfdb4b5f
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/admitted_frame.rs:60-77 sha256:d78177054a344f7de720c2eb357cc81e6c70424056d870e686bebd806968d857
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/wal/group_reservation/member_planning/recovery_projection.rs:84-97 sha256:6f6691d87d1f7349db37017adb81d8862aeca70a4e969049935b12c891764c6f
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/wal/group_reservation/member_planning.rs:255-267 sha256:30fccd8b31ff42a5ef12945035e9edc9ce330328ee345f37d05edc816976957c
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/frame.rs:24-36 sha256:9f733ff2ea68e5a36144a1b074dd49275a1dd820e6ac491843dcf59fa9a95069
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/frame.rs:117-124 sha256:1f7840e0ea144443448c503836aef4b05a658aa3f8969f599e1af441ba552a83
import Std

namespace SealedWalReceipt

variable {B D : Type}

/-! ## Sealed frames and write payloads -/

/-- `EncodedWalFrameV1`: the sealer's bytes and the digest it computed over
them. Rust makes the constructor private to the sealer; here the field
`sealed` is that invariant. -/
structure SealedFrame (hash : List B → D) where
  bytes : List B
  digest : D
  sealed : digest = hash bytes

/-- `SealedWalFrameV1::share`: the one place a sealed frame is made. -/
def share (hash : List B → D) (bytes : List B) : SealedFrame hash :=
  ⟨bytes, hash bytes, rfl⟩

/-- `ArtifactWritePayload`: raw bytes, or a sealed frame. A caller cannot name
a digest. -/
inductive Payload (hash : List B → D) where
  | raw (bytes : List B)
  | sealed (frame : SealedFrame hash)

variable {hash : List B → D}

def Payload.bytes : Payload hash → List B
  | .raw bytes => bytes
  | .sealed frame => frame.bytes

/-- `receipt_digest`: computed after the effect for raw bytes, carried for a
sealed frame. -/
def receiptDigest : Payload hash → D
  | .raw bytes => hash bytes
  | .sealed frame => frame.digest

theorem receipt_is_hash (payload : Payload hash) :
    receiptDigest payload = hash payload.bytes := by
  cases payload with
  | raw bytes => rfl
  | sealed frame => exact frame.sealed

theorem sealed_receipt_eq_raw (frame : SealedFrame hash) :
    receiptDigest (Payload.sealed frame) = receiptDigest (Payload.raw (hash := hash) frame.bytes) := by
  simp [receiptDigest, frame.sealed]

/-- A raw payload reports a digest exactly when that digest is its hash. -/
theorem raw_receipt_iff (bytes : List B) (digest : D) :
    receiptDigest (Payload.raw (hash := hash) bytes) = digest ↔ hash bytes = digest :=
  Iff.rfl

/-- Raw bytes that differ from a sealed frame's under a hash that separates
them report their own digest, never the frame's. -/
theorem forged_raw_differs (frame : SealedFrame hash) (forged : List B)
    (separated : hash forged ≠ hash frame.bytes) :
    receiptDigest (Payload.raw (hash := hash) forged) ≠ frame.digest := by
  simpa [receiptDigest, frame.sealed] using separated

/-! ## The write effect and its settlement -/

/-- What a completed write leaves: the file bytes after it and the receipt
(offset, length, digest). -/
structure Written (B D : Type) where
  file : List B
  offset : Nat
  length : Nat
  digest : D

/-- The scheduled append (a new-file write is the append at offset 0 of an
empty file): the same effect for both payloads. -/
def write (file : List B) (payload : Payload hash) : Written B D :=
  ⟨file ++ payload.bytes, file.length, payload.bytes.length, receiptDigest payload⟩

theorem sealed_write_eq_raw (file : List B) (frame : SealedFrame hash) :
    write file (Payload.sealed frame) = write file (Payload.raw (hash := hash) frame.bytes) := by
  simp [write, Payload.bytes, sealed_receipt_eq_raw]

/-- `wal_frame_completion_binding`: the command binds the sealed digest. -/
def bindingDigest (frame : SealedFrame hash) : D := frame.digest

/-- Settlement accepts a completion whose receipt reports the bound digest. -/
def settles [DecidableEq D] (frame : SealedFrame hash) (written : Written B D) : Bool :=
  decide (written.digest = bindingDigest frame)

theorem settlement_parity [DecidableEq D] (file : List B) (frame : SealedFrame hash) :
    settles frame (write file (Payload.sealed frame))
      = settles frame (write file (Payload.raw (hash := hash) frame.bytes)) := by
  rw [sealed_write_eq_raw]

theorem sealed_write_settles [DecidableEq D] (file : List B) (frame : SealedFrame hash) :
    settles frame (write file (Payload.sealed frame)) = true := by
  simp [settles, write, receiptDigest, bindingDigest]

/-! ## Hash cost -/

/-- Bytes the backend hashes for one write. -/
def backendHashed : Payload hash → Nat
  | .raw bytes => bytes.length
  | .sealed _ => 0

/-- Full-frame hash passes after sealing, from command preparation through
the receipt, on the maintenance frame path. -/
def maintenancePassesBefore : Nat := 2  -- command rehash + backend receipt
def maintenancePassesAfter : Nat := 0

theorem sealed_elides_one_pass (frame : SealedFrame hash) :
    backendHashed (Payload.raw (hash := hash) frame.bytes)
      = backendHashed (Payload.sealed frame) + frame.bytes.length := by
  simp [backendHashed]

theorem elided_bytes_scale (first second : SealedFrame hash)
    (tenfold : second.bytes.length = 10 * first.bytes.length) :
    backendHashed (Payload.raw (hash := hash) second.bytes)
      = 10 * backendHashed (Payload.raw (hash := hash) first.bytes) := by
  simp [backendHashed, tenfold]

theorem maintenance_passes : maintenancePassesAfter + 2 = maintenancePassesBefore := rfl

theorem share_receipt (bytes : List B) :
    receiptDigest (Payload.sealed (share hash bytes)) = hash bytes := rfl

/-! ## Recovery projection frames -/

/-- A recovery projection frame: subject, declared length, bytes. -/
structure ProjectionFrame (B : Type) where
  subject : Nat
  length : Nat
  bytes : List B
deriving DecidableEq

/-- `frame_matches`: the declared length and the subject check. -/
def frameMatches (subjectOk : Nat → Nat → Bool) (subject length : Nat)
    (bytes : List B) : Bool :=
  bytes.length == length && subjectOk subject length

/-- `PersistedPhysicalRecoveryFrame::new`: check, then copy. A copy is the
same value. -/
def projectCopied (subjectOk : Nat → Nat → Bool) (subject length : Nat)
    (bytes : List B) : Option (ProjectionFrame B) :=
  if frameMatches subjectOk subject length bytes then
    some ⟨subject, length, bytes.map id⟩
  else none

/-- `PersistedPhysicalRecoveryFrame::shared`: the same check, no copy. -/
def projectShared (subjectOk : Nat → Nat → Bool) (subject length : Nat)
    (bytes : List B) : Option (ProjectionFrame B) :=
  if frameMatches subjectOk subject length bytes then
    some ⟨subject, length, bytes⟩
  else none

theorem shared_eq_copied (subjectOk : Nat → Nat → Bool) (subject length : Nat)
    (bytes : List B) :
    projectShared subjectOk subject length bytes
      = projectCopied subjectOk subject length bytes := by
  simp [projectShared, projectCopied]

/-- Any encoding (the WAL wire bytes, or a digest of them) of the shared
frame is that of the copied one. -/
theorem shared_encoding_eq {W : Type} (encode : Option (ProjectionFrame B) → W)
    (subjectOk : Nat → Nat → Bool) (subject length : Nat) (bytes : List B) :
    encode (projectShared subjectOk subject length bytes)
      = encode (projectCopied subjectOk subject length bytes) := by
  rw [shared_eq_copied]

/-! ## Copy-on-write restamp -/

/-- Byte cells, the admitted frame's cell, the projection's cell if one still
holds the frame's bytes, and the next fresh cell. -/
structure Mem (B : Type) where
  heap : Nat → List B
  next : Nat
  frame : Nat
  projection : Option Nat

/-- Every live cell was allocated before `next`. -/
def Mem.wf (m : Mem B) : Prop :=
  m.frame < m.next ∧ ∀ c, m.projection = some c → c < m.next

def store (heap : Nat → List B) (cell : Nat) (bytes : List B) : Nat → List B :=
  fun c => if c = cell then bytes else heap c

/-- `unseal` through `Arc::unwrap_or_clone`: a frame whose cell the projection
shares is stamped into a fresh private cell; an unshared one in place. -/
def restamp (stamp : List B → List B) (m : Mem B) : Mem B :=
  if m.projection = some m.frame then
    { m with heap := store m.heap m.next (stamp (m.heap m.frame)),
             next := m.next + 1, frame := m.next }
  else
    { m with heap := store m.heap m.frame (stamp (m.heap m.frame)) }

/-- The frame holds exactly the restamped bytes, shared or not. -/
theorem restamp_value (stamp : List B → List B) (m : Mem B) :
    (restamp stamp m).heap (restamp stamp m).frame = stamp (m.heap m.frame) := by
  unfold restamp; split <;> simp [store]

/-- The projection keeps the bytes it was planned from. -/
theorem restamp_keeps_projection (stamp : List B → List B) (m : Mem B) (wf : m.wf)
    (cell : Nat) (held : m.projection = some cell) :
    (restamp stamp m).projection = some cell
      ∧ (restamp stamp m).heap cell = m.heap cell := by
  obtain ⟨_, live⟩ := wf
  have below := live cell held
  unfold restamp
  split
  · next shared =>
    refine ⟨held, ?_⟩
    simp [store, Nat.ne_of_lt below]
  · next unshared =>
    refine ⟨held, ?_⟩
    have : cell ≠ m.frame := fun same => unshared (same ▸ held)
    simp [store, this]

theorem restamp_wf (stamp : List B → List B) (m : Mem B) (wf : m.wf) :
    (restamp stamp m).wf := by
  obtain ⟨frame, live⟩ := wf
  unfold restamp Mem.wf
  split
  · exact ⟨Nat.lt_succ_self _, fun c held => Nat.lt_succ_of_lt (live c held)⟩
  · exact ⟨frame, live⟩

/-- Without a projection share, the restamp allocates nothing. -/
theorem unshared_restamp_copies_nothing (stamp : List B → List B) (m : Mem B)
    (unshared : m.projection ≠ some m.frame) :
    (restamp stamp m).next = m.next ∧ (restamp stamp m).frame = m.frame := by
  simp [restamp, unshared]

/-- Why the copy: writing a shared cell in place would change the
projection's bytes whenever the stamp changes them. -/
theorem in_place_would_corrupt (stamp : List B → List B) (m : Mem B)
    (shared : m.projection = some m.frame) (changes : stamp (m.heap m.frame) ≠ m.heap m.frame) :
    ∀ cell, m.projection = some cell →
      store m.heap m.frame (stamp (m.heap m.frame)) cell ≠ m.heap cell := by
  intro cell held
  have same : cell = m.frame := Option.some.inj (held.symm.trans shared)
  subst same
  simpa [store] using changes

/-- Frame allocations and frame bytes copied per data frame for the
projection: the copying constructor allocates and copies once; sharing does
neither, and planning drops the projection before the unbinding restamp, so
no copy-on-write copy replaces it. -/
def projectionCost (sharing : Bool) (frame : Nat) : Nat × Nat :=
  if sharing then (0, 0) else (1, frame)

theorem projection_saves_copy (frame : Nat) :
    (projectionCost true frame).1 + 1 = (projectionCost false frame).1
    ∧ (projectionCost true frame).2 + frame = (projectionCost false frame).2 := by
  simp [projectionCost]

/-! ## Mutants -/

/-- A payload that let a caller name a bare digest. -/
inductive TrustingPayload (B D : Type) where
  | raw (bytes : List B)
  | claimed (bytes : List B) (digest : D)

def trustingReceipt (hash : List B → D) : TrustingPayload B D → D
  | .raw bytes => hash bytes
  | .claimed _ digest => digest

def trustingBytes : TrustingPayload B D → List B
  | .raw bytes => bytes
  | .claimed bytes _ => bytes

/-- Trusting a bare digest lets a receipt report bytes that were not
written. -/
theorem mutant_bare_digest_launders :
    ∃ payload : TrustingPayload Nat Nat,
      trustingReceipt List.length payload ≠ List.length (trustingBytes payload) :=
  ⟨.claimed [] 1, by decide⟩

/-- Restamping a shared cell in place changes the projection's bytes. -/
theorem mutant_in_place_restamp_corrupts :
    ∃ m : Mem Nat, m.projection = some m.frame
      ∧ store m.heap m.frame ((fun bytes => 0 :: bytes) (m.heap m.frame)) m.frame
          ≠ m.heap m.frame :=
  ⟨⟨fun _ => [], 1, 0, some 0⟩, rfl, by simp [store]⟩

/-- A sharing constructor without `frame_matches` admits a frame of the
wrong length that the copying constructor refuses. -/
def uncheckedShared (subject length : Nat) (bytes : List B) : Option (ProjectionFrame B) :=
  some ⟨subject, length, bytes⟩

theorem mutant_unchecked_shared_admits_wrong_length :
    uncheckedShared 0 2 [7] ≠ projectCopied (fun _ _ => true) 0 2 [7] := by
  simp [uncheckedShared, projectCopied, frameMatches]

end SealedWalReceipt
