/-
Live Native evidence for a just-published Relational commit.

Mirrors
  crates/worth-relational-branch/src/history/commit/envelope_residency/live_publication.rs
    * `live_journal_index`            -> `liveIndex`
  crates/worth-relational-durability/src/branch/recorded_basis/published_export.rs
    * `live_description`              -> `liveDescription`
    * `export_live_published_component` -> `combined`
      (any declined live proof falls back to the full export)
  crates/worth-relational-durability/src/branch/recorded_basis/export.rs
    * `export_retained_component`, journal arm -> `full`
      (readback, frame-digest check against the index entry, decode, two
       envelope digests, entry agreement)
  crates/worth-relational-branch/src/history/commit/envelope_residency.rs
    * `bind_performed` (journal arm)  -> `bindPerformed`
  .../envelope_residency/demand.rs, `demand` readmission -> `demandReadmit`
  .../envelope_residency/recovered_position.rs           -> `bindRecovered`

A Journal-backed cell's resident position is installed only by those three
installers, and each authenticates the index entry's payload digest against
that exact envelope allocation (`installers_authenticate`). Under that
invariant:
  * `live_equals_full`: when the live gate and the guards accept and the
    stored frame is the committed one, the live path returns exactly the
    `(commit, position, digest)` the full readback-and-rehash path returns;
  * `combined_equals_full`: so the exported port answer equals the full
    export's answer on undamaged storage, whether or not the live gate holds;
  * `live_digest_authenticated`: an accepted digest is the payload commitment
    of the basis's own envelope at the accepted position (no forged proof);
  * the `*_declines` theorems: recorded damage, Memory or selected-checkpoint
    backing, a missing or different resident allocation, a position, receipt,
    commit, version, discovery or root mismatch never accept on the live path;
  * `live_cost_constant`, `full_cost_grows`: the live path performs a fixed
    number of constant-size steps with zero Store reads, frame decodes and
    envelope hashes, whatever the payload size; the full path reads, decodes
    and hashes payload-sized bytes.
-/
-- proof-mirror: crates/worth-relational-branch/src/history/commit/envelope_residency/live_publication.rs:12-26 sha256:cc6adf4f03808e44b0b68d9d44bef177e48034e6fd893d3a605a677667826985
-- proof-mirror: crates/worth-relational-durability/src/branch/recorded_basis/published_export.rs:27-112 sha256:df78685090a89e0f979694775d15381c25ca6bcba0f5654b9321e5b7ace95b25
-- proof-mirror: crates/worth-relational-durability/src/branch/recorded_basis/export.rs:71-119 sha256:8aed6977054eb7767ada1d5335987fa5ec0f059629911a18d411e7fdd66f4588

namespace LiveNativeEvidence

/-- `RelationalCommitReceipt`: id, version and the payload-free rest. -/
structure Receipt where
  id : Nat
  version : Nat
  rest : Nat
  deriving DecidableEq

/-- The logical envelope body: receipt, discovery and the payload body. -/
structure Content where
  receipt : Receipt
  discovery : Nat
  body : Nat
  deriving DecidableEq

/-- One `Arc<CanonicalCommitEnvelope>` allocation. `Arc::ptr_eq` compares the
    allocation identity, and one allocation has one immutable content, so
    pointer equality is equality of the whole value. -/
structure Envelope where
  ident : Nat
  content : Content
  deriving DecidableEq

/-- `RelationalCommitIndexEntry` (schema version omitted: not consulted). -/
structure Entry where
  receipt : Receipt
  discovery : Nat
  position : Nat
  root : Nat
  digest : Nat
  deriving DecidableEq

inductive Backing where
  | memory
  | checkpoint
  | journal
  deriving DecidableEq

/-- `EnvelopeState`: backing (with its entry), damage and resident position. -/
structure Cell where
  backing : Backing
  damaged : Bool
  entry : Entry
  resident : Option (Nat × Envelope)
  deriving DecidableEq

/-- The basis target and its root evidence. -/
structure Target where
  commitId : Nat
  version : Nat
  roots : Nat
  deriving DecidableEq

structure Description where
  receipt : Receipt
  position : Nat
  digest : Nat
  deriving DecidableEq

-- `digest_envelope_*`: the payload commitment of a positioned content.
variable (dig : Nat → Content → Nat)

/-! ## The installers and their invariant -/

/-- Every Journal resident is at its entry's position and the entry's digest
    is the commitment of that resident content. -/
def Authenticated (c : Cell) : Prop :=
  c.backing = .journal →
    ∀ p r, c.resident = some (p, r) → p = c.entry.position ∧ c.entry.digest = dig p r.content

/-- `bind_performed`, journal arm: the medium encoded `e` at `p` and its entry
    records exactly that artifact's digest (`RelationalDurableMediumBinding::publish`). -/
def bindPerformed (c : Cell) (p : Nat) (e : Envelope) (en : Entry)
    (_encoded : en.position = p ∧ en.digest = dig p e.content) : Cell :=
  { c with backing := .journal, entry := en, resident := some (p, e) }

/-- `demand`: a readmitted frame passed `check_index` (position and frame
    digest equal the entry's) and the frame's own digest verification. -/
def demandReadmit (c : Cell) (p : Nat) (e : Envelope)
    (_verified : p = c.entry.position ∧ c.entry.digest = dig p e.content) : Cell :=
  { c with resident := some (p, e) }

/-- `bind_recovered_positioned`: refuses unless the entry digest equals the
    recomputed commitment; otherwise installs the resident. -/
def bindRecovered (c : Cell) (p : Nat) (e : Envelope) : Cell :=
  if p = c.entry.position ∧ c.entry.digest = dig p e.content then
    { c with resident := some (p, e) }
  else c

theorem installers_authenticate (c : Cell) (p : Nat) (e : Envelope) (en : Entry)
    (h : Authenticated dig c) :
    (∀ enc, Authenticated dig (bindPerformed dig c p e en enc)) ∧
    (∀ ver, Authenticated dig (demandReadmit dig c p e ver)) ∧
    Authenticated dig (bindRecovered dig c p e) := by
  refine ⟨?_, ?_, ?_⟩
  · intro enc _ p' r' hr
    simp [bindPerformed] at hr
    obtain ⟨rfl, rfl⟩ := hr
    exact ⟨enc.1.symm, enc.2⟩
  · intro ver _ p' r' hr
    simp [demandReadmit] at hr
    obtain ⟨rfl, rfl⟩ := hr
    exact ver
  · unfold bindRecovered
    split
    · rename_i hv
      intro _ p' r' hr
      simp at hr
      obtain ⟨rfl, rfl⟩ := hr
      exact hv
    · exact h

/-! ## The live path -/

/-- `live_journal_index`: one locked read of the cell. -/
def liveIndex (c : Cell) (e : Envelope) : Option Entry :=
  if c.damaged then none
  else
    match c.backing, c.resident with
    | .journal, some (p, r) => if r = e ∧ p = c.entry.position then some c.entry else none
    | _, _ => none

/-- `live_description`: exact agreement of entry, envelope, target and root. -/
def liveDescription (t : Target) (basisRoots : Option Nat) (e : Envelope) (en : Entry) :
    Option Description :=
  if en.receipt = e.content.receipt ∧ en.receipt.id = t.commitId ∧
      en.receipt.version = t.version ∧ en.discovery = e.content.discovery ∧
      en.root = t.roots ∧ basisRoots = some t.roots then
    some ⟨e.content.receipt, en.position, en.digest⟩
  else none

def live (c : Cell) (t : Target) (basisRoots : Option Nat) (e : Envelope) :
    Option Description :=
  (liveIndex c e).bind (liveDescription t basisRoots e)

/-! ## The full readback path -/

/-- What the Store returns for the entry's frame. -/
inductive Stored where
  | intact (content : Content)
  | damaged
  deriving DecidableEq

/-- `readmit_original_positioned`: refuses on recorded damage or damaged
    bytes; an intact frame passes `check_index` only when its digest is the
    entry's, then decodes to its content at the entry position. -/
def readback (c : Cell) (s : Stored) : Option (Nat × Content) :=
  if c.damaged then none
  else
    match c.backing, s with
    | .memory, _ => none
    | _, .damaged => none
    | _, .intact sc =>
      if dig c.entry.position sc = c.entry.digest then some (c.entry.position, sc) else none

/-- `export_retained_component`, the journal arm. -/
def full (c : Cell) (s : Stored) (t : Target) (basisRoots : Option Nat) (e : Envelope) :
    Option Description :=
  match readback dig c s with
  | none => none
  | some (p, sc) =>
    if sc.receipt.id = t.commitId ∧ sc.receipt.version = t.version ∧
        basisRoots = some t.roots ∧ dig p sc = dig p e.content ∧
        c.entry.receipt = e.content.receipt ∧ c.entry.discovery = e.content.discovery ∧
        c.entry.position = p ∧ c.entry.root = t.roots then
      some ⟨e.content.receipt, p, c.entry.digest⟩
    else none

/-- `export_live_published_component`: a declined live proof falls back. -/
def combined (c : Cell) (s : Stored) (t : Target) (basisRoots : Option Nat) (e : Envelope) :
    Option Description :=
  match live c t basisRoots e with
  | some d => some d
  | none => full dig c s t basisRoots e

/-- The Store holds what the live cutover published: the resident's content. -/
def Faithful (c : Cell) (s : Stored) : Prop :=
  ∀ p r, c.resident = some (p, r) → s = .intact r.content

theorem liveIndex_spec {c : Cell} {e : Envelope} {en : Entry} (h : liveIndex c e = some en) :
    c.damaged = false ∧ c.backing = .journal ∧ c.resident = some (c.entry.position, e) ∧
      en = c.entry := by
  unfold liveIndex at h
  split at h
  · contradiction
  · rename_i hd
    split at h
    · rename_i p r hb hr
      split at h
      · rename_i hv
        obtain ⟨rfl, rfl⟩ := hv
        simp at h
        exact ⟨by simpa using hd, hb, hr, h.symm⟩
      · contradiction
    · contradiction

theorem liveDescription_spec {t : Target} {br : Option Nat} {e : Envelope} {en : Entry}
    {d : Description} (h : liveDescription t br e en = some d) :
    (en.receipt = e.content.receipt ∧ en.receipt.id = t.commitId ∧
      en.receipt.version = t.version ∧ en.discovery = e.content.discovery ∧
      en.root = t.roots ∧ br = some t.roots) ∧
      d = ⟨e.content.receipt, en.position, en.digest⟩ := by
  unfold liveDescription at h
  split at h
  · rename_i hv
    simp at h
    exact ⟨hv, h.symm⟩
  · contradiction

/-- Equivalence: an accepted live answer is the full path's answer. -/
theorem live_equals_full (c : Cell) (s : Stored) (t : Target) (br : Option Nat) (e : Envelope)
    (d : Description) (hAuth : Authenticated dig c) (hStore : Faithful c s)
    (hLive : live c t br e = some d) : full dig c s t br e = some d := by
  unfold live at hLive
  cases hi : liveIndex c e with
  | none => simp [hi] at hLive
  | some en =>
    simp [hi] at hLive
    obtain ⟨hd, hb, hr, rfl⟩ := liveIndex_spec hi
    obtain ⟨⟨hRec, hId, hVer, hDisc, hRoot, hBr⟩, rfl⟩ := liveDescription_spec hLive
    obtain ⟨-, hDig⟩ := hAuth hb _ _ hr
    have hs := hStore _ _ hr
    subst hs
    rw [hRec] at hId hVer
    simp [full, readback, hd, hb, hDig, hRec, hId, hVer, hDisc, hRoot, hBr]

/-- On undamaged storage the port's answer is the full export's answer. -/
theorem combined_equals_full (c : Cell) (s : Stored) (t : Target) (br : Option Nat)
    (e : Envelope) (hAuth : Authenticated dig c) (hStore : Faithful c s) :
    combined dig c s t br e = full dig c s t br e := by
  unfold combined
  cases hl : live c t br e with
  | none => rfl
  | some d => exact (live_equals_full dig c s t br e d hAuth hStore hl).symm

/-- No forged proof: the accepted digest commits to the basis envelope. -/
theorem live_digest_authenticated (c : Cell) (t : Target) (br : Option Nat) (e : Envelope)
    (d : Description) (hAuth : Authenticated dig c) (hLive : live c t br e = some d) :
    d.digest = dig d.position e.content ∧ d.receipt = e.content.receipt := by
  unfold live at hLive
  cases hi : liveIndex c e with
  | none => simp [hi] at hLive
  | some en =>
    simp [hi] at hLive
    obtain ⟨-, hb, hr, rfl⟩ := liveIndex_spec hi
    obtain ⟨-, rfl⟩ := liveDescription_spec hLive
    exact ⟨(hAuth hb _ _ hr).2, rfl⟩

/-! ## Fail-closed declines -/

theorem damaged_declines (c : Cell) (t : Target) (br : Option Nat) (e : Envelope)
    (h : c.damaged = true) : live c t br e = none := by
  simp [live, liveIndex, h]

theorem memory_declines (c : Cell) (t : Target) (br : Option Nat) (e : Envelope)
    (h : c.backing = .memory) : live c t br e = none := by
  simp [live, liveIndex, h]

theorem checkpoint_declines (c : Cell) (t : Target) (br : Option Nat) (e : Envelope)
    (h : c.backing = .checkpoint) : live c t br e = none := by
  simp [live, liveIndex, h]

theorem nonresident_declines (c : Cell) (t : Target) (br : Option Nat) (e : Envelope)
    (h : c.resident = none) : live c t br e = none := by
  cases hb : c.backing <;> simp [live, liveIndex, h, hb]

theorem other_allocation_declines (c : Cell) (t : Target) (br : Option Nat) (e : Envelope)
    (p : Nat) (r : Envelope) (hr : c.resident = some (p, r)) (hne : r ≠ e) :
    live c t br e = none := by
  cases hb : c.backing <;> simp [live, liveIndex, hr, hb, hne]

theorem position_mismatch_declines (c : Cell) (t : Target) (br : Option Nat) (e : Envelope)
    (p : Nat) (r : Envelope) (hr : c.resident = some (p, r)) (hne : p ≠ c.entry.position) :
    live c t br e = none := by
  cases hb : c.backing <;> simp [live, liveIndex, hr, hb, hne]

/-- Any receipt, commit, version, discovery or root disagreement declines. -/
theorem guard_mismatch_declines (t : Target) (br : Option Nat) (e : Envelope) (en : Entry)
    (h : en.receipt ≠ e.content.receipt ∨ en.receipt.id ≠ t.commitId ∨
      en.receipt.version ≠ t.version ∨ en.discovery ≠ e.content.discovery ∨
      en.root ≠ t.roots ∨ br ≠ some t.roots) :
    liveDescription t br e en = none := by
  unfold liveDescription
  split
  · rename_i hv
    obtain ⟨h1, h2, h3, h4, h5, h6⟩ := hv
    rcases h with h | h | h | h | h | h <;> exact absurd ‹_› h
  · rfl

/-- A declined live proof is exactly the full export (refusal semantics kept). -/
theorem declined_is_full (c : Cell) (s : Stored) (t : Target) (br : Option Nat) (e : Envelope)
    (h : live c t br e = none) : combined dig c s t br e = full dig c s t br e := by
  simp [combined, h]

/-! ## Step bound -/

/-- Primitive steps; only the last three touch payload-sized bytes. -/
inductive Op where
  | custody          -- `check_request`
  | basis            -- `require_local_retained_basis`
  | cellLookup       -- `commit_artifact` / `performed_envelope_residency`
  | lock             -- the cell's state mutex
  | compare          -- one fixed-size field comparison or `Arc::ptr_eq`
  | copyDescription  -- `copy_original` of the fixed-size description
  | storeRead (bytes : Nat)
  | frameDecode (bytes : Nat)
  | envelopeHash (bytes : Nat)
  deriving DecidableEq

def Op.storeReads : Op → Nat
  | .storeRead _ => 1
  | _ => 0

def Op.frameDecodes : Op → Nat
  | .frameDecode _ => 1
  | _ => 0

def Op.envelopeHashes : Op → Nat
  | .envelopeHash _ => 1
  | _ => 0

def Op.work : Op → Nat
  | .storeRead n | .frameDecode n | .envelopeHash n => n
  | _ => 1

structure Cost where
  steps : Nat
  storeReads : Nat
  frameDecodes : Nat
  envelopeHashes : Nat
  work : Nat
  deriving DecidableEq

def cost (trace : List Op) : Cost :=
  ⟨trace.length, (trace.map Op.storeReads).sum, (trace.map Op.frameDecodes).sum,
    (trace.map Op.envelopeHashes).sum, (trace.map Op.work).sum⟩

/-- The accepted live path's trace for a payload of `bytes`: custody, basis,
    cell lookup, one lock, ptr_eq + position, six guard comparisons, the
    description copy and the closing custody check. `bytes` never appears. -/
def liveTrace (_bytes : Nat) : List Op :=
  [.custody, .basis, .cellLookup, .lock, .compare, .compare,
   .compare, .compare, .compare, .compare, .compare, .compare,
   .copyDescription, .custody]

/-- The full path's trace: lock-protected readback of the frame, its decode,
    and the two envelope commitments of `matches_positioned_payload_for_request`. -/
def fullTrace (bytes : Nat) : List Op :=
  [.custody, .basis, .cellLookup, .lock, .storeRead bytes, .frameDecode bytes,
   .compare, .compare, .compare, .envelopeHash bytes, .envelopeHash bytes,
   .compare, .compare, .compare, .compare, .copyDescription, .custody]

theorem live_cost_constant (bytes : Nat) :
    cost (liveTrace bytes) = ⟨14, 0, 0, 0, 14⟩ := rfl

theorem live_cost_size_independent (a b : Nat) : cost (liveTrace a) = cost (liveTrace b) := rfl

theorem full_cost_grows (bytes : Nat) :
    (cost (fullTrace bytes)).storeReads = 1 ∧ (cost (fullTrace bytes)).frameDecodes = 1 ∧
      (cost (fullTrace bytes)).envelopeHashes = 2 ∧ 4 * bytes ≤ (cost (fullTrace bytes)).work := by
  simp [cost, fullTrace, Op.storeReads, Op.frameDecodes, Op.envelopeHashes, Op.work]
  omega

/-! ## Vectors (mirrored by the Rust courts) -/

def receipt₁ : Receipt := ⟨7, 3, 0⟩
def content₁ : Content := ⟨receipt₁, 0, 42⟩
def published : Envelope := ⟨1, content₁⟩
def target₁ : Target := ⟨7, 3, 9⟩
def digest₁ : Nat → Content → Nat := fun p c => p + c.body
def entry₁ : Entry := ⟨receipt₁, 0, 5, 9, digest₁ 5 content₁⟩
def liveCell : Cell := ⟨.journal, false, entry₁, some (5, published)⟩

/-- Live publication: the live path accepts and agrees with the full path. -/
example : live liveCell target₁ (some 9) published = some ⟨receipt₁, 5, 47⟩ := by decide
example : full digest₁ liveCell (.intact content₁) target₁ (some 9) published =
    some ⟨receipt₁, 5, 47⟩ := by decide
/-- Recorded damage declines; the full path then refuses too. -/
example : live { liveCell with damaged := true } target₁ (some 9) published = none := by decide
example : combined digest₁ { liveCell with damaged := true } (.intact content₁) target₁
    (some 9) published = none := by decide
/-- Memory-only backing declines (the full export answers instead). -/
example : live { liveCell with backing := .memory } target₁ (some 9) published = none := by
  decide
/-- An equal-content but different allocation (a decoded copy) declines. -/
example : live liveCell target₁ (some 9) ⟨2, content₁⟩ = none := by decide
/-- A different commit or root declines. -/
example : live liveCell ⟨8, 3, 9⟩ (some 9) published = none := by decide
example : live liveCell ⟨7, 3, 10⟩ (some 10) published = none := by decide
/-- Unrecorded damage of the just-written frame: the live path does not read
    it (that is its saving); recovery's readback still refuses it. -/
example : full digest₁ liveCell .damaged target₁ (some 9) published = none := by decide

end LiveNativeEvidence
