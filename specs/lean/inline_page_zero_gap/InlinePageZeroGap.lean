/-
An inline page frame is written without its longest zero run.

Mirrors
  workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/
    inline_page_gap.rs   `MINIMUM_ELIDED_ZERO_BYTES`, `MAXIMUM_GAPPED_FRAME_BYTES`
                         -> `minGap`, `maxFrame`
                         `elide_zero_gap`                       -> `encode`
                         `restored_gap`                         -> `restoredGap`
                         `longest_zero_run`, `ZeroRun`          -> `blockZeroRun`,
                                                                   `longestZeroRun`
    frame_payload.rs     `write_frame` (zero-gap branch), `read_frame` (`ZeroGap`)
                                                                -> `Wire`, `decode`
    frame_coordinate.rs  subject kind 4 `INLINE_PAGE_ZERO_GAP`  -> `Wire.gap`
  workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/
    decode_storage.rs    `copy_box_joined` (head, zeros, tail)  -> `decode`
    frame.rs             `joined_with_storage` length check
                         (`frame_matches`)                      -> `decode`

A frame is its bytes. An inline page keeps its slot directory at the front and
its records at the back with zeros between, and a literal frame repeats that
gap on every append. The encoder finds the leftmost longest zero run
(`longestZeroRun`, the byte-at-a-time meaning of the Rust scan) and writes the
bytes before and after it; the decoder restores the run from the coordinate's
declared length.

  * `scan_run_zero`: the run the scan reports lies inside the frame and holds
    only zeros, so the encoder does not read it again (`encode_eq_checked`:
    the encoder equals the master encoder that re-checked the run);
  * `blockZeroRun_eq`: the Rust scan, which tests a 32-byte block or an
    8-byte word at once (`scanFrom_zeros` for an all-zero one,
    `scanFrom_nonzero` for one without a zero byte) and falls back to bytes,
    equals the byte-at-a-time scan for every split of the frame. The SWAR
    test `has_zero_byte` is checked exhaustively in `zero_run_scan_tests.rs`;
  * `roundtrip`: decoding restores exactly the encoded frame, for every frame;
  * `gap_restores_only_zeros`: a decoded gap is its head, at least `minGap`
    zero bytes, then its tail: the decoder never fabricates a nonzero byte;
  * `decode_refuses_short_or_oversized_gaps`: a gap below `minGap`, parts
    longer than the frame, or a frame over `maxFrame` decode to nothing (the
    Rust decoder refuses `InvalidFrame` before allocating);
  * `gap_saves_run_minus_prefix`: a gapped frame writes exactly `run - 8`
    bytes fewer than the literal frame, and so at least 8 fewer;
  * `encode_steps_bounded`, `decode_steps_bounded`: the encoder reads each
    frame byte once and the decoder writes each restored byte once,
    independent of anything outside the frame; `encode_saves_rescan`: the
    master encoder read the elided run a second time.

The member decoder additionally checks each restored frame against its redo
target's SHA-256 resulting digest; that unchanged check is not modelled here.
The compiled codec replays the conformance vectors below in
`inline_page_gap_tests.rs` (`zero_gap_matches_lean_conformance_vectors`).
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/inline_page_gap.rs:13-64 sha256:e1b2224743ae42b872486a04430b66313a25fedda4255d49636fd8c187705a56
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/inline_page_gap.rs:66-141 sha256:c7affc234a6331c4c2cd2a28b866eea2c4dea6626d7956fceb9e75705c5d9da6
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_payload.rs:59-99 sha256:e6b065ee58f2f6aba25ce8cd90e23833a07d96c698d042cefc2f00b9a1d17e41
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_payload.rs:115-163 sha256:4c963ad995862af007b8b91329e3e90cf542bc1d62de696c0a89a0e1e30189ae
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec.rs:84-109 sha256:a096299ff07b0ba1341c1320973051aa28d9b0394eae4443bb5a2b191693111e
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec.rs:204-226 sha256:f79745a5e46da52ff65011376c79327f2c4980604ad9e98b3b4d6ce0a231e036
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_coordinate.rs:3-20 sha256:ad57387c71477020008f5b833c891967e082d7383dfc9ed0a559da083ba22851
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/decode_storage.rs:150-166 sha256:6daaf98335d2f6c35f50625137846d3e8fa437dccf386be4124bbc6fee552936
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/frame.rs:45-68 sha256:34ae4210093c0edf8849c4dca95dcbeacb091c9c854b3c906f212cc3c5966ce0
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/frame.rs:117-124 sha256:1f7840e0ea144443448c503836aef4b05a658aa3f8969f599e1af441ba552a83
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

/-- `longest_zero_run`, a byte at a time. -/
def longestZeroRun (frame : Bytes) : Nat × Nat :=
  let (bs, bl, _) := scanFrom frame 0 (0, 0, 0)
  (bs, bl)

def allZero (xs : Bytes) : Bool := xs.all (· == 0)

/-! ### The reported run holds only zeros -/

theorem allZero_replicate (xs : Bytes) (h : allZero xs = true) :
    xs = List.replicate xs.length 0 := by
  induction xs with
  | nil => rfl
  | cons x rest ih =>
    simp only [allZero, List.all_cons, Bool.and_eq_true, beq_iff_eq] at h
    simp only [List.length_cons, List.replicate_succ, h.1, List.cons.injEq, true_and]
    exact ih h.2

/-- After scanning `p`: the best run lies in `p` and is zero, and so is
everything from the current run's start. -/
def ScanInv (p : Bytes) (acc : Nat × Nat × Nat) : Prop :=
  acc.1 + acc.2.1 ≤ p.length ∧ (∀ x ∈ (p.drop acc.1).take acc.2.1, x = 0) ∧
    acc.2.2 ≤ p.length ∧ ∀ x ∈ p.drop acc.2.2, x = 0

theorem take_drop_snoc (p : Bytes) (b s n : Nat) (h : s + n ≤ p.length) :
    ((p ++ [b]).drop s).take n = (p.drop s).take n := by
  rw [List.drop_append_of_le_length (by omega)]
  exact List.take_append_of_le_length (by simp; omega)

theorem scanInv_step (p : Bytes) (acc : Nat × Nat × Nat) (b : Nat) (h : ScanInv p acc) :
    ScanInv (p ++ [b]) (scanStep acc p.length b) := by
  obtain ⟨bs, bl, rs⟩ := acc
  obtain ⟨h1, h2, h3, h4⟩ := h
  simp only at h1 h2 h3 h4
  have hrs : (p ++ [b]).drop rs = p.drop rs ++ [b] := List.drop_append_of_le_length h3
  by_cases hb : b = 0
  · subst hb
    by_cases hgt : p.length + 1 - rs > bl
    · simp only [scanStep, ne_eq, not_true_eq_false, ↓reduceIte, hgt, ScanInv,
        List.length_append, List.length_singleton, hrs]
      have hlen : (p.drop rs ++ [0]).length = p.length + 1 - rs := by simp; omega
      refine ⟨by omega, ?_, by omega, ?_⟩
      · intro x hx
        rw [← hlen, List.take_length] at hx
        simp only [List.mem_append, List.mem_singleton] at hx
        rcases hx with hx | hx
        · exact h4 x hx
        · exact hx
      · intro x hx
        simp only [List.mem_append, List.mem_singleton] at hx
        rcases hx with hx | hx
        · exact h4 x hx
        · exact hx
    · simp only [scanStep, ne_eq, not_true_eq_false, ↓reduceIte, hgt, ScanInv,
        List.length_append, List.length_singleton, hrs, take_drop_snoc p 0 bs bl h1]
      refine ⟨by omega, h2, by omega, ?_⟩
      intro x hx
      simp only [List.mem_append, List.mem_singleton] at hx
      rcases hx with hx | hx
      · exact h4 x hx
      · exact hx
  · simp only [scanStep, ne_eq, hb, not_false_eq_true, ↓reduceIte, ScanInv,
      List.length_append, List.length_singleton, take_drop_snoc p b bs bl h1]
    refine ⟨by omega, h2, Nat.le_refl _, ?_⟩
    intro x hx
    simp at hx

theorem scanInv_scanFrom :
    ∀ (rest p : Bytes) (acc : Nat × Nat × Nat), ScanInv p acc →
      ScanInv (p ++ rest) (scanFrom rest p.length acc)
  | [], p, acc, h => by simpa [scanFrom] using h
  | b :: rest, p, acc, h => by
    have h' := scanInv_scanFrom rest (p ++ [b]) _ (scanInv_step p acc b h)
    simp only [List.length_append, List.length_singleton, List.append_assoc,
      List.singleton_append] at h'
    simpa [scanFrom] using h'

/-- The run `longest_zero_run` reports lies in the frame and is all zero. -/
theorem scan_run_zero (frame : Bytes) :
    (longestZeroRun frame).1 + (longestZeroRun frame).2 ≤ frame.length ∧
      allZero ((frame.drop (longestZeroRun frame).1).take (longestZeroRun frame).2) = true := by
  have h := scanInv_scanFrom frame [] (0, 0, 0) (by simp [ScanInv])
  simp only [List.nil_append, List.length_nil] at h
  obtain ⟨h1, h2, _, _⟩ := h
  refine ⟨by simpa [longestZeroRun] using h1, ?_⟩
  simp only [allZero, List.all_eq_true, beq_iff_eq]
  simpa [longestZeroRun] using h2

/-! ### The block scan equals the byte scan -/

/-- `ZeroRun::extend_through`: the current run reaches `stop`. -/
def extendThrough (acc : Nat × Nat × Nat) (stop : Nat) : Nat × Nat × Nat :=
  let (bs, bl, rs) := acc
  if stop - rs > bl then (rs, stop - rs, rs) else (bs, bl, rs)

/-- `ZeroRun::word`, and a block's all-zero test, for a word of any width. -/
def wordStep (acc : Nat × Nat × Nat) (index : Nat) (word : Bytes) : Nat × Nat × Nat :=
  if allZero word then extendThrough acc (index + word.length)
  else if word.all (· != 0) then (acc.1, acc.2.1, index + word.length)
  else scanFrom word index acc

def wordsFrom : List Bytes → Nat → Nat × Nat × Nat → Nat × Nat × Nat
  | [], _, acc => acc
  | w :: ws, index, acc => wordsFrom ws (index + w.length) (wordStep acc index w)

/-- One block of `longest_zero_run`: all zero at once, otherwise word by word. -/
def blockStep (acc : Nat × Nat × Nat) (index : Nat) (block : List Bytes) : Nat × Nat × Nat :=
  if allZero block.flatten then extendThrough acc (index + block.flatten.length)
  else wordsFrom block index acc

def blocksFrom : List (List Bytes) → Nat → Nat × Nat × Nat → Nat × Nat × Nat
  | [], _, acc => acc
  | b :: bs, index, acc => blocksFrom bs (index + b.flatten.length) (blockStep acc index b)

/-- `longest_zero_run`: the blocks, then the remainder a byte at a time. -/
def blockZeroRun (blocks : List (List Bytes)) (rest : Bytes) : Nat × Nat :=
  let (bs, bl, _) :=
    scanFrom rest blocks.flatten.flatten.length (blocksFrom blocks 0 (0, 0, 0))
  (bs, bl)

theorem scanFrom_append :
    ∀ (xs ys : Bytes) (index : Nat) (acc : Nat × Nat × Nat),
      scanFrom (xs ++ ys) index acc = scanFrom ys (index + xs.length) (scanFrom xs index acc)
  | [], _, _, _ => rfl
  | x :: xs, ys, index, acc => by
    simp only [List.cons_append, scanFrom, List.length_cons]
    rw [scanFrom_append xs ys (index + 1)]
    congr 1; omega

theorem scanStep_zero (acc : Nat × Nat × Nat) (index : Nat) :
    scanStep acc index 0 = extendThrough acc (index + 1) := by
  obtain ⟨bs, bl, rs⟩ := acc
  simp [scanStep, extendThrough]

theorem extend_extend (acc : Nat × Nat × Nat) {e e' : Nat} (h : e ≤ e') :
    extendThrough (extendThrough acc e) e' = extendThrough acc e' := by
  obtain ⟨bs, bl, rs⟩ := acc
  simp only [extendThrough]
  by_cases h1 : e - rs > bl
  · by_cases h2 : e' - rs > e - rs
    · simp [h1, h2, show e' - rs > bl by omega]
    · have : e' - rs = e - rs := by omega
      simp [h1, h2, show e' - rs > bl by omega, this]
  · simp only [h1, ↓reduceIte]

/-- Scanning a nonempty zero word or block extends the run through its end. -/
theorem scanFrom_zeros :
    ∀ (k index : Nat) (acc : Nat × Nat × Nat),
      scanFrom (List.replicate (k + 1) 0) index acc = extendThrough acc (index + k + 1)
  | 0, index, acc => by simp [scanFrom, scanStep_zero]
  | k + 1, index, acc => by
    rw [List.replicate_succ, scanFrom, scanFrom_zeros k (index + 1), scanStep_zero,
      extend_extend _ (by omega)]
    congr 1; omega

theorem scanFrom_nonzero_from :
    ∀ (rest : Bytes) (index bs bl : Nat), (∀ x ∈ rest, x ≠ 0) →
      scanFrom rest index (bs, bl, index) = (bs, bl, index + rest.length)
  | [], _, _, _, _ => by simp [scanFrom]
  | x :: rest, index, bs, bl, hx => by
    have hx0 : x ≠ 0 := hx x (List.mem_cons_self ..)
    simp only [scanFrom, scanStep, ne_eq, hx0, not_false_eq_true, ↓reduceIte]
    rw [scanFrom_nonzero_from rest (index + 1) bs bl (fun z hz => hx z (List.mem_cons_of_mem _ hz))]
    simp; omega

/-- Scanning a nonempty word without a zero byte restarts the run after it. -/
theorem scanFrom_nonzero (word : Bytes) (index bs bl rs : Nat) (hne : word ≠ [])
    (hx : ∀ x ∈ word, x ≠ 0) : scanFrom word index (bs, bl, rs) = (bs, bl, index + word.length) := by
  match word, hne, hx with
  | x :: rest, _, hx =>
    have hx0 : x ≠ 0 := hx x (List.mem_cons_self ..)
    simp only [scanFrom, scanStep, ne_eq, hx0, not_false_eq_true, ↓reduceIte]
    rw [scanFrom_nonzero_from rest (index + 1) bs bl (fun z hz => hx z (List.mem_cons_of_mem _ hz))]
    simp; omega

theorem extend_eq_scanFrom (word : Bytes) (index : Nat) (acc : Nat × Nat × Nat)
    (hne : word ≠ []) (hz : allZero word = true) :
    extendThrough acc (index + word.length) = scanFrom word index acc := by
  have hrep := allZero_replicate word hz
  obtain ⟨k, hk⟩ : ∃ k, word.length = k + 1 :=
    ⟨word.length - 1, by have := List.length_pos_iff.mpr hne; omega⟩
  rw [hrep, hk, scanFrom_zeros, List.length_replicate]
  congr 1

theorem wordStep_eq (acc : Nat × Nat × Nat) (index : Nat) (word : Bytes) (hne : word ≠ []) :
    wordStep acc index word = scanFrom word index acc := by
  unfold wordStep
  split
  · exact extend_eq_scanFrom word index acc hne (by assumption)
  · split
    · rename_i hn
      obtain ⟨bs, bl, rs⟩ := acc
      rw [scanFrom_nonzero word index bs bl rs hne]
      simpa [List.all_eq_true] using hn
    · rfl

theorem wordsFrom_eq :
    ∀ (words : List Bytes) (index : Nat) (acc : Nat × Nat × Nat), (∀ w ∈ words, w ≠ []) →
      wordsFrom words index acc = scanFrom words.flatten index acc
  | [], _, _, _ => rfl
  | w :: ws, index, acc, hne => by
    simp only [wordsFrom, List.flatten_cons, scanFrom_append]
    rw [wordStep_eq acc index w (hne w (List.mem_cons_self ..))]
    exact wordsFrom_eq ws _ _ (fun v hv => hne v (List.mem_cons_of_mem _ hv))

theorem blocksFrom_eq :
    ∀ (blocks : List (List Bytes)) (index : Nat) (acc : Nat × Nat × Nat),
      (∀ b ∈ blocks, b.flatten ≠ [] ∧ ∀ w ∈ b, w ≠ []) →
      blocksFrom blocks index acc = scanFrom blocks.flatten.flatten index acc
  | [], _, _, _ => rfl
  | b :: bs, index, acc, hne => by
    obtain ⟨hb, hw⟩ := hne b (List.mem_cons_self ..)
    have hstep : blockStep acc index b = scanFrom b.flatten index acc := by
      unfold blockStep
      split
      · exact extend_eq_scanFrom _ index acc hb (by assumption)
      · exact wordsFrom_eq b index acc hw
    simp only [blocksFrom, List.flatten_cons, List.flatten_append, scanFrom_append, hstep]
    exact blocksFrom_eq bs _ _ (fun c hc => hne c (List.mem_cons_of_mem _ hc))

/-- The Rust block scan finds the byte scan's run for every split of the
frame into nonempty words and blocks, so for its 32-byte blocks of 8-byte
words and its byte remainder. -/
theorem blockZeroRun_eq (blocks : List (List Bytes)) (rest : Bytes)
    (hne : ∀ b ∈ blocks, b.flatten ≠ [] ∧ ∀ w ∈ b, w ≠ []) :
    blockZeroRun blocks rest = longestZeroRun (blocks.flatten.flatten ++ rest) := by
  unfold blockZeroRun longestZeroRun
  rw [blocksFrom_eq blocks 0 _ hne, scanFrom_append]
  simp

/-! ## Wire, encoder, decoder -/

inductive Wire where
  /-- Subject kind 1: the frame's complete bytes. -/
  | literal (bytes : Bytes)
  /-- Subject kind 4: the bytes before and after the elided run. -/
  | gap (head tail : Bytes)
  deriving DecidableEq, Repr

/-- `elide_zero_gap` and the `write_frame` branch it drives. `s + n` beyond
the frame is the Rust `frame.get(end..)?` refusal, which `scan_run_zero`
shows never happens. -/
def encode (frame : Bytes) : Wire :=
  let (s, n) := longestZeroRun frame
  if frame.length ≤ maxFrame ∧ minGap ≤ n ∧ s + n ≤ frame.length then
    .gap (frame.take s) (frame.drop (s + n))
  else .literal frame

/-- The master encoder, which read the run again to check it was zero. -/
def encodeChecked (frame : Bytes) : Wire :=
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

/-- Dropping the master encoder's second read of the run changes nothing. -/
theorem encode_eq_checked (frame : Bytes) : encode frame = encodeChecked frame := by
  have hz := (scan_run_zero frame).2
  unfold encode encodeChecked
  generalize longestZeroRun frame = r at hz
  obtain ⟨s, n⟩ := r
  simp only at hz ⊢
  simp only [hz, and_true]

theorem roundtrip (frame : Bytes) : decode frame.length (encode frame) = some frame := by
  have hzero := (scan_run_zero frame).2
  unfold encode
  generalize hr : longestZeroRun frame = r at hzero
  obtain ⟨s, n⟩ := r
  simp only at hzero ⊢
  split
  · rename_i hg
    obtain ⟨hmax, hmin, hfit⟩ := hg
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
    obtain ⟨_, hmin, hfit⟩ := hg
    cases he
    simp only [wireBytes, List.length_take, List.length_drop, minGap] at *
    constructor <;> omega
  · cases he

/-! ## Step bounds (`TimeM`) -/

structure TimeM (α : Type) where
  val : α
  steps : Nat

/-- The encoder scans the frame once. -/
def encodeM (frame : Bytes) : TimeM Wire :=
  ⟨encode frame, frame.length + 1⟩

/-- The master encoder scanned the frame and read the elided run once more. -/
def encodeCheckedM (frame : Bytes) : TimeM Wire :=
  ⟨encodeChecked frame, frame.length + (longestZeroRun frame).2 + 1⟩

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
    (encodeM frame).steps ≤ frame.length + 1 ∧ (encodeCheckedM frame).steps ≤ 2 * frame.length + 1 := by
  have := longestZeroRun_le_length frame
  simp only [encodeM, encodeCheckedM]; omega

/-- Both encoders write the same wire; the master one read the run again. -/
theorem encode_saves_rescan (frame : Bytes) :
    (encodeM frame).val = (encodeCheckedM frame).val ∧
      (encodeM frame).steps + (longestZeroRun frame).2 = (encodeCheckedM frame).steps := by
  simp only [encodeM, encodeCheckedM, encode_eq_checked, true_and]
  omega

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

/-- Vector 6: one 32-byte block of 8-byte words (a record word, two zero
words, a mixed word) and an 8-byte remainder: the block scan finds the byte
scan's run across the word, block and remainder boundaries. The compiled
scan is compared with a byte-at-a-time oracle at every alignment in
`zero_run_scan_tests.rs`. -/
def vecBlocks : List (List Bytes) :=
  [[[1, 2, 3, 4, 5, 6, 7, 8], List.replicate 8 0, List.replicate 8 0, [0, 0, 0, 0, 9, 9, 9, 9]]]
def vecRest : Bytes := [0, 0, 0, 0, 0, 0, 0, 7]

theorem vector_block_scan :
    blockZeroRun vecBlocks vecRest = (8, 20) ∧
      longestZeroRun (vecBlocks.flatten.flatten ++ vecRest) = (8, 20) := by
  decide

/-- Mutant 3: a word without a zero byte restarts the run at the word's
start instead of after it. -/
def wordStepRestartAtStart (acc : Nat × Nat × Nat) (index : Nat) (word : Bytes) :
    Nat × Nat × Nat :=
  if allZero word then extendThrough acc (index + word.length)
  else if word.all (· != 0) then (acc.1, acc.2.1, index)
  else scanFrom word index acc

/-- Concrete mutant kill: a record word followed by a zero block would claim
the record word as part of the gap. -/
theorem mutant_restart_at_word_start_is_caught :
    extendThrough (wordStepRestartAtStart (0, 0, 0) 0 (List.replicate 8 1)) 32 = (0, 32, 0) ∧
      extendThrough (wordStep (0, 0, 0) 0 (List.replicate 8 1)) 32 = (8, 24, 8) := by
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
