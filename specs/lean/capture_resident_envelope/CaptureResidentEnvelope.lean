/-
Complete Native checkpoint capture keeps the resident envelope and the
envelope leaf its agreement already folded, instead of a decoded twin per
uncovered commit and a second expansion of every original frame.

Mirrors (worth-relational-durability `durability/`, worth-relational-branch)
  authority/checkpoint_complete/source.rs     `read_canonical`,
                                              `admitted_envelope`      -> `captureNew`, `admitNew`
  authority/checkpoint_complete/original_image.rs
                                              `Canonical::serialize`   -> `leafNew`
  canonical_commit_artifact/request_agreement.rs
                                              `agreed_envelope_leaf_for_request` -> `agreeLeaf`
  history/commit/payload_commitment.rs        `payload_commitment_in_context`    -> `commitment`
  (master `e74cb47828`)  `read_canonical` + `canonical_leaf_from_verified_frame`
                                              -> `captureOld`, `admitOld`, `leafOld`

Capture reads every uncovered original frame, decodes it under the request
and proves it against the commit's resident envelope by the positioned
payload commitment: one leaf over the position, one over the authoritative
projection, one over the recorded original inputs. The superseded capture
then retained the decoded envelope, so a capture held one decoded copy per
uncovered commit for its whole life (8.4 times the frame bytes in the
GAP-019 SACE scale court: 58 MB per 6.9 MB frame), and the original image
expanded each frame again to hash its canonical field. At 10k symbols the
close and automatic captures were refused under the 256 MiB maintenance
allowance, no checkpoint ever landed, and every cold reopen replayed the
whole journal.

An envelope is modelled by the bytes of its authoritative projection, its
recorded inputs and live state no commitment covers (diagnostics, derived
caches). A frame payload carries the position, canonical and inputs field
values; decode accepts it only when it is the canonical encoding of the
decoded envelope, which carries no live state. `H` is the leaf hash and
`fold` the leaf combiner, both parameters; collision resistance enters only
as explicit hypotheses (`Function.Injective H`, `FoldInjective fold`).

  * `admit_accepts_iff`: the new admission accepts exactly when the
    superseded admission accepts, resident or journal-backed;
  * `admitted_leaf_eq_frame_leaf`: the carried leaf is exactly the hash of
    the frame's canonical field that the original image used to recompute;
  * `admitted_consumers_agree`: under collision resistance an accepted
    resident envelope agrees with the decoded twin on every authoritative
    field and the recorded inputs, so every capture consumer reads the same
    value from either (`capture_new_eq_old`);
  * `admit_refuses_foreign_resident`: a resident body the frame does not
    encode is refused (the corruption-rejection twin);
  * `retained_new_le`, `retained_old_ge`, `retained_new_le_old`: the new
    capture retains the frames plus at most one decoded envelope, the old one
    every decoded envelope; `work_new_add`: two O(payload) passes per commit
    fewer, all other passes unchanged;
  * `vector_*`: the 10k-symbol SACE capture from the measured run;
  * `mutant_unverified_resident_is_caught`: keeping a resident envelope
    without the agreement keeps a body the frame does not encode.
-/

-- proof-mirror: crates/worth-relational-durability/src/durability/authority/checkpoint_complete/source.rs:210-275 sha256:9a017b2ebd77a0e93e944048bebffdecb4def6cfaf5f8b246d9d523bacfeef53
-- proof-mirror: crates/worth-relational-durability/src/durability/authority/checkpoint_complete/source.rs:278-318 sha256:ff2eb07e0fb832315bb467c685790e51e4076fd274642b8e80c9941d9dd9e233
-- proof-mirror: crates/worth-relational-durability/src/durability/authority/checkpoint_complete/original_image.rs:43-76 sha256:a0e0a014b70e43e3c8fc807491a4e57aebd8b4ca1ea8957600bc647d7ec2b4be
-- proof-mirror: crates/worth-relational-durability/src/durability/canonical_commit_artifact/request_agreement.rs:37-59 sha256:082bb22044d1254eb514474eb0d3238a90a20b7d4efed6342beb85bf228b0b9e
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
deriving DecidableEq, Repr

/-- Decode refuses a non-canonical payload; a decoded envelope has no live state. -/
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

/-- Superseded admission: the decoded twin is retained. -/
def admitOld (p : Payload) (resident : Option Envelope) (entry : Entry) : Option Envelope :=
  match resident with
  | some r =>
    if (commitment H fold p.position (decode p)).1 = (commitment H fold p.position r).1
    then some (decode p) else none
  | none =>
    if entry.digest = (commitment H fold p.position (decode p)).1
    then some (decode p) else none

/-- `canonical_leaf_from_verified_frame`: expand and hash the canonical field. -/
def leafOld (p : Payload) : Nat := H p.canonical

/-- `agreed_envelope_leaf_for_request`: the decoded original's leaf on agreement. -/
def agreeLeaf (position : Nat) (decoded r : Envelope) : Option Nat :=
  if (commitment H fold position decoded).1 = (commitment H fold position r).1
  then some (commitment H fold position decoded).2 else none

/-- `admitted_envelope`: the resident envelope (else the decoded one) and the
folded leaf. -/
def admitNew (p : Payload) (resident : Option Envelope) (entry : Entry) :
    Option (Envelope × Nat) :=
  match resident with
  | some r => (agreeLeaf H fold p.position (decode p) r).map fun leaf => (r, leaf)
  | none =>
    if entry.digest = (commitment H fold p.position (decode p)).1
    then some (decode p, (commitment H fold p.position (decode p)).2) else none

/-- Collision resistance of the leaf combiner, as a hypothesis. -/
def FoldInjective : Prop :=
  ∀ p a l i p' a' l' i', fold p a l i = fold p' a' l' i' → l = l' ∧ i = i'

theorem agreement_fixes_authority (hH : Function.Injective H) (hF : FoldInjective fold)
    (position : Nat) (d r : Envelope)
    (h : (commitment H fold position d).1 = (commitment H fold position r).1) :
    d.auth = r.auth ∧ d.inputs = r.inputs := by
  obtain ⟨hl, hi⟩ := hF _ _ _ _ _ _ _ _ h
  exact ⟨hH hl, hH hi⟩

theorem admit_accepts_iff (p : Payload) (resident : Option Envelope) (entry : Entry) :
    (admitNew H fold p resident entry).isSome = (admitOld H fold p resident entry).isSome := by
  cases resident with
  | none =>
    by_cases hc : entry.digest = (commitment H fold p.position (decode p)).1 <;>
      simp [admitNew, admitOld, hc]
  | some r =>
    by_cases hc : (commitment H fold p.position (decode p)).1 =
        (commitment H fold p.position r).1 <;>
      simp [admitNew, admitOld, agreeLeaf, hc]

theorem admitted_leaf_eq_frame_leaf (p : Payload) (resident : Option Envelope) (entry : Entry)
    (e : Envelope) (leaf : Nat) (h : admitNew H fold p resident entry = some (e, leaf)) :
    leaf = leafOld H p := by
  cases resident with
  | none =>
    by_cases hc : entry.digest = (commitment H fold p.position (decode p)).1
    · simp only [admitNew, hc, ite_true, Option.some.injEq, Prod.mk.injEq] at h
      rw [← h.2]; rfl
    · simp [admitNew, hc] at h
  | some r =>
    by_cases hc : (commitment H fold p.position (decode p)).1 =
        (commitment H fold p.position r).1
    · simp only [admitNew, agreeLeaf, hc, ite_true, Option.map_some, Option.some.injEq,
        Prod.mk.injEq] at h
      rw [← h.2]; rfl
    · simp [admitNew, agreeLeaf, hc] at h

/-- Every capture consumer reads authoritative fields and recorded inputs only. -/
theorem admitted_consumers_agree (hH : Function.Injective H) (hF : FoldInjective fold)
    (p : Payload) (resident : Option Envelope) (entry : Entry) (e : Envelope) (leaf : Nat)
    (h : admitNew H fold p resident entry = some (e, leaf)) {α : Type}
    (view : List Nat → List Nat → α) :
    view e.auth e.inputs = view (decode p).auth (decode p).inputs := by
  cases resident with
  | none =>
    by_cases hc : entry.digest = (commitment H fold p.position (decode p)).1
    · simp only [admitNew, hc, ite_true, Option.some.injEq, Prod.mk.injEq] at h
      rw [← h.1]
    · simp [admitNew, hc] at h
  | some r =>
    by_cases hc : (commitment H fold p.position (decode p)).1 =
        (commitment H fold p.position r).1
    · simp only [admitNew, agreeLeaf, hc, ite_true, Option.map_some, Option.some.injEq,
        Prod.mk.injEq] at h
      obtain ⟨ha, hi⟩ := agreement_fixes_authority H fold hH hF _ _ _ hc
      rw [← h.1, ← ha, ← hi]
    · simp [admitNew, agreeLeaf, hc] at h

theorem admit_refuses_foreign_resident (hH : Function.Injective H) (hF : FoldInjective fold)
    (p : Payload) (r : Envelope) (entry : Entry)
    (hforeign : r.auth ≠ p.canonical ∨ r.inputs ≠ p.inputs) :
    admitNew H fold p (some r) entry = none := by
  by_cases hc : (commitment H fold p.position (decode p)).1 =
      (commitment H fold p.position r).1
  · obtain ⟨ha, hi⟩ := agreement_fixes_authority H fold hH hF _ _ _ hc
    simp only [decode] at ha hi
    rcases hforeign with hf | hf
    · exact absurd ha.symm hf
    · exact absurd hi.symm hf
  · simp [admitNew, agreeLeaf, hc]

/-! ## The capture over every uncovered commit -/

structure Commit where
  payload : Payload
  resident : Option Envelope
  entry : Entry
  frameBytes : Nat
  decodedBytes : Nat
  logicalBytes : Nat

/-- What the original image and the index rows read from one commit. -/
abbrev Row := List Nat × List Nat × Nat

def rowNew (c : Commit) : Option Row :=
  (admitNew H fold c.payload c.resident c.entry).map fun x => (x.1.auth, x.1.inputs, x.2)

def rowOld (c : Commit) : Option Row :=
  (admitOld H fold c.payload c.resident c.entry).map fun e =>
    (e.auth, e.inputs, leafOld H c.payload)

def captureWith (row : Commit → Option Row) : List Commit → Option (List Row)
  | [] => some []
  | c :: cs =>
    match row c, captureWith row cs with
    | some r, some rest => some (r :: rest)
    | _, _ => none

theorem row_new_eq_old (hH : Function.Injective H) (hF : FoldInjective fold) (c : Commit) :
    rowNew H fold c = rowOld H fold c := by
  have hacc := admit_accepts_iff H fold c.payload c.resident c.entry
  cases hnew : admitNew H fold c.payload c.resident c.entry with
  | none =>
    cases hold : admitOld H fold c.payload c.resident c.entry with
    | none => simp [rowNew, rowOld, hnew, hold]
    | some d => simp [hnew, hold] at hacc
  | some x =>
    obtain ⟨e, leaf⟩ := x
    cases hold : admitOld H fold c.payload c.resident c.entry with
    | none => simp [hnew, hold] at hacc
    | some d =>
      have hd : d = decode c.payload := by
        cases hr : c.resident with
        | none =>
          simp only [admitOld, hr] at hold
          split at hold <;> simp_all
        | some r =>
          simp only [admitOld, hr] at hold
          split at hold <;> simp_all
      have ha := admitted_consumers_agree H fold hH hF _ _ _ e leaf hnew (fun a _ => a)
      have hi := admitted_consumers_agree H fold hH hF _ _ _ e leaf hnew (fun _ i => i)
      have hl := admitted_leaf_eq_frame_leaf H fold _ _ _ e leaf hnew
      simp only [rowNew, rowOld, hnew, hold, Option.map_some, hd, ha, hi, hl]

theorem capture_new_eq_old (hH : Function.Injective H) (hF : FoldInjective fold)
    (cs : List Commit) : captureWith (rowNew H fold) cs = captureWith (rowOld H fold) cs := by
  induction cs with
  | nil => rfl
  | cons c cs ih => simp only [captureWith, row_new_eq_old H fold hH hF c, ih]

/-! ## Retained memory and work -/

def sum : List Nat → Nat
  | [] => 0
  | x :: xs => x + sum xs

def maxOf : List Nat → Nat
  | [] => 0
  | x :: xs => max x (maxOf xs)

/-- Superseded peak: every frame and every decoded twin retained together. -/
def retainedOld (cs : List Commit) : Nat :=
  sum (cs.map (·.frameBytes)) + sum (cs.map (·.decodedBytes))

/-- New peak: retained frames plus the one decode in flight. -/
def retainedNew (cs : List Commit) : Nat :=
  sum (cs.map (·.frameBytes)) + maxOf (cs.map (·.decodedBytes))

theorem maxOf_le_sum (xs : List Nat) : maxOf xs ≤ sum xs := by
  induction xs with
  | nil => exact Nat.le_refl 0
  | cons x xs ih => simp only [maxOf, sum]; omega

theorem retained_new_le_old (cs : List Commit) : retainedNew cs ≤ retainedOld cs := by
  unfold retainedNew retainedOld
  have := maxOf_le_sum (cs.map (·.decodedBytes))
  omega

theorem maxOf_le (xs : List Nat) (bound : Nat) (h : ∀ x ∈ xs, x ≤ bound) :
    maxOf xs ≤ bound := by
  induction xs with
  | nil => exact Nat.zero_le _
  | cons x xs ih =>
    simp only [maxOf]
    exact Nat.max_le.mpr ⟨h x (by simp), ih (fun y hy => h y (by simp [hy]))⟩

theorem retained_new_le (cs : List Commit) (bound : Nat)
    (h : ∀ c ∈ cs, c.decodedBytes ≤ bound) :
    retainedNew cs ≤ sum (cs.map (·.frameBytes)) + bound := by
  unfold retainedNew
  have := maxOf_le (cs.map (·.decodedBytes)) bound (by
    intro x hx
    obtain ⟨c, hc, rfl⟩ := List.mem_map.mp hx
    exact h c hc)
  omega

theorem retained_old_ge (cs : List Commit) :
    sum (cs.map (·.decodedBytes)) ≤ retainedOld cs := by
  unfold retainedOld; omega

/-- Request work per commit: seal, expand, decode, canonical check and the two
commitments; the superseded capture then expanded and hashed once more. -/
def workNew (c : Commit) : Nat := c.frameBytes + 5 * c.logicalBytes
def workOld (c : Commit) : Nat := workNew c + 2 * c.logicalBytes

theorem work_new_add (cs : List Commit) :
    sum (cs.map workNew) + 2 * sum (cs.map (·.logicalBytes)) = sum (cs.map workOld) := by
  induction cs with
  | nil => rfl
  | cons c cs ih => simp only [List.map, sum, workOld] at *; omega

theorem work_new_linear (cs : List Commit) :
    sum (cs.map workNew) ≤ 6 * sum (cs.map (fun c => c.frameBytes + c.logicalBytes)) := by
  induction cs with
  | nil => exact Nat.zero_le _
  | cons c cs ih => simp only [List.map, sum, workNew] at *; omega

/-! ## Vectors: the 10k-symbol SACE close capture (measured)

Ten import frames of about 6.94 MB each decode to about 58 MB; the five small
commits are omitted. The maintenance allowance is 256 MiB. -/

def importFrame : Commit := ⟨⟨0, [], []⟩, none, ⟨0⟩, 6941884, 58050000, 0⟩
def tenK : List Commit := List.replicate 10 importFrame
def allowance : Nat := 268435456

theorem vector_old_refused : allowance < retainedOld tenK := by decide
theorem vector_new_fits : retainedNew tenK < allowance := by decide

/-! ## Mutant -/

/-- Keeps the resident envelope with the folded leaf but skips the agreement. -/
def admitUnverified (p : Payload) (r : Envelope) : Envelope × Nat :=
  (r, (commitment H fold p.position (decode p)).2)

theorem mutant_unverified_resident_is_caught :
    (admitUnverified List.length (fun a b c d => a + b + c + d) ⟨1, [7], []⟩
        ⟨[8], [], []⟩).1.auth ≠ (decode ⟨1, [7], []⟩).auth := by decide

end CaptureResidentEnvelope
