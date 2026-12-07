/-!
A WAL-bound data frame carries the basis its stamp produced, admission ties
an encoder's unsealed frame to its target and incoming page LSN without
reading a byte, and the bind seals the frame in its one checksum pass.

Mirrors
  workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/
    page_wal_basis.rs    (`PageWalBasis::stamp_frame`, `strictly_advancing_result`) -> `sealBind`
    frame_identity.rs    (`PhysicalDataFrameIdentity::admits_unsealed`)             -> `sealAdmit`
    admitted_frame.rs    (`AdmittedDataFrame::admit`, `seal`, `BoundDataFrame::unseal`)
                                                                                    -> `sealAdmit`, `sealAt`, `unsealAt`
    prepared_frames.rs   (`PreparedPhysicalDataFrame::new`)                         -> `sealAdmit`
                         (`bind_frames`)                                            -> `sealBind`
                         (`unbind_frame`)                                           -> `unsealAt` at the prior LSN
  workspaces/worth-store/crates/worth-store-physical-format/src/record_framing/
    durable_frame.rs     (`encode_data_frame_page_lsn`)                             -> `stamp`
                         (`decode_data_frame_page_lsn`, `decode_frame`)             -> `decode`
                         (`seal_data_frame_at`, `unseal_data_frame_at`)             -> `sealAt`, `unsealAt`

Before #975 a commit's data frame went through five whole-frame CRC32C
passes in the Store commit path: admission decoded it twice, binding stamped
the resulting page LSN through the codec (verify, then reseal: two passes),
and `PageWalBasis::from_encoded_frame` decoded the frame it had just stamped
(`oldBind`). #975 left three: admission's single decode (`newAdmit`) and the
codec stamp (`newBind`).

Now the encoder hands over an `UnsealedDataFrame` recording the subject,
format and page LSN it wrote. Admission compares those facts with the target
and the prior (`sealAdmit`), the bind decides the basis and seals once at the
page LSN the delta reaches (`sealBind`), and unbinding abandons the seal at
the admitted page LSN (`unsealAt`). One pass per frame remains: the seal.

  * `stamp_decodes_to_the_stamped_lsn`: a successful stamp is the proof that
    the stamped frame decodes to exactly the stamped page LSN.
  * `new_bind_ok_iff_old_bind_ok`, `binds_agree_when_basis_admitted`,
    `binds_agree_when_frame_valid`, `untrusted_frame_is_refused`: the #975
    bind admits what the base bind admitted and still verifies.
  * `new_admit_eq_old_admit`, `mismatched_lsn_is_refused`: single-pass
    admission accepts and refuses the exact frames two-pass admission did.
  * `seal_admit_eq_new_admit`: pre-seal admission accepts exactly what
    single-pass admission accepted of the frame sealed at its carried LSN.
  * `seal_eq_stamp`, `seal_bind_eq_new_bind`: the one seal writes the codec
    stamp's bytes and binds the same basis.
  * `seal_decodes_to_the_sealed_lsn`: the sealed frame decodes to the sealed
    page LSN without being decoded.
  * `unseal_restores_admitted_frame`, `unbind_restores_admitted_frame`:
    unbinding restores the admitted frame exactly.
  * `checksum_passes_per_frame`, `commit_checksum_bytes`: five passes per
    frame before #975, three after it, one now.

The checksum is an arbitrary function of everything it covers here. The Rust
courts `stamp_proof_tests.rs`, `causal_extension_tests.rs`,
`hot_path_proof_tests.rs` and `record_framing/durable_frame_tests.rs` assert
the same properties against the production codec.
-/
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/page_wal_basis.rs:81-112 sha256:04926bc60a71e45329d78af9a43e8d9bb6300a423a91c3e3c38e066c08a37b93
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/page_wal_basis.rs:135-148 sha256:6a64892734308106b526697c245a7a0e35a557efa0af21717d108ab9c251eb98
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/frame_identity.rs:75-85 sha256:26456d8000fac2aaf308b5a1ba5e22b97bb4878ec2c56fd736fc6b59bc5f94df
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/admitted_frame.rs:9-77 sha256:1f0bb8f3b6aa940b01c7950c8b39230893e2b473563d327cc5f80dcf7c4c3e7d
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/prepared_frames.rs:52-79 sha256:77eb9e8b9e59a7cfbbefefeb54e29cd7efcbe5b576eb8c376592ab81600d1692
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/prepared_frames.rs:208-273 sha256:56afcdfc8fc4ae2a69b351ebc3e7e2979ad114c1a6598f27ebf4d883b3252b56
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/prepared_frames.rs:312-328 sha256:c31017bfaa552f7ab5cff523deff2406df2f6c37998ad4d7e9088e703f653f0c
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/record_framing/durable_frame.rs:157-254 sha256:f140115e3f4099f00284849763d4520fff53e0774a3615210748df5b3998e47d
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/record_framing/durable_frame.rs:328-332 sha256:340bd6a2a3e7b2965dccf32741367382678bcd0e9ea444966c88498357412f85

namespace PageWalStamp

/-- A durable data frame: its kind, every other checksummed byte (`body`),
the page LSN field and the stored checksum. -/
structure Frame where
  kind : Nat
  body : List Nat
  lsn : Nat
  stored : Nat

section Codec

-- The frame checksum over everything it covers.
variable (crc : Nat → List Nat → Nat → Nat)

/-- `decode_data_frame_page_lsn` / `decode_frame`: one checksum pass. -/
def decode (k : Nat) (f : Frame) : Option Nat :=
  if f.kind = k ∧ f.stored = crc f.kind f.body f.lsn then some f.lsn else none

/-- `encode_data_frame_page_lsn`: verify the frame (one pass), write the page
LSN and reseal (one pass). -/
def stamp (k l : Nat) (f : Frame) : Option Frame :=
  match decode crc k f with
  | some _ => some { f with lsn := l, stored := crc f.kind f.body l }
  | none => none

theorem decode_kind {k : Nat} {f : Frame} {l : Nat} (h : decode crc k f = some l) :
    f.kind = k := by
  unfold decode at h
  split at h
  · rename_i hv; exact hv.1
  · exact absurd h (by simp)

theorem decode_lsn {k : Nat} {f : Frame} {l : Nat} (h : decode crc k f = some l) :
    l = f.lsn := by
  unfold decode at h
  split at h
  · injection h with h; exact h.symm
  · exact absurd h (by simp)

theorem stamp_decodes_to_the_stamped_lsn (k l : Nat) (f f' : Frame)
    (h : stamp crc k l f = some f') : decode crc k f' = some l := by
  unfold stamp at h
  split at h
  · rename_i _ hd
    injection h with h
    subst h
    have hk := decode_kind crc hd
    simp [decode, hk]
  · exact absurd h (by simp)

theorem unbind_restores_admitted_frame (k l : Nat) (f f' : Frame)
    (hd : decode crc k f = some f.lsn) (hs : stamp crc k l f = some f') :
    stamp crc k f.lsn f' = some f := by
  have hk : f.kind = k := decode_kind crc hd
  have hst : f.stored = crc f.kind f.body f.lsn := by
    unfold decode at hd
    split at hd
    · rename_i hv; exact hv.2
    · exact absurd hd (by simp)
  have hf' : f' = { f with lsn := l, stored := crc f.kind f.body l } := by
    unfold stamp at hs
    rw [hd] at hs
    injection hs with hs
    exact hs.symm
  subst hf'
  unfold stamp decode
  cases f with
  | mk fk fb fl fs =>
    simp only at hk hst ⊢
    subst hk hst
    simp

inductive Denial where
  | basis
  | frame
  deriving DecidableEq

structure Bound where
  lsn : Nat
  frame : Frame

/-- The base bind: stamp, then `from_encoded_frame` re-decodes the stamped
frame. `basisOk` is the prior-identity and strict-advance check, `res` the
page LSN the delta reaches. -/
def oldBind (k : Nat) (basisOk : Bool) (res : Nat) (f : Frame) : Except Denial Bound :=
  match stamp crc k res f with
  | none => .error .frame
  | some f' => if basisOk ∧ decode crc k f' = some res then .ok ⟨res, f'⟩ else .error .basis

/-- `PageWalBasis::stamp_frame`: decide the basis, then stamp and carry it. -/
def newBind (k : Nat) (basisOk : Bool) (res : Nat) (f : Frame) : Except Denial Bound :=
  if basisOk then
    match stamp crc k res f with
    | none => .error .frame
    | some f' => .ok ⟨res, f'⟩
  else .error .basis

theorem binds_agree_when_basis_admitted (k res : Nat) (f : Frame) :
    oldBind crc k true res f = newBind crc k true res f := by
  unfold oldBind newBind
  cases hs : stamp crc k res f with
  | none => rfl
  | some f' => simp [stamp_decodes_to_the_stamped_lsn crc k res f f' hs]

theorem binds_agree_when_frame_valid (k res : Nat) (basisOk : Bool) (f : Frame)
    (hv : stamp crc k res f ≠ none) :
    oldBind crc k basisOk res f = newBind crc k basisOk res f := by
  cases basisOk with
  | true => exact binds_agree_when_basis_admitted crc k res f
  | false =>
    unfold oldBind newBind
    cases hs : stamp crc k res f with
    | none => exact absurd hs hv
    | some f' => simp

theorem new_bind_ok_iff_old_bind_ok (k res : Nat) (basisOk : Bool) (f : Frame) (b : Bound) :
    newBind crc k basisOk res f = .ok b ↔ oldBind crc k basisOk res f = .ok b := by
  cases basisOk with
  | true => rw [binds_agree_when_basis_admitted]
  | false =>
    unfold oldBind newBind
    cases stamp crc k res f <;> simp

theorem untrusted_frame_is_refused (k res : Nat) (basisOk : Bool) (f : Frame) (b : Bound)
    (h : decode crc k f = none) : newBind crc k basisOk res f ≠ .ok b := by
  unfold newBind
  cases basisOk with
  | false => simp
  | true =>
    have hs : stamp crc k res f = none := by simp [stamp, h]
    simp [hs]

/-- Old `admits_bytes`: one decode and the target's identity over the body,
discarding the decoded page LSN. -/
def oldAdmits (geom : List Nat → Bool) (k : Nat) (f : Frame) : Bool :=
  (decode crc k f).isSome && geom f.body

/-- Base admission: `oldAdmits`, then a second decode comparing the embedded
page LSN with `priorLsn`. -/
def oldAdmit (geom : List Nat → Bool) (k priorLsn : Nat) (f : Frame) : Bool :=
  oldAdmits crc geom k f && (decode crc k f == some priorLsn)

/-- New `PhysicalDataFrameIdentity::admits_bytes`: one decode returning the
verified embedded page LSN when the target's geometry matches. -/
def admitsWithLsn (geom : List Nat → Bool) (k : Nat) (f : Frame) : Option Nat :=
  match decode crc k f with
  | some l => if geom f.body then some l else none
  | none => none

/-- `PreparedPhysicalDataFrame::new`: single-pass admission comparing the
returned verified page LSN against `priorLsn`. -/
def newAdmit (geom : List Nat → Bool) (k priorLsn : Nat) (f : Frame) : Bool :=
  admitsWithLsn crc geom k f == some priorLsn

/-- Exact admission equivalence: single-pass `newAdmit` accepts and refuses
the exact same frames as two-pass `oldAdmit`. -/
theorem new_admit_eq_old_admit (geom : List Nat → Bool) (k priorLsn : Nat) (f : Frame) :
    newAdmit crc geom k priorLsn f = oldAdmit crc geom k priorLsn f := by
  unfold newAdmit oldAdmit admitsWithLsn oldAdmits
  cases hd : decode crc k f with
  | none => simp
  | some l => cases hg : geom f.body <;> simp

/-- A frame whose embedded page LSN disagrees with `priorLsn` is refused. -/
theorem mismatched_lsn_is_refused (geom : List Nat → Bool) (k priorLsn : Nat) (f : Frame)
    (hNe : f.lsn ≠ priorLsn) : newAdmit crc geom k priorLsn f = false := by
  unfold newAdmit admitsWithLsn
  cases hd : decode crc k f with
  | none => simp
  | some l =>
    have hl : l = f.lsn := decode_lsn crc hd
    subst hl
    cases hg : geom f.body <;> simp [hNe]

/-! ## Pre-seal binding

An encoder builds a data frame unsealed (`UnsealedDataFrame`): every
checksummed byte but the page LSN is final, and it records the kind, body
identity and page LSN it wrote. `PreparedPhysicalDataFrame::new` admits it by
comparing those recorded facts with the target and the prior, reading no
byte (`sealAdmit`). `PageWalBasis::stamp_frame` decides the basis, then seals
the frame once at the page LSN the delta reaches (`sealBind`); unbinding
abandons the sealAt at the admitted page LSN (`unsealAt`). -/

/-- An encoder's unsealed data frame and the facts it recorded. -/
structure Unsealed where
  kind : Nat
  body : List Nat
  lsn : Nat

/-- `UnsealedDataFrame::seal`: write the page LSN and sealAt in one pass. -/
def sealAt (u : Unsealed) (l : Nat) : Frame :=
  { kind := u.kind, body := u.body, lsn := l, stored := crc u.kind u.body l }

/-- `SealedDataFrame::unseal`: the unsealed frame at page LSN `l`. -/
def unsealAt (f : Frame) (l : Nat) : Unsealed :=
  { kind := f.kind, body := f.body, lsn := l }

/-- `AdmittedDataFrame::admit` + the prior check of
`PreparedPhysicalDataFrame::new`: recorded facts only. -/
def sealAdmit (geom : List Nat → Bool) (k priorLsn : Nat) (u : Unsealed) : Bool :=
  decide (u.kind = k) && geom u.body && (u.lsn == priorLsn)

/-- `PageWalBasis::stamp_frame` on an admitted unsealed frame. -/
def sealBind (basisOk : Bool) (res : Nat) (u : Unsealed) : Except Denial Bound :=
  if basisOk then .ok ⟨res, sealAt crc u res⟩ else .error .basis

/-- The sealed frame decodes to the page LSN it was sealed at. -/
theorem seal_decodes_to_the_sealed_lsn (k l : Nat) (u : Unsealed) (hk : u.kind = k) :
    decode crc k (sealAt crc u l) = some l := by
  simp [decode, sealAt, hk]

/-- Pre-seal admission accepts exactly the frames single-pass admission
accepted when the encoder sealed them at the page LSN they carried. -/
theorem seal_admit_eq_new_admit (geom : List Nat → Bool) (k priorLsn : Nat) (u : Unsealed) :
    sealAdmit geom k priorLsn u = newAdmit crc geom k priorLsn (sealAt crc u u.lsn) := by
  unfold sealAdmit newAdmit admitsWithLsn
  by_cases hk : u.kind = k
  · rw [seal_decodes_to_the_sealed_lsn crc k u.lsn u hk]
    cases hg : geom u.body <;> simp [sealAt, hk, hg]
  · have hd : decode crc k (sealAt crc u u.lsn) = none := by simp [decode, sealAt, hk]
    rw [hd]
    simp [hk]

/-- The one sealAt writes the codec stamp's bytes for the frame the encoder
used to sealAt at the carried page LSN. -/
theorem seal_eq_stamp (k l : Nat) (u : Unsealed) (hk : u.kind = k) :
    stamp crc k l (sealAt crc u u.lsn) = some (sealAt crc u l) := by
  unfold stamp
  rw [seal_decodes_to_the_sealed_lsn crc k u.lsn u hk]
  simp [sealAt]

/-- Binding by the one sealAt binds exactly what the codec stamp bound. -/
theorem seal_bind_eq_new_bind (k res : Nat) (basisOk : Bool) (u : Unsealed) (hk : u.kind = k) :
    sealBind crc basisOk res u = newBind crc k basisOk res (sealAt crc u u.lsn) := by
  unfold sealBind newBind
  rw [seal_eq_stamp crc k res u hk]

/-- Unbinding abandons the sealAt and restores the admitted frame. -/
theorem unseal_restores_admitted_frame (u : Unsealed) (l : Nat) :
    unsealAt (sealAt crc u l) u.lsn = u := by
  cases u
  rfl

end Codec

/-- Whole-frame checksum passes per data frame: admission (2), stamp (2), re-decode (1). -/
def oldPassesPerFrame : Nat := 2 + 2 + 1
/-- Admission decodes once; the stamp verifies and reseals; nothing re-decodes. -/
def newPassesPerFrame : Nat := 1 + 2
/-- Admission reads recorded facts; the bind seals once. -/
def sealPassesPerFrame : Nat := 0 + 1

theorem checksum_passes_per_frame :
    oldPassesPerFrame = 5 ∧ newPassesPerFrame = 3 ∧ sealPassesPerFrame = 1 ∧
      oldPassesPerFrame - newPassesPerFrame = 2 ∧
      newPassesPerFrame - sealPassesPerFrame = 2 := by
  decide

/-- Checksum bytes for a commit's frames of the given sizes. -/
theorem commit_checksum_bytes (frames : List Nat) :
    (frames.map (oldPassesPerFrame * ·)).sum = 5 * frames.sum ∧
      (frames.map (newPassesPerFrame * ·)).sum = 3 * frames.sum ∧
      (frames.map (sealPassesPerFrame * ·)).sum = frames.sum := by
  induction frames with
  | nil => simp
  | cons n rest ih =>
    simp only [List.map_cons, List.sum_cons]
    refine ⟨?_, ?_, ?_⟩
    · rw [ih.1]; simp [oldPassesPerFrame]; omega
    · rw [ih.2.1]; simp [newPassesPerFrame]; omega
    · rw [ih.2.2]; simp [sealPassesPerFrame]

end PageWalStamp
