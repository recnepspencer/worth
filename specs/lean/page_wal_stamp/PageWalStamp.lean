/-!
A WAL-bound data frame carries the basis its stamp produced, admission
verifies both geometry and incoming page LSN in a single decode pass, and the
stamp of an admitted frame reads no payload byte.

Mirrors
  workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/
    page_wal_basis.rs    (`PageWalBasis::stamp_frame`, `strictly_advancing_result`) -> `restampBind`
    frame_identity.rs    (`PhysicalDataFrameIdentity::admits_bytes`)                -> `admitsWithLsn`
    admitted_frame.rs    (`AdmittedDataFrame::admit`, `restamp`)                     -> `admitsWithLsn`, `restamp`
    prepared_frames.rs   (`PreparedPhysicalDataFrame::new`)                         -> `newAdmit`
                         (`bind_frames`)                                            -> `restampBind`
                         (`unbind_frame`)                                           -> `restamp` to the prior LSN
  workspaces/worth-store/crates/worth-store-physical-format/src/record_framing/
    durable_frame.rs     (`encode_data_frame_page_lsn`)                             -> `stamp`
                         (`decode_data_frame_page_lsn`, `decode_frame`,
                          `refresh_checksum`, `write_page_lsn`)                     -> `decode`
                         (`restamp_data_frame_page_lsn`)                            -> `restamp`

Before #975 a commit's data frame went through five whole-frame CRC32C
passes in the Store commit path: admission decoded it twice, binding stamped
the resulting page LSN through the codec (verify, then reseal: two passes),
and `PageWalBasis::from_encoded_frame` decoded the frame it had just stamped
(`oldBind`). #975 left three: admission's single decode (`newAdmit`) and the
codec stamp (`newBind`).

Now `PreparedPhysicalDataFrame` holds an `AdmittedDataFrame`: bytes one
verifying decode admitted, private, and changed only by
`restamp_data_frame_page_lsn`, which writes the page LSN and carries the
stored checksum by the field's own change without reading the payload
(`specs/lean/crc32c_field_restamp`, whose `restamp_preserves_verification`
is `hRestamp` here). `PageWalBasis::stamp_frame` takes the admitted frame,
checks that the prior certifies its target and the page LSN it was admitted
at, and restamps it (`restampBind`). One pass per frame remains: admission.

  * `stamp_decodes_to_the_stamped_lsn`: a successful stamp is the proof that
    the stamped frame decodes to exactly the stamped page LSN.
  * `new_bind_ok_iff_old_bind_ok`, `binds_agree_when_basis_admitted`,
    `binds_agree_when_frame_valid`, `untrusted_frame_is_refused`: the #975
    bind admits what the base bind admitted and still verifies.
  * `new_admit_eq_old_admit`, `mismatched_lsn_is_refused`: single-pass
    admission accepts and refuses the exact frames two-pass admission did.
  * `restamp_eq_stamp`, `restamp_bind_eq_new_bind`: on an admitted frame the
    restamp writes the codec stamp's bytes and binds the same basis.
  * `restamp_decodes_to_the_stamped_lsn`: the restamped frame decodes to the
    restamped page LSN without being decoded.
  * `restamp_never_launders`: a frame that did not verify still does not.
  * `restamp_unbind_restores_admitted_frame`, `unbind_restores_admitted_frame`:
    unbinding restores the admitted bytes exactly.
  * `checksum_passes_per_frame`, `commit_checksum_bytes`: five passes per
    frame before #975, three after it, one now.

The checksum is an arbitrary function of everything it covers here; the
restamp's checksum law is proved for CRC32C itself in
`specs/lean/crc32c_field_restamp`. The Rust courts `stamp_proof_tests.rs`,
`causal_extension_tests.rs`, `hot_path_proof_tests.rs` and
`record_framing/durable_frame_restamp.rs` assert the same properties against
the production codec.
-/
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/page_wal_basis.rs:70-106 sha256:cf2cea1dd9dde5716541eb38e67bc8543f9a79fec684602327209dc57b74e004
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/page_wal_basis.rs:129-142 sha256:6a64892734308106b526697c245a7a0e35a557efa0af21717d108ab9c251eb98
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/frame_identity.rs:76-96 sha256:163a44e0df043f3d2842267aab9b31f65690dca24462751eaf9e777fd8df6e08
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/admitted_frame.rs:5-62 sha256:b8731954c5f78d9f83ace38e45cb7bb3cc2da04e1d0bfb717b2075457dfc714c
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/prepared_frames.rs:49-78 sha256:911f794946211e810132becd09c4cebc2fec83d09f0b897f05ff3dc717fffa3c
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/prepared_frames.rs:202-258 sha256:40807be3a4ba865202050015ec8933178370f8579007ce69f4954e8e9fe33fac
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/data/prepared_frames.rs:296-314 sha256:2783faa30e864f22ee707ac62e0cfd645d9c2e0c84e662a0a05aa563ab1284fc
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/record_framing/durable_frame.rs:162-321 sha256:0e01a791dfecd9fc1b7a71a2d1418ba7dd48350318b5438cb0037eb78bbc2bb4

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

/-! ## Sealed restamp

`AdmittedDataFrame` holds bytes one verifying decode admitted, and changes
them only through `restamp_data_frame_page_lsn`. That restamp writes the page
LSN and updates the stored checksum by the field's own contribution
(`specs/lean/crc32c_field_restamp`): `restampStored s k b old new` is the new
stored checksum, and `restamp_preserves_verification` there is `hRestamp`
here. -/

theorem admitted_stored {k : Nat} {f : Frame} (hd : decode crc k f = some f.lsn) :
    f.kind = k ∧ f.stored = crc f.kind f.body f.lsn := by
  unfold decode at hd
  split at hd
  · rename_i hv; exact hv
  · exact absurd hd (by simp)

variable (restampStored : Nat → Nat → List Nat → Nat → Nat → Nat)

/-- `restamp_data_frame_page_lsn`: write the page LSN and carry the stored
checksum by the field delta; no checksum pass. -/
def restamp (l : Nat) (f : Frame) : Frame :=
  { f with lsn := l, stored := restampStored f.stored f.kind f.body f.lsn l }

/-- `PageWalBasis::stamp_frame` on an `AdmittedDataFrame`: decide the basis,
then restamp and carry it. -/
def restampBind (basisOk : Bool) (res : Nat) (f : Frame) : Except Denial Bound :=
  if basisOk then .ok ⟨res, restamp restampStored res f⟩ else .error .basis

section Restamp

variable (hRestamp : ∀ s k b old new,
  restampStored s k b old new = crc k b new ↔ s = crc k b old)

include hRestamp

/-- On an admitted frame the restamp is the codec stamp, byte for byte. -/
theorem restamp_eq_stamp (k l : Nat) (f : Frame) (hd : decode crc k f = some f.lsn) :
    stamp crc k l f = some (restamp restampStored l f) := by
  have ⟨hk, hs⟩ := admitted_stored crc hd
  have hr : restampStored f.stored f.kind f.body f.lsn l = crc f.kind f.body l :=
    (hRestamp _ _ _ _ _).mpr hs
  unfold stamp restamp
  rw [hd, hr]

/-- On an admitted frame, binding by restamp binds exactly what the codec
stamp bound: the same page LSN and bit-identical bytes. -/
theorem restamp_bind_eq_new_bind (k res : Nat) (basisOk : Bool) (f : Frame)
    (hd : decode crc k f = some f.lsn) :
    restampBind restampStored basisOk res f = newBind crc k basisOk res f := by
  unfold restampBind newBind
  rw [restamp_eq_stamp crc restampStored hRestamp k res f hd]

/-- The restamped frame decodes to the restamped page LSN. -/
theorem restamp_decodes_to_the_stamped_lsn (k l : Nat) (f : Frame)
    (hd : decode crc k f = some f.lsn) :
    decode crc k (restamp restampStored l f) = some l :=
  stamp_decodes_to_the_stamped_lsn crc k l f _ (restamp_eq_stamp crc restampStored hRestamp k l f hd)

/-- A restamp never launders: a frame that did not verify still does not. -/
theorem restamp_never_launders (k l : Nat) (f : Frame) (hbad : decode crc k f = none) :
    decode crc k (restamp restampStored l f) = none := by
  unfold decode at hbad ⊢
  simp only [restamp]
  split at hbad
  · exact absurd hbad (by simp)
  · rename_i hnot
    have : ¬ (f.kind = k ∧ restampStored f.stored f.kind f.body f.lsn l = crc f.kind f.body l) := by
      intro ⟨hk, hr⟩
      exact hnot ⟨hk, (hRestamp _ _ _ _ _).mp hr⟩
    simp [this]

/-- Unbinding restamps the prior page LSN and restores the admitted frame. -/
theorem restamp_unbind_restores_admitted_frame (k l : Nat) (f : Frame)
    (hd : decode crc k f = some f.lsn) :
    restamp restampStored f.lsn (restamp restampStored l f) = f := by
  have h1 := restamp_eq_stamp crc restampStored hRestamp k l f hd
  have hd' : decode crc k (restamp restampStored l f) = some (restamp restampStored l f).lsn :=
    restamp_decodes_to_the_stamped_lsn crc restampStored hRestamp k l f hd
  have h2 := restamp_eq_stamp crc restampStored hRestamp k f.lsn _ hd'
  have h3 := unbind_restores_admitted_frame crc k l f _ hd h1
  rw [h2] at h3
  injection h3

end Restamp

end Codec

/-- Whole-frame checksum passes per data frame: admission (2), stamp (2), re-decode (1). -/
def oldPassesPerFrame : Nat := 2 + 2 + 1
/-- Admission decodes once; the stamp verifies and reseals; nothing re-decodes. -/
def newPassesPerFrame : Nat := 1 + 2
/-- Admission decodes once; the sealed restamp reads no payload. -/
def restampPassesPerFrame : Nat := 1 + 0

theorem checksum_passes_per_frame :
    oldPassesPerFrame = 5 ∧ newPassesPerFrame = 3 ∧ restampPassesPerFrame = 1 ∧
      oldPassesPerFrame - newPassesPerFrame = 2 ∧
      newPassesPerFrame - restampPassesPerFrame = 2 := by
  decide

/-- Checksum bytes for a commit's frames of the given sizes. -/
theorem commit_checksum_bytes (frames : List Nat) :
    (frames.map (oldPassesPerFrame * ·)).sum = 5 * frames.sum ∧
      (frames.map (newPassesPerFrame * ·)).sum = 3 * frames.sum ∧
      (frames.map (restampPassesPerFrame * ·)).sum = frames.sum := by
  induction frames with
  | nil => simp
  | cons n rest ih =>
    simp only [List.map_cons, List.sum_cons]
    refine ⟨?_, ?_, ?_⟩
    · rw [ih.1]; simp [oldPassesPerFrame]; omega
    · rw [ih.2.1]; simp [newPassesPerFrame]; omega
    · rw [ih.2.2]; simp [restampPassesPerFrame]

end PageWalStamp
