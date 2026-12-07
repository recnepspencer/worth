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

Receipt. A sealed `WRSTWAL1` frame carries its identity: the digest of its
fixed-size sealed header, whose CRC32C seal covers the payload. Only the
sealer builds one, and its one allocation never changes, so the identity is
a function of exactly its bytes. A write payload is either raw bytes, hashed
after the effect, or a sealed frame, whose identity is carried. A raw
receipt is the hash of exactly the bytes written (`raw_receipt_is_hash`) and
cannot be chosen by the caller, so frame-shaped or forged raw bytes are
still hashed (`raw_receipt_iff`, `forged_raw_differs`); a sealed receipt is
the frame identity of exactly the bytes written (`sealed_receipt_is_identity`).
A sealed write and the raw write of the same bytes leave the same file bytes
at the same offset and length (`sealed_write_bytes_eq_raw`). The command
binds the frame identity, and the settlement compares it with the receipt: a
sealed write always settles (`sealed_write_settles`), and a raw write of the
same bytes cannot stand in for it wherever the hash separates from the
identity (`raw_substitute_refused`). The identity reads at most the header
slot, whatever the payload size (`identity_input_bounded`).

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
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/wal_frame/encode.rs:60-93 sha256:62716b6f53a62a841c1189c706537e465ff63a28336b26be0be8496326f84951
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/wal_frame/assembly.rs:127-131 sha256:e99952ec15353a97f7a3620f92f5058b44f619ede61899fea6aa27b617e3c39a
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/artifact_tree/artifact_write_payload.rs:15-56 sha256:37f007469d9866e5640098b518b96ada1e46340278b6fb18deed94fe8f8348fa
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

/-- `EncodedWalFrameV1`: the sealer's bytes and the frame identity it computed
for them. Rust makes the constructor private to the sealer; here the field
`sealed` is that invariant. -/
structure SealedFrame (identity : List B → D) where
  bytes : List B
  digest : D
  sealed : digest = identity bytes

/-- `SealedWalFrameV1::share`: the one place a sealed frame is made. -/
def share (identity : List B → D) (bytes : List B) : SealedFrame identity :=
  ⟨bytes, identity bytes, rfl⟩

/-- `ArtifactWritePayload`: raw bytes, or a sealed frame. A caller cannot name
a digest. -/
inductive Payload (identity : List B → D) where
  | raw (bytes : List B)
  | sealed (frame : SealedFrame identity)

variable {hash identity : List B → D}

def Payload.bytes : Payload identity → List B
  | .raw bytes => bytes
  | .sealed frame => frame.bytes

/-- `receipt_digest`: the hash computed after the effect for raw bytes, the
carried identity for a sealed frame. -/
def receiptDigest (hash : List B → D) : Payload identity → D
  | .raw bytes => hash bytes
  | .sealed frame => frame.digest

theorem raw_receipt_is_hash (bytes : List B) :
    receiptDigest hash (Payload.raw (identity := identity) bytes) = hash bytes := rfl

theorem sealed_receipt_is_identity (frame : SealedFrame identity) :
    receiptDigest hash (Payload.sealed frame) = identity frame.bytes := frame.sealed

/-- A raw payload reports a digest exactly when that digest is its hash. -/
theorem raw_receipt_iff (bytes : List B) (digest : D) :
    receiptDigest hash (Payload.raw (identity := identity) bytes) = digest
      ↔ hash bytes = digest :=
  Iff.rfl

/-- Raw bytes whose hash separates from a sealed frame's identity report
their own digest, never the frame's. -/
theorem forged_raw_differs (frame : SealedFrame identity) (forged : List B)
    (separated : hash forged ≠ identity frame.bytes) :
    receiptDigest hash (Payload.raw (identity := identity) forged) ≠ frame.digest := by
  simpa [receiptDigest, frame.sealed] using separated

/-- The frame identity reads only the header slot of the frame. -/
def identityInput (slot : Nat) (frame : SealedFrame identity) : List B :=
  frame.bytes.take slot

theorem identity_input_bounded (slot : Nat) (frame : SealedFrame identity) :
    (identityInput slot frame).length ≤ slot := by
  simp only [identityInput, List.length_take]
  exact Nat.min_le_left _ _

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
def write (hash : List B → D) (file : List B) (payload : Payload identity) : Written B D :=
  ⟨file ++ payload.bytes, file.length, payload.bytes.length, receiptDigest hash payload⟩

theorem sealed_write_bytes_eq_raw (file : List B) (frame : SealedFrame identity) :
    (write hash file (Payload.sealed frame)).file
        = (write hash file (Payload.raw (identity := identity) frame.bytes)).file
      ∧ (write hash file (Payload.sealed frame)).offset
        = (write hash file (Payload.raw (identity := identity) frame.bytes)).offset
      ∧ (write hash file (Payload.sealed frame)).length
        = (write hash file (Payload.raw (identity := identity) frame.bytes)).length := by
  simp [write, Payload.bytes]

/-- `wal_frame_completion_binding`: the command binds the frame identity. -/
def bindingDigest (frame : SealedFrame identity) : D := frame.digest

/-- Settlement accepts a completion whose receipt reports the bound digest. -/
def settles [DecidableEq D] (frame : SealedFrame identity) (written : Written B D) : Bool :=
  decide (written.digest = bindingDigest frame)

theorem sealed_write_settles [DecidableEq D] (file : List B) (frame : SealedFrame identity) :
    settles frame (write hash file (Payload.sealed frame)) = true := by
  simp [settles, write, receiptDigest, bindingDigest]

theorem raw_substitute_refused [DecidableEq D] (file : List B) (frame : SealedFrame identity)
    (separated : hash frame.bytes ≠ identity frame.bytes) :
    settles frame (write hash file (Payload.raw (identity := identity) frame.bytes)) = false := by
  simp [settles, write, receiptDigest, bindingDigest, Payload.bytes, frame.sealed, separated]

/-! ## Hash cost -/

/-- Bytes the backend hashes for one write. -/
def backendHashed : Payload identity → Nat
  | .raw bytes => bytes.length
  | .sealed _ => 0

/-- Full-frame hash passes after sealing, from command preparation through
the receipt, on the maintenance frame path. -/
def maintenancePassesBefore : Nat := 2  -- command rehash + backend receipt
def maintenancePassesAfter : Nat := 0

theorem sealed_elides_one_pass (frame : SealedFrame identity) :
    backendHashed (Payload.raw (identity := identity) frame.bytes)
      = backendHashed (Payload.sealed frame) + frame.bytes.length := by
  simp [backendHashed]

theorem elided_bytes_scale (first second : SealedFrame identity)
    (tenfold : second.bytes.length = 10 * first.bytes.length) :
    backendHashed (Payload.raw (identity := identity) second.bytes)
      = 10 * backendHashed (Payload.raw (identity := identity) first.bytes) := by
  simp [backendHashed, tenfold]

theorem maintenance_passes : maintenancePassesAfter + 2 = maintenancePassesBefore := rfl

theorem share_receipt (bytes : List B) :
    receiptDigest hash (Payload.sealed (share identity bytes)) = identity bytes := rfl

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
