/-!
A candidate frame's resident copy is proved by the submitted bytes.

Mirrors
  workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/residency/
    candidate_frame_residency.rs                     (`CandidateFrame::new`)
    candidate_frame_residency/write_progression.rs   (`retain_submitted_frame`,
                                                      `verify_retained_frame`)
    candidate_frame_residency/stage_progression.rs   (`stage_wal_bound_frame`)
  .../record_serving/publication/director/committed_staging.rs
                                                     (`stage_wal_durable_data`)

Every candidate frame a publication stages or writes (WAL-first data pages,
manifest blocks, the root manifest, checkpoint writeback) is copied into the
buffer pool, and the copy must be the submitted candidate before any Store
effect. The Store used to prove that with two whole-frame CRC32C passes: one
when the frame was constructed and one over the resident copy, comparing the
two checksums (`priorAdmits`). The submitted frame is still held when the
copy is verified, so the Store now compares the bytes themselves
(`exactAdmits`).

  * `exact_admits_only_what_prior_admitted`: every copy admitted now was
    admitted before; the replacement accepts nothing new.
  * `faithful_verdicts_agree`: a faithful copy is admitted by both; the
    replacement refuses nothing the Store ever published.
  * `admitted_copy_is_bit_identical`, `admitted_copy_checksum_unchanged`: the
    bytes a publication goes on to stage or write are exactly the submitted
    bytes, so every sealed frame, its embedded checksum and every WAL byte
    are unchanged.
  * `prior_admits_a_changed_copy`, `exact_refuses_the_changed_copy`: a copy
    differing in five bytes carries the submitted frame's CRC32C; the prior
    check admitted it and the exact check refuses it.
  * `exact_refuses_every_changed_copy`: any differing copy is refused.
  * `checksum_bytes_per_frame`, `commit_checksum_bytes`: proving a frame of
    `n` bytes reads `2 n` bytes through CRC32C before and none now; across a
    publication's frames the eliminated work is twice their total bytes.
  * `compare_steps_bounded`: the comparison visits at most `n` positions and
    stops at the first difference.

Staged payload digest. A WAL-first data frame's effect settlement carries the
SHA-256 of the staged resident payload, which writeback settlement compares
with the digest the frame's WAL basis computed when it stamped the frame
(`PageWalBasis::stamp_frame`, `resulting_payload_digest`). Staging used to
hash the resident copy again (`digest_resident_payload`). The candidate it
stages is built from exactly the stamped bytes, and the exact check above
admits only a copy equal to them, so the basis digest already is the
resident payload's digest; staging now carries it.

  * `basis_digest_is_resident_digest`: for every admitted copy and every
    digest function, the basis digest equals the digest of the resident
    bytes.
  * `carried_digest_matches_prior`: the settlement digest staging now carries
    is the one it used to compute, so every settlement verdict is unchanged.
  * `staging_digest_bytes`: the bytes hashed while staging a commit's data
    frames drop from their total to zero.

The digest is any function of the bytes (SHA-256 in production); nothing
about it is assumed.

The checksum is the CRC32C bit-at-a-time definition the slicing proof
(`specs/lean/crc32c_slicing`) shows production computes. The Rust courts
`retained_copy_proof.rs` (`faithful_retained_copy_is_proved_without_a_checksum_pass`,
`retained_copy_with_a_colliding_checksum_is_refused_before_any_store_effect`)
run the same five-byte collision against the production session.
-/
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/residency/candidate_frame_residency.rs:148-168 sha256:f1f898c8b7d78bb83e8ed8a89265ef88338a8a1a881ecc8db6f700ecba32c895
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/residency/candidate_frame_residency/write_progression.rs:138-152 sha256:c9e3242a4d86be081fbdc13b39940ceda75fc93673ff15537150537147442809
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/residency/candidate_frame_residency/write_progression.rs:209-252 sha256:3d90512da1bc1b6aee29a978d7f022a0df5098ab5fb63be9ba1e9e3fc251af40
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/residency/candidate_frame_residency/stage_progression.rs:49-68 sha256:36f81785b4338538c57ace93290c013c1ec32fa8de64ea651b2d3d2e7e5a9f4c
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_staging.rs:117-130 sha256:44ff102741d467d5cd0f14e11c9c88d0e2e2d0647df8771e2fab6177debe0119

namespace RetainedCopyProof

abbrev Reg := BitVec 32
abbrev Byte := BitVec 8

/-- `REVERSED_CASTAGNOLI_POLYNOMIAL`. -/
def poly : Reg := 0x82f63b78#32

/-- One CRC32C register step. -/
def bitStep (c : Reg) : Reg := if c.getLsbD 0 then (c >>> 1) ^^^ poly else c >>> 1

/-- One byte: XOR it into the register, then eight steps. -/
def byteStep (c : Reg) (b : Byte) : Reg :=
  (List.range 8).foldl (fun r _ => bitStep r) (c ^^^ b.setWidth 32)

/-- `durable_artifact_checksum`: CRC32C over the whole frame. -/
def checksum (bytes : List Byte) : Reg :=
  bytes.foldl byteStep 0xffffffff#32 ^^^ 0xffffffff#32

/-- The prior proof: equal lengths and equal CRC32C of the submitted bytes
(computed at construction) and of the resident copy. -/
def priorAdmits (submitted resident : List Byte) : Bool :=
  resident.length == submitted.length && checksum resident == checksum submitted

/-- The proof now: equal lengths (already required) and equal bytes. -/
def exactAdmits (submitted resident : List Byte) : Bool :=
  resident.length == submitted.length && resident == submitted

theorem exact_admits_iff_equal (submitted resident : List Byte) :
    exactAdmits submitted resident = true ↔ resident = submitted := by
  unfold exactAdmits
  constructor
  · intro h
    simp only [Bool.and_eq_true, beq_iff_eq] at h
    exact h.2
  · intro h
    subst h
    simp

theorem exact_admits_only_what_prior_admitted (submitted resident : List Byte)
    (h : exactAdmits submitted resident = true) : priorAdmits submitted resident = true := by
  have heq := (exact_admits_iff_equal submitted resident).mp h
  subst heq
  simp [priorAdmits]

theorem faithful_verdicts_agree (submitted : List Byte) :
    priorAdmits submitted submitted = true ∧ exactAdmits submitted submitted = true := by
  exact ⟨by simp [priorAdmits], (exact_admits_iff_equal _ _).mpr rfl⟩

theorem admitted_copy_is_bit_identical (submitted resident : List Byte)
    (h : exactAdmits submitted resident = true) : resident = submitted :=
  (exact_admits_iff_equal submitted resident).mp h

theorem admitted_copy_checksum_unchanged (submitted resident : List Byte)
    (h : exactAdmits submitted resident = true) : checksum resident = checksum submitted := by
  rw [admitted_copy_is_bit_identical submitted resident h]

theorem exact_refuses_every_changed_copy (submitted resident : List Byte)
    (h : resident ≠ submitted) : exactAdmits submitted resident = false := by
  cases hx : exactAdmits submitted resident with
  | false => rfl
  | true => exact absurd ((exact_admits_iff_equal _ _).mp hx) h

/-- Eight submitted bytes. -/
def submittedFrame : List Byte :=
  [0x57#8, 0x4f#8, 0x52#8, 0x54#8, 0x48#8, 0x00#8, 0x10#8, 0xa5#8]

/-- The submitted bytes XOR the null pattern `01 03 83 6b f2` at offset two:
the Rust court's `CRC32C_NULL_DELTA`, whose linear CRC32C is zero. -/
def changedCopy : List Byte :=
  [0x57#8, 0x4f#8, 0x52#8 ^^^ 0x01#8, 0x54#8 ^^^ 0x03#8, 0x48#8 ^^^ 0x83#8,
    0x00#8 ^^^ 0x6b#8, 0x10#8 ^^^ 0xf2#8, 0xa5#8]

theorem changed_copy_differs : changedCopy ≠ submittedFrame := by decide

set_option maxRecDepth 100000 in
theorem changed_copy_checksum_collides : checksum changedCopy = checksum submittedFrame := by
  decide

theorem prior_admits_a_changed_copy :
    changedCopy ≠ submittedFrame ∧ priorAdmits submittedFrame changedCopy = true := by
  refine ⟨changed_copy_differs, ?_⟩
  simp only [priorAdmits, Bool.and_eq_true, beq_iff_eq]
  exact ⟨rfl, changed_copy_checksum_collides⟩

theorem exact_refuses_the_changed_copy : exactAdmits submittedFrame changedCopy = false :=
  exact_refuses_every_changed_copy _ _ changed_copy_differs

/-- Bytes read through CRC32C to prove one frame of `n` bytes: construction
and resident verification before, nothing now. -/
def priorChecksumBytes (n : Nat) : Nat := n + n
def exactChecksumBytes (_ : Nat) : Nat := 0

theorem checksum_bytes_per_frame (n : Nat) :
    priorChecksumBytes n = 2 * n ∧ exactChecksumBytes n = 0 := by
  simp [priorChecksumBytes, exactChecksumBytes]; omega

theorem commit_checksum_bytes (frames : List Nat) :
    (frames.map priorChecksumBytes).sum = 2 * frames.sum ∧
      (frames.map exactChecksumBytes).sum = 0 := by
  induction frames with
  | nil => simp
  | cons n rest ih =>
    simp only [List.map_cons, List.sum_cons]
    refine ⟨?_, ?_⟩
    · rw [ih.1]; simp [priorChecksumBytes]; omega
    · rw [ih.2]; simp [exactChecksumBytes]

/-- Positions the comparison visits: it stops at the first difference. -/
def compareSteps : List Byte → List Byte → Nat
  | [], _ => 0
  | _, [] => 0
  | a :: as, b :: bs => if a = b then compareSteps as bs + 1 else 1

theorem compare_steps_bounded (submitted resident : List Byte) :
    compareSteps submitted resident ≤ submitted.length := by
  induction submitted generalizing resident with
  | nil => simp [compareSteps]
  | cons a as ih =>
    cases resident with
    | nil => simp [compareSteps]
    | cons b bs =>
      simp only [compareSteps, List.length_cons]
      split
      · have := ih bs; omega
      · omega

/-! ## Staged payload digest -/

/-- `stage_wal_bound_frame`: the candidate is the stamped bytes. -/
def stagedCandidate (stamped : List Byte) : List Byte := stamped

/-- The prior settlement digest: hash the resident copy again. -/
def priorStagedDigest {D : Type} (hash : List Byte → D) (_stamped resident : List Byte) : D :=
  hash resident

/-- The settlement digest now: the WAL basis's digest of the stamped bytes. -/
def carriedStagedDigest {D : Type} (hash : List Byte → D) (stamped _resident : List Byte) : D :=
  hash stamped

theorem basis_digest_is_resident_digest {D : Type} (hash : List Byte → D)
    (stamped resident : List Byte)
    (h : exactAdmits (stagedCandidate stamped) resident = true) :
    hash stamped = hash resident := by
  rw [admitted_copy_is_bit_identical _ _ h, stagedCandidate]

theorem carried_digest_matches_prior {D : Type} (hash : List Byte → D)
    (stamped resident : List Byte)
    (h : exactAdmits (stagedCandidate stamped) resident = true) :
    carriedStagedDigest hash stamped resident = priorStagedDigest hash stamped resident :=
  basis_digest_is_resident_digest hash stamped resident h

/-- Bytes hashed while staging data frames of the given lengths. -/
def priorStagingDigestBytes (frames : List Nat) : Nat := frames.sum
def carriedStagingDigestBytes (_frames : List Nat) : Nat := 0

theorem staging_digest_bytes (frames : List Nat) :
    priorStagingDigestBytes frames = frames.sum ∧ carriedStagingDigestBytes frames = 0 :=
  ⟨rfl, rfl⟩

end RetainedCopyProof
