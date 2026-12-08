/-
Complete Native checkpoint capture admits a resident commit by streaming its
original frame's logical payload into the header digest and comparing that
digest with the resident envelope's positioned payload commitment. It never
decodes or expands a resident commit's frame, and it cuts each frame into its
checkpoint members as soon as the frame is admitted.

Mirrors (worth-relational-durability `durability/`, worth-relational-branch)
  authority/checkpoint_complete/source.rs     `read_canonical`,
                                              `resident_agreement`,
                                              `decoded_admission`      -> `admitNew`
  canonical_commit_artifact/request_agreement.rs
                     `resident_envelope_leaf_for_request`              -> `agreeResident`
  canonical_commit_artifact/normalized_frame.rs
                     `verify_logical_digest` (streamed expansion)      -> `proved`
  (worth-relational-contracts) canonical_commit_artifact/payload_digest/streaming.rs
                     `is_canonical_framing`                            -> `canonicalFraming`
  authority/checkpoint_complete/canonical.rs  frame member locators    -> `outputNew`
  checkpoint_history/payload.rs             streamed pieces         -> `streamedAdmission`
  data/checkpoint_member_placement.rs        transfer of byte ownership and final flush
  authority/checkpoint_complete/original_image.rs  carried leaf        -> `rowNew`
  history/commit/payload_commitment.rs        `payload_commitment_in_context`
                                                                       -> `commitment`
  (master `1dd041110d`)  `read_canonical` + `admitted_envelope` +
                     `agreed_envelope_leaf_for_request`                -> `admitOld`

A frame records a header digest over its payload's three field leaves. The
leaves do not fix the outer map around them: a permuted, widened or
re-keyed framing of the same leaves has the same digest, yet readmission's
canonical re-encoding refuses it. Admission therefore requires the canonical
framing beside the digest, or a checkpoint would carry a frame that cold
reopen refuses. Its stored seal binds the stored tokens to that header but cannot show that the
tokens expand to the payload the header names; only the logical proof does.
The superseded capture proved it by expanding the payload into memory and
decoding a twin of the envelope, then compared the twin's commitment with the
resident's. At 20k documents one ingest frame of 100.7 MB expanded to 138.9 MB
and its decode then requested a further 338.3 MB, so the close capture was
refused under the 256 MiB maintenance allowance.

`H` is the leaf hash and `fold` the leaf combiner, both parameters;
collision resistance enters only as explicit hypotheses.

  * `admit_accepts_iff`: the new admission accepts exactly the frames and
    residents the superseded one accepts, resident or journal-backed;
  * `admitted_leaf_eq_frame_leaf`: under collision resistance the carried
    leaf is the hash of the frame's canonical field;
  * `admitted_consumers_agree`, `capture_new_eq_old`: every capture consumer
    reads the same value, so the captured rows are equal;
  * `admit_refuses_foreign_resident`: a resident the frame does not encode is
    refused;
  * `admission_new_lt_old`, `output_new_le_old`: a resident commit costs its
    frame and its pieces, never a decode; canonical output shares the pieces
    instead of copying every frame beside itself;
  * `work_new_le_old`: a resident commit's work drops by three O(payload)
    passes (expansion copy, decode, canonical check);
  * `vector_*`: the measured 20k-document close capture;
  * `mutant_unproved_header_is_caught`: comparing the resident with the
    header without the streamed logical proof admits a resident a resealed
    frame does not encode;
  * `mutant_unchecked_framing_is_caught`: proving the digest without the
    canonical framing admits a frame the superseded admission refuses.
-/

-- proof-mirror: crates/worth-relational-durability/src/durability/authority/checkpoint_complete/source.rs:216-292 sha256:84c41062351e4c66fefe4ae10c3f2974a9b3766c8ebbb7dddb06793ec95e5baa
-- proof-mirror: crates/worth-relational-durability/src/durability/authority/checkpoint_complete/source.rs:299-341 sha256:e682de69ffc8e3895ab1523fac2f8a1bd7c6cedc51c13ad64c05b85dbf7bea20
-- proof-mirror: crates/worth-relational-durability/src/durability/canonical_commit_artifact/request_agreement.rs:38-60 sha256:20e985a7b8b688c62fb379d2817d2cbc9d3d43f2c463b8510820f84e6203f05a
-- proof-mirror: crates/worth-relational-durability/src/durability/canonical_commit_artifact/normalized_frame.rs:126-162 sha256:4ca9c7de14afeba644ad7682c6f927b16a96dbe6f85743b7b33aebb5c4571ec3
-- proof-mirror: crates/worth-relational-contracts/src/durability/canonical_commit_artifact/payload_digest/streaming.rs:133-195 sha256:0fe8c782599d7c84e2418b6db5820970b087da6d2eda451f51765377334450fe
-- proof-mirror: crates/worth-relational-durability/src/durability/authority/checkpoint_complete/canonical.rs:85-96 sha256:35d88ae371de80020e168c2a83d7e95d436e4091f5d46769e00122fcc4b34579
-- proof-mirror: crates/worth-relational-durability/src/durability/checkpoint_history/payload.rs:28-84 sha256:6f101ba98bff8a46e98c63f2650d1d6206be338844f5bf9262232ae08294d6b0
-- proof-mirror: crates/worth-relational-durability/src/durability/data/checkpoint_member_placement.rs:39-75 sha256:b5e297d0d51008546572287182cede3474a036f0db493184d3ea8585ddd00b3b
-- proof-mirror: crates/worth-relational-durability/src/durability/authority/checkpoint_complete/original_image.rs:43-76 sha256:a0e0a014b70e43e3c8fc807491a4e57aebd8b4ca1ea8957600bc647d7ec2b4be
-- proof-mirror: crates/worth-relational-branch/src/history/commit/payload_commitment.rs:66-118 sha256:debb023b28ac161eec32a4d711a5d82eca683c330cfbe98d47e453c4ac68ded5

namespace CaptureResidentEnvelope

structure Envelope where
  auth : List Nat
  inputs : List Nat
  live : List Nat
deriving DecidableEq, Repr

structure Payload where
  position : Nat
  canonical : List Nat
  inputs : List Nat
  /-- The outer map and its keys are byte-for-byte the encoder's. -/
  canonicalFraming : Bool
deriving DecidableEq, Repr

/-- A frame: the payload its tokens expand to and the digest its header records. -/
structure Frame where
  payload : Payload
  header : Nat
deriving DecidableEq, Repr

/-- The decoded fields; a decoded envelope has no live state. The superseded
decode's canonical check is `canonicalFraming`, required in `proved`. -/
def decode (p : Payload) : Envelope := ⟨p.canonical, p.inputs, []⟩

/-- `payload_commitment_in_context`: the digest and its envelope leaf. -/
def commitment (H : List Nat → Nat) (fold : Nat → Nat → Nat → Nat → Nat)
    (position : Nat) (e : Envelope) : Nat × Nat :=
  (fold position (H [position]) (H e.auth) (H e.inputs), H e.auth)

/-- The journal entry a cold (non-resident) commit is proved against. -/
structure Entry where
  digest : Nat
deriving DecidableEq, Repr

variable (H : List Nat → Nat) (fold : Nat → Nat → Nat → Nat → Nat)

/-- The digest of a payload's three field leaves. `verify_logical_digest`
computes it from the streamed expansion; the superseded expansion computed it
from the buffered one. Both then require it to equal the header. -/
def logical (p : Payload) : Nat := (commitment H fold p.position (decode p)).1

/-- `verify_logical_digest`: the header is the streamed digest and the
streamed framing is canonical. The superseded expansion proved the digest and
its decode re-encoded the payload, refusing any other framing. -/
def proved (f : Frame) : Prop :=
  f.header = logical H fold f.payload ∧ f.payload.canonicalFraming = true

instance (f : Frame) : Decidable (proved H fold f) := by unfold proved; infer_instance

/-- Superseded admission: expand and decode (both prove the header), then
agree the decoded twin with the resident and keep the resident, or keep the
decoded envelope when no resident exists. -/
def admitOld (f : Frame) (resident : Option Envelope) (entry : Entry) :
    Option (Envelope × Nat) :=
  if proved H fold f then
    match resident with
    | some r =>
      if (commitment H fold f.payload.position (decode f.payload)).1 =
          (commitment H fold f.payload.position r).1
      then some (r, (commitment H fold f.payload.position (decode f.payload)).2) else none
    | none =>
      if entry.digest = (commitment H fold f.payload.position (decode f.payload)).1
      then some (decode f.payload, (commitment H fold f.payload.position (decode f.payload)).2)
      else none
  else none

/-- `resident_envelope_leaf_for_request`: prove the header and framing from
the streamed logical payload, then compare the resident's commitment with the
header. -/
def agreeResident (f : Frame) (r : Envelope) : Option Nat :=
  if proved H fold f ∧
      (commitment H fold f.payload.position r).1 = f.header
  then some (commitment H fold f.payload.position r).2 else none

/-- `read_canonical`: `resident_agreement`, else `decoded_admission`. -/
def admitNew (f : Frame) (resident : Option Envelope) (entry : Entry) :
    Option (Envelope × Nat) :=
  match resident with
  | some r => (agreeResident H fold f r).map fun leaf => (r, leaf)
  | none =>
    if proved H fold f ∧
        entry.digest = (commitment H fold f.payload.position (decode f.payload)).1
    then some (decode f.payload, (commitment H fold f.payload.position (decode f.payload)).2)
    else none

/-- Collision resistance of the leaf combiner, as a hypothesis. -/
def FoldInjective : Prop :=
  ∀ p a l i p' a' l' i', fold p a l i = fold p' a' l' i' → l = l' ∧ i = i'

theorem agreement_fixes_authority (hH : Function.Injective H) (hF : FoldInjective fold)
    (position : Nat) (d r : Envelope)
    (h : (commitment H fold position d).1 = (commitment H fold position r).1) :
    d.auth = r.auth ∧ d.inputs = r.inputs := by
  obtain ⟨hl, hi⟩ := hF _ _ _ _ _ _ _ _ h
  exact ⟨hH hl, hH hi⟩

theorem admit_accepts_iff (f : Frame) (resident : Option Envelope) (entry : Entry) :
    (admitNew H fold f resident entry).isSome = (admitOld H fold f resident entry).isSome := by
  by_cases hh : proved H fold f
  · have hl : f.header = logical H fold f.payload := hh.1
    cases resident with
    | none => simp [admitNew, admitOld, hh]
    | some r =>
      simp only [admitNew, admitOld, agreeResident, hh, hl, logical, true_and, ite_true]
      by_cases hc : (commitment H fold f.payload.position (decode f.payload)).1 =
          (commitment H fold f.payload.position r).1
      · simp [hc]
      · have hr : ¬ (commitment H fold f.payload.position r).1 =
            (commitment H fold f.payload.position (decode f.payload)).1 := fun h => hc h.symm
        simp [hc, hr]
  · cases resident with
    | none => simp [admitNew, admitOld, hh]
    | some r => simp [admitNew, admitOld, agreeResident, hh]

/-- An accepted resident agrees with the frame's decoded twin. -/
theorem resident_agrees (f : Frame) (r : Envelope) (leaf : Nat)
    (h : agreeResident H fold f r = some leaf) :
    (commitment H fold f.payload.position (decode f.payload)).1 =
      (commitment H fold f.payload.position r).1 ∧
    leaf = (commitment H fold f.payload.position r).2 := by
  unfold agreeResident at h
  split at h
  · rename_i hc
    obtain ⟨⟨hh, _⟩, hr⟩ := hc
    simp only [Option.some.injEq] at h
    exact ⟨by rw [hr, hh]; rfl, h.symm⟩
  · simp at h

theorem admitted_leaf_eq_frame_leaf (hH : Function.Injective H) (hF : FoldInjective fold)
    (f : Frame) (resident : Option Envelope) (entry : Entry) (e : Envelope) (leaf : Nat)
    (h : admitNew H fold f resident entry = some (e, leaf)) :
    leaf = H f.payload.canonical := by
  cases resident with
  | none =>
    simp only [admitNew] at h
    split at h
    · simp only [Option.some.injEq, Prod.mk.injEq] at h
      rw [← h.2]; rfl
    · simp at h
  | some r =>
    simp only [admitNew] at h
    cases ha : agreeResident H fold f r with
    | none => simp [ha] at h
    | some l =>
      simp only [ha, Option.map_some, Option.some.injEq, Prod.mk.injEq] at h
      obtain ⟨hc, hl⟩ := resident_agrees H fold f r l ha
      obtain ⟨hauth, _⟩ := agreement_fixes_authority H fold hH hF _ _ _ hc
      rw [← h.2, hl]
      show H r.auth = H f.payload.canonical
      rw [← hauth]; rfl

/-- Every capture consumer reads authoritative fields and recorded inputs only. -/
theorem admitted_consumers_agree (hH : Function.Injective H) (hF : FoldInjective fold)
    (f : Frame) (resident : Option Envelope) (entry : Entry) (e : Envelope) (leaf : Nat)
    (h : admitNew H fold f resident entry = some (e, leaf)) {α : Type}
    (view : List Nat → List Nat → α) :
    view e.auth e.inputs = view (decode f.payload).auth (decode f.payload).inputs := by
  cases resident with
  | none =>
    simp only [admitNew] at h
    split at h
    · simp only [Option.some.injEq, Prod.mk.injEq] at h
      rw [← h.1]
    · simp at h
  | some r =>
    simp only [admitNew] at h
    cases ha : agreeResident H fold f r with
    | none => simp [ha] at h
    | some l =>
      simp only [ha, Option.map_some, Option.some.injEq, Prod.mk.injEq] at h
      obtain ⟨hc, _⟩ := resident_agrees H fold f r l ha
      obtain ⟨hauth, hin⟩ := agreement_fixes_authority H fold hH hF _ _ _ hc
      rw [← h.1, ← hauth, ← hin]

theorem admit_refuses_foreign_resident (hH : Function.Injective H) (hF : FoldInjective fold)
    (f : Frame) (r : Envelope) (entry : Entry)
    (hforeign : r.auth ≠ f.payload.canonical ∨ r.inputs ≠ f.payload.inputs) :
    admitNew H fold f (some r) entry = none := by
  cases ha : agreeResident H fold f r with
  | none => simp [admitNew, ha]
  | some l =>
    obtain ⟨hc, _⟩ := resident_agrees H fold f r l ha
    obtain ⟨hauth, hin⟩ := agreement_fixes_authority H fold hH hF _ _ _ hc
    simp only [decode] at hauth hin
    rcases hforeign with hf | hf
    · exact absurd hauth.symm hf
    · exact absurd hin.symm hf

/-! ## The capture over every uncovered commit -/

structure Commit where
  frame : Frame
  resident : Option Envelope
  entry : Entry
  frameBytes : Nat
  logicalBytes : Nat
  /-- The decode's request beyond the held frame: expansion plus quote. -/
  decodeBytes : Nat

/-- What the original image and the index rows read from one commit. -/
abbrev Row := List Nat × List Nat × Nat

def rowNew (c : Commit) : Option Row :=
  (admitNew H fold c.frame c.resident c.entry).map fun x => (x.1.auth, x.1.inputs, x.2)

def rowOld (c : Commit) : Option Row :=
  (admitOld H fold c.frame c.resident c.entry).map fun _ =>
    ((decode c.frame.payload).auth, (decode c.frame.payload).inputs, H c.frame.payload.canonical)

def captureWith (row : Commit → Option Row) : List Commit → Option (List Row)
  | [] => some []
  | c :: cs =>
    match row c, captureWith row cs with
    | some r, some rest => some (r :: rest)
    | _, _ => none

theorem row_new_eq_old (hH : Function.Injective H) (hF : FoldInjective fold) (c : Commit) :
    rowNew H fold c = rowOld H fold c := by
  have hacc := admit_accepts_iff H fold c.frame c.resident c.entry
  cases hnew : admitNew H fold c.frame c.resident c.entry with
  | none =>
    cases hold : admitOld H fold c.frame c.resident c.entry with
    | none => simp [rowNew, rowOld, hnew, hold]
    | some d => simp [hnew, hold] at hacc
  | some x =>
    obtain ⟨e, leaf⟩ := x
    cases hold : admitOld H fold c.frame c.resident c.entry with
    | none => simp [hnew, hold] at hacc
    | some d =>
      have ha := admitted_consumers_agree H fold hH hF _ _ _ e leaf hnew (fun a _ => a)
      have hi := admitted_consumers_agree H fold hH hF _ _ _ e leaf hnew (fun _ i => i)
      have hl := admitted_leaf_eq_frame_leaf H fold hH hF _ _ _ e leaf hnew
      simp only [rowNew, rowOld, hnew, hold, Option.map_some, ha, hi, hl]

theorem capture_new_eq_old (hH : Function.Injective H) (hF : FoldInjective fold)
    (cs : List Commit) : captureWith (rowNew H fold) cs = captureWith (rowOld H fold) cs := by
  induction cs with
  | nil => rfl
  | cons c cs ih => simp only [captureWith, row_new_eq_old H fold hH hF c, ih]

/-! ## Memory and work -/

def sum : List Nat → Nat
  | [] => 0
  | x :: xs => x + sum xs

/-- Superseded admission peak: the held frame and its decode. -/
def admissionOld (c : Commit) : Nat := c.frameBytes + c.decodeBytes

/-- New admission peak: a resident commit holds its frame and its cut pieces;
a commit without a resident still decodes, then cuts its pieces. -/
def admissionNew (c : Commit) : Nat :=
  match c.resident with
  | some _ => 2 * c.frameBytes
  | none => 2 * c.frameBytes + c.decodeBytes

theorem admission_new_lt_old (c : Commit) (r : Envelope) (hr : c.resident = some r)
    (hdecode : c.frameBytes < c.decodeBytes) : admissionNew c < admissionOld c := by
  simp only [admissionNew, admissionOld, hr]; omega

/-- Canonical output: the superseded capture held every frame and copied each
into pieces beside it; the new one holds only the pieces it already cut. -/
def outputOld (cs : List Commit) : Nat := 2 * sum (cs.map (·.frameBytes))
def outputNew (cs : List Commit) : Nat := sum (cs.map (·.frameBytes))

theorem output_new_le_old (cs : List Commit) : outputNew cs ≤ outputOld cs := by
  unfold outputNew outputOld; omega

/-- Immediate placement retains the original frame and one encoded member.
Cold admission still retains the decoded owner. The locator roster is separate. -/
def streamedAdmission (c : Commit) (memberBytes : Nat) : Nat :=
  c.frameBytes + min c.frameBytes memberBytes +
    (if c.resident.isSome then 0 else c.decodeBytes)

theorem streamed_admission_le_retained (c : Commit) (memberBytes : Nat) :
    streamedAdmission c memberBytes ≤ admissionNew c := by
  have bound := Nat.min_le_left c.frameBytes memberBytes
  cases h : c.resident <;> simp [streamedAdmission, admissionNew, h] <;> omega

/-- A destination may keep the preceding bounded batch until it accepts the
next encoded member. Ownership transfers without copying the member bytes. -/
theorem batched_admission_envelope (c : Commit) (memberBytes pending : Nat)
    (bounded : pending ≤ 4 * 1024 * 1024) :
    streamedAdmission c memberBytes + pending ≤ admissionNew c + 4 * 1024 * 1024 :=
  Nat.add_le_add (streamed_admission_le_retained c memberBytes) bounded

/-- Request work: seal, expansion copy, decode, canonical check and two
commitments before; a resident commit now needs the seal, one streamed
expansion and one commitment. -/
def workOld (c : Commit) : Nat := c.frameBytes + 5 * c.logicalBytes
def workNew (c : Commit) : Nat :=
  match c.resident with
  | some _ => c.frameBytes + 2 * c.logicalBytes
  | none => workOld c

theorem work_new_le_old (c : Commit) : workNew c ≤ workOld c := by
  unfold workNew workOld; split <;> omega

theorem work_new_linear (cs : List Commit) :
    sum (cs.map workNew) ≤ 5 * sum (cs.map (fun c => c.frameBytes + c.logicalBytes)) := by
  induction cs with
  | nil => exact Nat.zero_le _
  | cons c cs ih =>
    simp only [List.map, sum] at *
    have : workNew c ≤ 5 * (c.frameBytes + c.logicalBytes) := by
      unfold workNew workOld; split <;> omega
    omega

/-! ## Vectors: the measured 20k-document close capture

One resident ingest frame of 100,677,160 bytes. Its superseded decode first
expanded 138,855,863 logical bytes beside the frame and then requested
338,276,423 bytes of decode transient. The maintenance allowance is 256 MiB. -/

def ingest : Commit :=
  ⟨⟨⟨1, [], [], true⟩, 0⟩, some ⟨[], [], []⟩, ⟨0⟩, 100677160, 138855863, 138855863 + 338276423⟩
def allowance : Nat := 268435456

theorem vector_old_refused : allowance < admissionOld ingest := by decide
theorem vector_new_fits : admissionNew ingest < allowance := by decide
theorem vector_streamed_keeps_one_piece :
    streamedAdmission ingest (4 * 1024 * 1024) < admissionNew ingest := by decide

/-! ## Mutant -/

/-- Compares the resident with the header but skips the streamed logical proof. -/
def agreeUnproved (f : Frame) (r : Envelope) : Option Nat :=
  if (commitment H fold f.payload.position r).1 = f.header
  then some (commitment H fold f.payload.position r).2 else none

/-- A frame whose tokens expand to `[7]` but whose resealed header names the
resident `[8, 9]`. The unproved comparison admits that resident; the
streamed proof refuses it. -/
def forged : Frame := ⟨⟨1, [7], [], true⟩, 19⟩
def foreign : Envelope := ⟨[8, 9], [], []⟩

theorem mutant_unproved_header_is_caught :
    (agreeUnproved List.sum (fun a b c d => a + b + c + d) forged foreign).isSome ∧
    agreeResident List.sum (fun a b c d => a + b + c + d) forged foreign = none := by
  decide

/-- Proves the header from the streamed digest but skips the framing check. -/
def agreeFramingUnchecked (f : Frame) (r : Envelope) : Option Nat :=
  if f.header = logical H fold f.payload ∧ (commitment H fold f.payload.position r).1 = f.header
  then some (commitment H fold f.payload.position r).2 else none

/-- The resident's own leaves under a permuted outer map: the digest and the
resident's commitment both equal the header, but readmission refuses it. -/
def reframed : Frame := ⟨⟨1, [7], [], false⟩, 9⟩
def own : Envelope := ⟨[7], [], []⟩

theorem mutant_unchecked_framing_is_caught :
    (agreeFramingUnchecked List.sum (fun a b c d => a + b + c + d) reframed own).isSome ∧
    admitOld List.sum (fun a b c d => a + b + c + d) reframed (some own) ⟨9⟩ = none ∧
    admitNew List.sum (fun a b c d => a + b + c + d) reframed (some own) ⟨9⟩ = none := by
  decide

end CaptureResidentEnvelope
