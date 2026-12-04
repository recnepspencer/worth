/-
An inline page frame is written without its longest zero run.

Mirrors
  workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/
    inline_page_gap.rs   `MINIMUM_ELIDED_ZERO_BYTES`, `MAXIMUM_GAPPED_FRAME_BYTES`
                         -> `minGap`, `maxFrame`
                         `elide_zero_gap`                       -> `encode`
                         `restored_gap`                         -> `restoredGap`
                         `longest_zero_run`, `ZeroRun`          -> `longestZeroRun`
    frame_payload.rs     `write_frame` (zero-gap branch), `read_frame` (`ZeroGap`)
                                                                -> `Wire`, `decode`
    frame_coordinate.rs  subject kind 4 `INLINE_PAGE_ZERO_GAP`  -> `Wire.gap`
  workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/
    decode_storage.rs    `copy_box_joined` (head, zeros, tail)  -> `decode`
    frame.rs             `joined_with_storage` length check     -> `decode`

A frame is its bytes. An inline page keeps its slot directory at the front and
its records at the back with zeros between, and a literal frame repeats that
gap on every append. The encoder finds the leftmost longest zero run
(`longestZeroRun`, the byte-at-a-time meaning of the Rust word-at-a-time scan),
checks the run really is zero, and writes the bytes before and after it; the
decoder restores the run from the coordinate's declared length.

  * `roundtrip`: decoding restores exactly the encoded frame, for every frame;
  * `gap_restores_only_zeros`: a decoded gap is its head, at least `minGap`
    zero bytes, then its tail: the decoder never fabricates a nonzero byte;
  * `decode_refuses_short_or_oversized_gaps`: a gap below `minGap`, parts
    longer than the frame, or a frame over `maxFrame` decode to nothing (the
    Rust decoder refuses `InvalidFrame` before allocating);
  * `gap_saves_run_minus_prefix`: a gapped frame writes exactly `run - 8`
    bytes fewer than the literal frame, and so at least 8 fewer;
  * `encode_steps_bounded`, `decode_steps_bounded`: the encoder reads each
    frame byte at most twice and the decoder writes each restored byte once,
    independent of anything outside the frame.

The member decoder additionally checks each restored frame against its redo
target's SHA-256 resulting digest; that unchanged check is not modelled here.
The compiled codec replays the conformance vectors below in
`inline_page_gap_tests.rs` (`zero_gap_matches_lean_conformance_vectors`).
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/inline_page_gap.rs:13-62 sha256:efe87716526cfe294d57a36e1c84ed5c8de03de733958280a6a252f7a7544ff8
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/inline_page_gap.rs:64-111 sha256:1099cce635a5e3864df09b5d8160b0eefe64171ebead7f07c194385a1c2e4ef7
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_payload.rs:59-99 sha256:e6b065ee58f2f6aba25ce8cd90e23833a07d96c698d042cefc2f00b9a1d17e41
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_payload.rs:115-163 sha256:4c963ad995862af007b8b91329e3e90cf542bc1d62de696c0a89a0e1e30189ae
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec.rs:84-109 sha256:a096299ff07b0ba1341c1320973051aa28d9b0394eae4443bb5a2b191693111e
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec.rs:204-226 sha256:f79745a5e46da52ff65011376c79327f2c4980604ad9e98b3b4d6ce0a231e036
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_coordinate.rs:3-20 sha256:ad57387c71477020008f5b833c891967e082d7383dfc9ed0a559da083ba22851
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/decode_storage.rs:139-155 sha256:6daaf98335d2f6c35f50625137846d3e8fa437dccf386be4124bbc6fee552936
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/frame.rs:25-46 sha256:097909a4e8f61d645403372ec083b56330fa92016af5e55de2a7bf520174d8bf
namespace InlinePageZeroGap

abbrev Bytes := List Nat

/-- `MINIMUM_ELIDED_ZERO_BYTES`. -/
def minGap : Nat := 16
/-- `MAXIMUM_GAPPED_FRAME_BYTES`: one 64 KiB inline page. -/
def maxFrame : Nat := 65536

/-! ## The scan: leftmost longest zero run -/

/-- One byte of `ZeroRun`: `(bestStart, bestLength, runStart)`. A nonzero byte
restarts the run after it; a zero byte extends it, and a strictly longer run
replaces the best (ties keep the leftmost). -/
def scanStep (acc : Nat × Nat × Nat) (index byte : Nat) : Nat × Nat × Nat :=
  let (bs, bl, rs) := acc
  if byte ≠ 0 then (bs, bl, index + 1)
  else if index + 1 - rs > bl then (rs, index + 1 - rs, rs)
  else (bs, bl, rs)

def scanFrom : Bytes → Nat → Nat × Nat × Nat → Nat × Nat × Nat
  | [], _, acc => acc
  | b :: rest, index, acc => scanFrom rest (index + 1) (scanStep acc index b)

/-- `longest_zero_run`. -/
def longestZeroRun (frame : Bytes) : Nat × Nat :=
  let (bs, bl, _) := scanFrom frame 0 (0, 0, 0)
  (bs, bl)

/-! ## Wire, encoder, decoder -/

inductive Wire where
  /-- Subject kind 1: the frame's complete bytes. -/
  | literal (bytes : Bytes)
  /-- Subject kind 4: the bytes before and after the elided run. -/
  | gap (head tail : Bytes)
  deriving DecidableEq, Repr

def allZero (xs : Bytes) : Bool := xs.all (· == 0)

/-- `elide_zero_gap` and the `write_frame` branch it drives. -/
def encode (frame : Bytes) : Wire :=
  let (s, n) := longestZeroRun frame
  if frame.length ≤ maxFrame ∧ minGap ≤ n ∧ s + n ≤ frame.length
      ∧ allZero ((frame.drop s).take n) = true then
    .gap (frame.take s) (frame.drop (s + n))
  else .literal frame

/-- `restored_gap`. -/
def restoredGap (length head tail : Nat) : Option Nat :=
  if length ≤ maxFrame ∧ head + tail ≤ length ∧ minGap ≤ length - (head + tail) then
    some (length - (head + tail))
  else none

/-- `read_frame`; `length` is the coordinate's. -/
def decode (length : Nat) : Wire → Option Bytes
  | .literal bytes => if bytes.length = length then some bytes else none
  | .gap head tail =>
    (restoredGap length head.length tail.length).map fun g =>
      head ++ List.replicate g 0 ++ tail

/-- Bytes after the subject and coordinate: one or two length-prefixed fields. -/
def wireBytes : Wire → Nat
  | .literal bytes => 8 + bytes.length
  | .gap head tail => 16 + head.length + tail.length

/-! ## Theorems -/

theorem allZero_replicate (xs : Bytes) (h : allZero xs = true) :
    xs = List.replicate xs.length 0 := by
  induction xs with
  | nil => rfl
  | cons x rest ih =>
    simp only [allZero, List.all_cons, Bool.and_eq_true, beq_iff_eq] at h
    simp only [List.length_cons, List.replicate_succ, h.1, List.cons.injEq, true_and]
    exact ih h.2

theorem roundtrip (frame : Bytes) : decode frame.length (encode frame) = some frame := by
  unfold encode
  generalize hr : longestZeroRun frame = r
  obtain ⟨s, n⟩ := r
  simp only
  split
  · rename_i hg
    obtain ⟨hmax, hmin, hfit, hzero⟩ := hg
    have hmid : (frame.drop s).take n = List.replicate n 0 := by
      have := allZero_replicate _ hzero
      rw [this, List.length_take, List.length_drop]
      congr 1
      omega
    have hhead : (frame.take s).length = s := by
      rw [List.length_take]; omega
    have htail : (frame.drop (s + n)).length = frame.length - (s + n) := by
      rw [List.length_drop]
    have hsplit : frame.take s ++ List.replicate n 0 ++ frame.drop (s + n) = frame := by
      rw [← hmid, List.append_assoc, ← List.drop_drop, List.take_append_drop,
        List.take_append_drop]
    simp only [decode, restoredGap, hhead, htail]
    have hsum : s + (frame.length - (s + n)) = frame.length - n := by omega
    have hgap : frame.length - (frame.length - n) = n := by omega
    rw [hsum, hgap]
    have hc : frame.length ≤ maxFrame ∧ frame.length - n ≤ frame.length ∧ minGap ≤ n :=
      ⟨hmax, by omega, hmin⟩
    simp only [hc, and_self, ↓reduceIte, Option.map_some, hsplit]
  · simp [decode]

theorem gap_restores_only_zeros (length : Nat) (head tail bytes : Bytes)
    (hd : decode length (.gap head tail) = some bytes) :
    ∃ g, minGap ≤ g ∧ bytes = head ++ List.replicate g 0 ++ tail ∧ bytes.length = length := by
  simp only [decode, restoredGap] at hd
  split at hd
  · rename_i hc
    simp only [Option.map_some, Option.some.injEq] at hd
    refine ⟨length - (head.length + tail.length), hc.2.2, hd.symm, ?_⟩
    rw [← hd]
    simp only [List.length_append, List.length_replicate]
    omega
  · simp at hd

theorem decode_refuses_short_or_oversized_gaps (length : Nat) (head tail : Bytes)
    (hbad : maxFrame < length ∨ length < head.length + tail.length
      ∨ length - (head.length + tail.length) < minGap) :
    decode length (.gap head tail) = none := by
  simp only [decode, restoredGap]
  split
  · rename_i hc; omega
  · rfl

theorem gap_saves_run_minus_prefix (frame head tail : Bytes)
    (he : encode frame = .gap head tail) :
    wireBytes (.gap head tail) + ((longestZeroRun frame).2 - 8) = wireBytes (.literal frame)
      ∧ wireBytes (.gap head tail) + 8 ≤ wireBytes (.literal frame) := by
  unfold encode at he
  generalize hr : longestZeroRun frame = r at he
  obtain ⟨s, n⟩ := r
  simp only at he
  split at he
  · rename_i hg
    obtain ⟨_, hmin, hfit, _⟩ := hg
    cases he
    simp only [wireBytes, List.length_take, List.length_drop, minGap] at *
    constructor <;> omega
  · cases he

/-! ## Step bounds (`TimeM`) -/

structure TimeM (α : Type) where
  val : α
  steps : Nat

/-- The encoder scans the frame once and reads the elided run once more. -/
def encodeM (frame : Bytes) : TimeM Wire :=
  ⟨encode frame, frame.length + (longestZeroRun frame).2 + 1⟩

/-- The decoder writes each restored byte once. -/
def decodeM (length : Nat) (w : Wire) : TimeM (Option Bytes) :=
  ⟨decode length w, length + 1⟩

theorem longestZeroRun_le_length_aux (rest : Bytes) (index : Nat) (acc : Nat × Nat × Nat)
    (hacc : acc.2.1 ≤ index) (hrs : acc.2.2 ≤ index) :
    (scanFrom rest index acc).2.1 ≤ index + rest.length := by
  induction rest generalizing index acc with
  | nil => simpa [scanFrom] using hacc
  | cons b rest ih =>
    obtain ⟨bs, bl, rs⟩ := acc
    simp only at hacc hrs
    simp only [scanFrom, List.length_cons]
    by_cases hb : b = 0
    · by_cases hgt : index + 1 - rs > bl
      · have e : scanStep (bs, bl, rs) index b = (rs, index + 1 - rs, rs) := by
          simp [scanStep, hb, hgt]
        have h := ih (index + 1) (rs, index + 1 - rs, rs) (by dsimp only; omega)
          (by dsimp only; omega)
        rw [e]; omega
      · have e : scanStep (bs, bl, rs) index b = (bs, bl, rs) := by
          simp [scanStep, hb, hgt]
        have h := ih (index + 1) (bs, bl, rs) (by dsimp only; omega) (by dsimp only; omega)
        rw [e]; omega
    · have e : scanStep (bs, bl, rs) index b = (bs, bl, index + 1) := by
        simp [scanStep, hb]
      have h := ih (index + 1) (bs, bl, index + 1) (by dsimp only; omega) (by dsimp only; omega)
      rw [e]; omega

theorem longestZeroRun_le_length (frame : Bytes) : (longestZeroRun frame).2 ≤ frame.length := by
  have := longestZeroRun_le_length_aux frame 0 (0, 0, 0) (by simp) (by simp)
  unfold longestZeroRun
  simpa using this

theorem encode_steps_bounded (frame : Bytes) :
    (encodeM frame).steps ≤ 2 * frame.length + 1 := by
  have := longestZeroRun_le_length frame
  simp only [encodeM]; omega

theorem decode_steps_bounded (length : Nat) (head tail : Bytes) (bytes : Bytes)
    (hd : (decodeM length (.gap head tail)).val = some bytes) :
    (decodeM length (.gap head tail)).steps ≤ maxFrame + 1 := by
  simp only [decodeM, decode, restoredGap] at hd ⊢
  split at hd
  · rename_i hc; omega
  · simp at hd

/-! ## Concrete conformance vectors & mutant kills

Replayed on the compiled Rust codec in
`worth-store-physical-format/src/recovery_projection/codec/inline_page_gap_tests.rs`
(`zero_gap_matches_lean_conformance_vectors`). -/

/-- A page-like frame: 3 directory bytes, a 20-byte gap, 2 record bytes. -/
def vecPage : Bytes := [5, 1, 9] ++ List.replicate 20 0 ++ [7, 3]
/-- Two zero runs of 17 and 18 bytes: the longer, later one is elided. -/
def vecTwoRuns : Bytes := [4] ++ List.replicate 17 0 ++ [6] ++ List.replicate 18 0 ++ [8]
/-- Two equal 16-byte runs: ties keep the leftmost. -/
def vecTie : Bytes := [2] ++ List.replicate 16 0 ++ [3] ++ List.replicate 16 0
/-- A 15-byte run is too short to elide. -/
def vecShort : Bytes := [1] ++ List.replicate 15 0 ++ [1]

/-- Vector 1: the page gap is elided, saves `20 - 8` bytes and round-trips. -/
theorem vector_page_gap :
    encode vecPage = .gap [5, 1, 9] [7, 3] ∧ longestZeroRun vecPage = (3, 20) ∧
      wireBytes (encode vecPage) + 12 = wireBytes (.literal vecPage) ∧
      decode vecPage.length (encode vecPage) = some vecPage := by
  decide

/-- Vector 2: the longest run wins wherever it is. -/
theorem vector_longest_run_wins :
    longestZeroRun vecTwoRuns = (19, 18) ∧
      encode vecTwoRuns = .gap ([4] ++ List.replicate 17 0 ++ [6]) [8] ∧
      decode vecTwoRuns.length (encode vecTwoRuns) = some vecTwoRuns := by
  decide

/-- Vector 3: equal runs elide the leftmost, including a run ending the frame. -/
theorem vector_tie_keeps_leftmost :
    longestZeroRun vecTie = (1, 16) ∧
      encode vecTie = .gap [2] ([3] ++ List.replicate 16 0) := by
  decide

/-- Vector 4: a run below `minGap` stays literal; a declared gap below
`minGap`, or parts longer than the frame, refuse. -/
theorem vector_short_run_literal_and_refusals :
    encode vecShort = .literal vecShort ∧
      decode 17 (.gap [1] [1]) = none ∧
      decode 18 (.gap [1] [1]) = some ([1] ++ List.replicate 16 0 ++ [1]) ∧
      decode 1 (.gap [1] [1]) = none ∧
      decode (maxFrame + 1) (.gap [1] [1]) = none := by
  decide

/-- Mutant 1: the scan restarts the run *at* a nonzero byte instead of after
it (`run_start = index`), and the encoder trusts the scan without checking
the run is zero. -/
def scanStepOffByOne (acc : Nat × Nat × Nat) (index byte : Nat) : Nat × Nat × Nat :=
  let (bs, bl, rs) := acc
  if byte ≠ 0 then (bs, bl, index)
  else if index + 1 - rs > bl then (rs, index + 1 - rs, rs)
  else (bs, bl, rs)

def scanFromOffByOne : Bytes → Nat → Nat × Nat × Nat → Nat × Nat × Nat
  | [], _, acc => acc
  | b :: rest, index, acc => scanFromOffByOne rest (index + 1) (scanStepOffByOne acc index b)

def encodeUncheckedOffByOne (frame : Bytes) : Wire :=
  let (s, n, _) := scanFromOffByOne frame 0 (0, 0, 0)
  if frame.length ≤ maxFrame ∧ minGap ≤ n ∧ s + n ≤ frame.length then
    .gap (frame.take s) (frame.drop (s + n))
  else .literal frame

/-- Concrete mutant kill: the unchecked off-by-one encoder drops the page's
last directory byte (9) on Vector 1, so decoding no longer restores it. -/
theorem mutant_unchecked_off_by_one_breaks_roundtrip :
    decode vecPage.length (encodeUncheckedOffByOne vecPage) ≠ some vecPage := by
  decide

/-- Mutant 2: the decoder appends the gap after the tail instead of between
head and tail. -/
def decodeGapAtEnd (length : Nat) : Wire → Option Bytes
  | .literal bytes => if bytes.length = length then some bytes else none
  | .gap head tail =>
    (restoredGap length head.length tail.length).map fun g =>
      head ++ tail ++ List.replicate g 0

/-- Concrete mutant kill: restoring the gap at the end misplaces the page's
records on Vector 1. -/
theorem mutant_gap_at_end_breaks_roundtrip :
    decodeGapAtEnd vecPage.length (encode vecPage) ≠ some vecPage := by
  decide

/-! ## Multi-frame cumulative gap budget (`codec.rs` + `frame_payload.rs`)

Each `ZeroGap` frame subtracts its restored gap from `remaining_gap_bytes`
before allocating, bounding cumulative zero-gap amplification across an entire
recovery projection to `gap_budget(encoded_bytes)`. -/

/-- `gap_budget(encoded_bytes) = encoded_bytes + 2 * maxFrame`. -/
def gapBudget (encodedBytes : Nat) : Nat :=
  encodedBytes + 2 * maxFrame

/-- Decode one frame while enforcing the remaining cumulative zero-gap budget. -/
def decodeBounded (length rem : Nat) : Wire → Option (Bytes × Nat)
  | .literal bytes =>
    if bytes.length = length then some (bytes, rem) else none
  | .gap head tail =>
    match restoredGap length head.length tail.length with
    | none => none
    | some g =>
      if g ≤ rem then some (head ++ List.replicate g 0 ++ tail, rem - g) else none

/-- Decode a sequence of frames threading `remaining_gap_bytes`. -/
def decodeManyBounded : List (Nat × Wire) → Nat → Option (List Bytes × Nat)
  | [], rem => some ([], rem)
  | (length, w) :: rest, rem =>
    match decodeBounded length rem w with
    | none => none
    | some (frame, rem1) =>
      match decodeManyBounded rest rem1 with
      | none => none
      | some (frames, rem2) => some (frame :: frames, rem2)

/-- Restored zero-gap bytes contributed by one wire frame. -/
def restoredGapBytes (length : Nat) : Wire → Nat
  | .literal _ => 0
  | .gap head tail =>
    match restoredGap length head.length tail.length with
    | none => 0
    | some g => g

/-- Total restored zero-gap bytes across a frame sequence. -/
def totalRestoredGap : List (Nat × Wire) → Nat
  | [] => 0
  | (length, w) :: rest => restoredGapBytes length w + totalRestoredGap rest

/-- Cumulative restored zero-gap bytes across all frames in one projection
never exceed the initial `remaining_gap_bytes` budget. -/
theorem decodeManyBounded_le_budget :
    ∀ (items : List (Nat × Wire)) (rem : Nat) (frames : List Bytes) (rem' : Nat),
      decodeManyBounded items rem = some (frames, rem') →
      totalRestoredGap items + rem' = rem := by
  intro items
  induction items with
  | nil =>
    intro rem frames rem' hd
    simp [decodeManyBounded] at hd
    rcases hd with ⟨_, rfl⟩
    simp [totalRestoredGap]
  | cons item rest ih =>
    rcases item with ⟨length, w⟩
    intro rem frames rem' hd
    simp only [decodeManyBounded] at hd
    cases h1 : decodeBounded length rem w with
    | none => simp [h1] at hd
    | some step =>
      rcases step with ⟨frame, rem1⟩
      simp only [h1] at hd
      cases h2 : decodeManyBounded rest rem1 with
      | none => simp [h2] at hd
      | some tail =>
        rcases tail with ⟨tailFrames, rem2⟩
        simp only [h2, Option.some.injEq, Prod.mk.injEq] at hd
        rcases hd with ⟨_, rfl⟩
        have hTail := ih rem1 tailFrames rem2 h2
        have hStep : restoredGapBytes length w + rem1 = rem := by
          cases w with
          | literal bs =>
            simp only [decodeBounded] at h1
            split at h1
            · simp only [Option.some.injEq, Prod.mk.injEq] at h1
              rcases h1 with ⟨_, rfl⟩
              simp [restoredGapBytes]
            · simp at h1
          | gap head tailBytes =>
            simp only [decodeBounded] at h1
            cases hg : restoredGap length head.length tailBytes.length with
            | none => simp [hg] at h1
            | some g =>
              simp only [hg] at h1
              split at h1
              · rename_i hle
                simp only [Option.some.injEq, Prod.mk.injEq] at h1
                rcases h1 with ⟨_, rfl⟩
                simp only [restoredGapBytes, hg]
                omega
              · simp at h1
        simp only [totalRestoredGap]
        omega

/-- Vector 5: two repeated `.gap` frames whose cumulative restored gap exceeds
the budget refuse (`none`). -/
theorem vector_repeated_gap_exceeding_budget_refuses :
    decodeManyBounded [(20, .gap [] []), (20, .gap [] [])] 30 = none := by
  decide

/-! ## Symmetric bounded multi-frame encoding (`codec.rs` + `frame_payload.rs`)

The encoder tracks `used_gap_bytes` against `gap_budget(encoded_prefix_bytes)`
and falls back to `.literal` whenever eliding a frame's zero run would exceed
that budget. Because `encoded_prefix_bytes` is monotone non-decreasing and
always `≤ final_encoded_bytes`, every encoded frame sequence round-trips
unconditionally through `decodeManyBounded` under `gapBudget final_encoded_bytes`. -/

/-- Encode one frame respecting `gapBudget prefixLen`; falls back to `.literal`
if eliding its zero run would exceed the monotonic prefix budget. -/
def encodeBounded (frame : Bytes) (prefixLen usedGap : Nat) : Wire × Nat :=
  match encode frame with
  | .literal bytes => (.literal bytes, usedGap)
  | .gap head tail =>
    let elided := frame.length - head.length - tail.length
    if usedGap + elided ≤ gapBudget prefixLen then
      (.gap head tail, usedGap + elided)
    else
      (.literal frame, usedGap)

/-- Encode a sequence of frames while accumulating wire prefix length and
cumulative elided zero-gap bytes. -/
def encodeManyBounded : List Bytes → Nat → Nat → List (Nat × Wire) × Nat × Nat
  | [], prefixLen, usedGap => ([], prefixLen, usedGap)
  | frame :: rest, prefixLen, usedGap =>
    let (w, used1) := encodeBounded frame prefixLen usedGap
    let prefix1 := prefixLen + wireBytes w
    let (restItems, endPrefix, endUsed) := encodeManyBounded rest prefix1 used1
    ((frame.length, w) :: restItems, endPrefix, endUsed)

/-- Auxiliary invariant: `encodeManyBounded` never shrinks `prefixLen`, keeps
`endUsed ≤ gapBudget endPrefix`, and decodes back to the exact original frames
for any final total length `finalLen ≥ endPrefix` and remaining budget
`rem ≥ endUsed - usedGap`. -/
theorem encodeManyBounded_roundtrip_aux :
    ∀ (frames : List Bytes) (prefixLen usedGap finalLen : Nat),
      usedGap ≤ gapBudget prefixLen →
      let (items, endPrefix, endUsed) := encodeManyBounded frames prefixLen usedGap
      prefixLen ≤ endPrefix ∧
      usedGap ≤ endUsed ∧
      endUsed ≤ gapBudget endPrefix ∧
      (endPrefix ≤ finalLen →
        decodeManyBounded items (gapBudget finalLen - usedGap) =
          some (frames, gapBudget finalLen - endUsed)) := by
  intro frames
  induction frames with
  | nil =>
    intro prefixLen usedGap finalLen hUsed
    dsimp only [encodeManyBounded]
    refine ⟨Nat.le_refl _, Nat.le_refl _, hUsed, ?_⟩
    intro _
    simp [decodeManyBounded]
  | cons frame rest ih =>
    intro prefixLen usedGap finalLen hUsed
    dsimp only [encodeManyBounded]
    have hStep :
        usedGap ≤ (encodeBounded frame prefixLen usedGap).2 ∧
        (encodeBounded frame prefixLen usedGap).2 ≤
          gapBudget (prefixLen + wireBytes (encodeBounded frame prefixLen usedGap).1) ∧
        (∀ rem, (encodeBounded frame prefixLen usedGap).2 - usedGap ≤ rem →
          decodeBounded frame.length rem (encodeBounded frame prefixLen usedGap).1 =
            some (frame, rem - ((encodeBounded frame prefixLen usedGap).2 - usedGap))) := by
      unfold encodeBounded
      cases hEnc : encode frame with
      | literal bytes =>
        have hRt := roundtrip frame
        rw [hEnc] at hRt
        simp only [decode] at hRt
        split at hRt
        · rename_i hLen
          simp only [Option.some.injEq] at hRt
          subst hRt
          refine ⟨Nat.le_refl _, ?_, ?_⟩
          · simp only [gapBudget] at hUsed ⊢; omega
          · intro rem _
            simp [decodeBounded]
        · simp at hRt
      | gap head tail =>
        have hRt := roundtrip frame
        rw [hEnc] at hRt
        simp only [decode] at hRt
        cases hGap : restoredGap frame.length head.length tail.length with
        | none => simp [hGap] at hRt
        | some g =>
          simp only [hGap, Option.map_some, Option.some.injEq] at hRt
          have hGeq : g = frame.length - head.length - tail.length := by
            simp only [restoredGap] at hGap
            split at hGap
            · simp only [Option.some.injEq] at hGap; omega
            · simp at hGap
          by_cases hFits : usedGap + (frame.length - head.length - tail.length) ≤ gapBudget prefixLen
          · simp only [hFits, ↓reduceIte]
            refine ⟨by omega, ?_, ?_⟩
            · simp only [gapBudget] at hFits ⊢; omega
            · intro rem hRem
              simp only [decodeBounded, hGap]
              have hLe : g ≤ rem := by omega
              simp only [hLe, ↓reduceIte, hRt]
              congr 1; congr 1; omega
          · simp only [hFits, ↓reduceIte]
            refine ⟨Nat.le_refl _, ?_, ?_⟩
            · simp only [gapBudget] at hUsed ⊢; omega
            · intro rem _
              simp [decodeBounded]
    rcases hStep with ⟨hUsedLe1, hUsed1Bound, hDec1⟩
    have hRest := ih (prefixLen + wireBytes (encodeBounded frame prefixLen usedGap).1)
      (encodeBounded frame prefixLen usedGap).2 finalLen hUsed1Bound
    dsimp only at hRest
    rcases hRest with ⟨hPrefRest, hUsedRest, hEndBound, hDecRest⟩
    refine ⟨by omega, by omega, hEndBound, ?_⟩
    intro hFin
    have hRem1 : (encodeBounded frame prefixLen usedGap).2 - usedGap ≤ gapBudget finalLen - usedGap := by
      have : gapBudget (prefixLen + wireBytes (encodeBounded frame prefixLen usedGap).1) ≤ gapBudget finalLen := by
        simp only [gapBudget]; omega
      omega
    have h1 := hDec1 (gapBudget finalLen - usedGap) hRem1
    have hSubEq :
        gapBudget finalLen - usedGap - ((encodeBounded frame prefixLen usedGap).2 - usedGap) =
          gapBudget finalLen - (encodeBounded frame prefixLen usedGap).2 := by
      have : gapBudget (prefixLen + wireBytes (encodeBounded frame prefixLen usedGap).1) ≤ gapBudget finalLen := by
        simp only [gapBudget]; omega
      omega
    simp only [decodeManyBounded, h1, hSubEq, hDecRest hFin]

/-- Unconditional multi-frame round-trip: any sequence of frames encoded with
`encodeManyBounded` from any initial prefix length `initPrefix` decodes back
to the exact original frames under `gapBudget finalLen` for any
`finalLen ≥ endPrefix`. -/
theorem roundtripManyBounded (frames : List Bytes) (initPrefix finalLen : Nat)
    (hFin : (encodeManyBounded frames initPrefix 0).2.1 ≤ finalLen) :
    decodeManyBounded (encodeManyBounded frames initPrefix 0).1 (gapBudget finalLen) =
      some (frames, gapBudget finalLen - (encodeManyBounded frames initPrefix 0).2.2) := by
  have h := encodeManyBounded_roundtrip_aux frames initPrefix 0 finalLen (Nat.zero_le _)
  dsimp only at h
  rcases h with ⟨_, _, _, hDec⟩
  simpa using hDec hFin

end InlinePageZeroGap
