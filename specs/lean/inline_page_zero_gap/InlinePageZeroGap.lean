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

-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/inline_page_gap.rs:13-51 sha256:57a12bb92bd4b1548ba3c76d2c865fcc9d32b51f364b7ccbde9bcbc647ed4586
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/inline_page_gap.rs:53-100 sha256:1099cce635a5e3864df09b5d8160b0eefe64171ebead7f07c194385a1c2e4ef7
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_payload.rs:59-102 sha256:77ebde5a4e5a6d7a5b9937a06867c66e2e385bf080bb09145231b41478733034
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_payload.rs:104-148 sha256:e8f9bfab59e61370ae6a68507f98e0c75c83af35109f6d1b7a1546dd0f78844d
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_coordinate.rs:3-20 sha256:ad57387c71477020008f5b833c891967e082d7383dfc9ed0a559da083ba22851
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/decode_storage.rs:93-109 sha256:6daaf98335d2f6c35f50625137846d3e8fa437dccf386be4124bbc6fee552936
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

end InlinePageZeroGap
