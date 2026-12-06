/-!
A WAL-bound data frame carries the basis its stamp produced, and admission
verifies both geometry and incoming page LSN in a single decode pass.

Mirrors
  workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/
    page_wal_basis.rs    (`PageWalBasis::stamp_frame`, `strictly_advancing_result`) -> `newBind`
    frame_identity.rs    (`PhysicalDataFrameIdentity::admits_bytes`)                -> `admitsWithLsn`
    prepared_frames.rs   (`PreparedPhysicalDataFrame::new`)                         -> `newAdmit`
                         (`bind_frames`)                                            -> `newBind`
  workspaces/worth-store/crates/worth-store-physical-format/src/record_framing/
    durable_frame.rs     (`encode_data_frame_page_lsn`)                             -> `stamp`
                         (`decode_data_frame_page_lsn`, `decode_frame`,
                          `refresh_checksum`, `write_page_lsn`)                     -> `decode`

Before this change a commit's data frame went through five whole-frame
CRC32C passes in the Store commit path: admission decoded it twice (once in
`admits_bytes`, once more via `decode_data_frame_page_lsn` to compare its
embedded page LSN with `prior.page_lsn()`), binding stamped the resulting
page LSN (the codec verifies, then reseals: two passes), and
`PageWalBasis::from_encoded_frame` decoded the frame it had just stamped
(`oldBind`).

Now `admits_bytes` returns the verified embedded page LSN from its single
decode (`admitsWithLsn`), so `PreparedPhysicalDataFrame::new` keeps the exact
`page_lsn == prior.page_lsn()` causal-chain check at one decode pass
(`newAdmit`), and `PageWalBasis::stamp_frame` decides the basis before the
stamp and carries its result without re-decoding (`newBind`).

  * `stamp_decodes_to_the_stamped_lsn`: a successful stamp is the proof that
    the stamped frame decodes to exactly the stamped page LSN; the carried
    basis is the decoded basis.
  * `new_bind_ok_iff_old_bind_ok`, `binds_agree_when_basis_admitted`,
    `binds_agree_when_frame_valid`: both binds admit exactly the same
    frames with the same bound frame and page LSN (bit-identical bytes); they
    differ only in which denial a frame failing both checks reports.
  * `untrusted_frame_is_refused`: a frame that does not decode (corrupted
    bytes, wrong kind, bad checksum) is refused; the stamp still verifies.
  * `new_admit_eq_old_admit`: single-pass admission accepts and refuses the
    exact same set of frames as two-pass admission (`newAdmit = oldAdmit`).
  * `mismatched_lsn_is_refused`: any frame whose embedded page LSN differs
    from `priorLsn` is refused (zero causal-chain weakening, and `unbind`
    restores admitted frames byte-for-byte).
  * `checksum_passes_per_frame`, `commit_checksum_bytes`: five passes per
    frame before, three now; a commit's frames save two passes each.

The checksum is an arbitrary function of everything it covers, so every
theorem holds for CRC32C itself (`specs/lean/crc32c_slicing`). The Rust
courts `stamp_proof_tests.rs` and `hot_path_proof_tests.rs` assert the same
properties against the production codec.
-/
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/page_wal_basis.rs:70-109 sha256:dfe1e52982be5712362fc9bb112eebd67c2257fa9f22e40b91fa5878d4c63bcd
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/page_wal_basis.rs:139-152 sha256:6a64892734308106b526697c245a7a0e35a557efa0af21717d108ab9c251eb98
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/frame_identity.rs:76-96 sha256:163a44e0df043f3d2842267aab9b31f65690dca24462751eaf9e777fd8df6e08
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/prepared_frames.rs:53-81 sha256:d51ad04b3500919357da571e5eb61c70dc9f1389c2c61f6658683be2ed49627b
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/prepared_frames.rs:244-265 sha256:b989106dc125ff0eb4ac3df7711dda1ccdb84e5e664802c397c2072648e65c05
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/record_framing/durable_frame.rs:162-253 sha256:2553bcdc644692bb2617d336ce4dbbaf86c20e62a4e17af53b66ddf233427000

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

end Codec

/-- Whole-frame checksum passes per data frame: admission (2), stamp (2), re-decode (1). -/
def oldPassesPerFrame : Nat := 2 + 2 + 1
/-- Admission decodes once; the stamp verifies and reseals; nothing re-decodes. -/
def newPassesPerFrame : Nat := 1 + 2

theorem checksum_passes_per_frame :
    oldPassesPerFrame = 5 ∧ newPassesPerFrame = 3 ∧
      oldPassesPerFrame - newPassesPerFrame = 2 := by
  decide

/-- Checksum bytes for a commit's frames of the given sizes. -/
theorem commit_checksum_bytes (frames : List Nat) :
    (frames.map (oldPassesPerFrame * ·)).sum = 5 * frames.sum ∧
      (frames.map (newPassesPerFrame * ·)).sum = 3 * frames.sum := by
  induction frames with
  | nil => simp
  | cons n rest ih =>
    simp only [List.map_cons, List.sum_cons]
    refine ⟨?_, ?_⟩
    · rw [ih.1]; simp [oldPassesPerFrame]; omega
    · rw [ih.2]; simp [newPassesPerFrame]; omega

end PageWalStamp
