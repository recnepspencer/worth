/-
Slicing-by-8 CRC32C for the Store's durable frames.

Mirrors
  workspaces/worth-store/crates/worth-store-physical-format/src/record_framing/crc32c.rs
    * `bit_step`                      -> `bitStep`
    * `slicing_tables` (`TABLES[0]`)  -> `t0`; (`TABLES[k+1]`) -> `tab`
    * `word_round`                    -> `wordRound`
    * `byte_round`                    -> `sarwate`
    * `update`                        -> `update`
    * `checksum`                      -> `checksum`
    * `Crc32cStream::{begin, update, finish}`
                                      -> `checksum`: `begin` is the `!0`
                                         register, each `update` one fold
                                         step over a part, `finish` the
                                         final complement

The definition is the bit-at-a-time loop the Store used before: per byte,
`crc ^= byte` then eight `bit_step`s (`byteSpec`, `checksumSpec`). Every
durable frame, manifest block, root, catalog and checkpoint record is sealed
and verified through `checksum`, so equality of the two functions on every
input is equality of every byte the Store writes and every verdict it
reaches.

  * `bitStep_xor`, `steps_xor`: a register step is linear over XOR;
  * `steps_low_zero`: steps over a register whose low bits are clear shift;
  * `sarwate_eq`: one table byte round is eight bit steps of `crc ^ byte`;
  * `tab_eq`: `TABLES[k][i]` is the register after byte `i` and `k` zero bytes;
  * `wordRound_eq`: one eight-byte round is eight bytes of the definition;
  * `update_eq`, `checksum_eq_spec`: the production checksum equals the
    definition for every byte sequence and every split into parts;
  * `updateRounds_eq`, `rounds_consume_every_byte`, `rounds_bound`,
    `page_rounds`: `n` bytes take `n / 8` eight-byte rounds and `n % 8` byte
    rounds (at most `n / 8 + 7`) where the definition takes `8 n` register
    steps; a 4 KiB page takes 512 rounds instead of 32768 steps.

The decided vectors are reproduced by the Rust court
`record_framing/crc32c_equivalence.rs`
(`checksum_reproduces_the_lean_model_vectors`).
-/
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/record_framing/crc32c.rs:25-55 sha256:7ac1d33b6a16d8aa24ae61dd313c0bdf818d5f2c380f523b1fb3ddb450761d46
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/record_framing/crc32c.rs:70-131 sha256:58bb95ba0904e12e76643cadbe9cf2fb538d480ac11390ca4eb592f5651989be

namespace Crc32cSlicing

abbrev Reg := BitVec 32
abbrev Byte := BitVec 8

/-- `REVERSED_CASTAGNOLI_POLYNOMIAL`. -/
def poly : Reg := 0x82f63b78#32

/-- `bit_step`: `(crc >> 1) ^ (POLY & 0u32.wrapping_sub(crc & 1))`. -/
def bitStep (c : Reg) : Reg := (c >>> 1) ^^^ (poly &&& (0#32 - (c &&& 1#32)))

theorem and_one_eq (c : Reg) : c &&& 1#32 = if c.getLsbD 0 then 1#32 else 0#32 := by
  apply BitVec.eq_of_getLsbD_eq
  intro i hi
  by_cases h : c.getLsbD 0 <;> by_cases hi0 : i = 0 <;> simp_all

theorem bitStep_eq (c : Reg) :
    bitStep c = if c.getLsbD 0 then (c >>> 1) ^^^ poly else c >>> 1 := by
  unfold bitStep
  rw [and_one_eq]
  by_cases h : c.getLsbD 0
  · simp only [h, ↓reduceIte]
    have h1 : (0#32 - 1#32) = 4294967295#32 := by decide
    have h2 : poly &&& 4294967295#32 = poly := by decide
    rw [h1, h2]
  · simp only [h, ↓reduceIte, Bool.false_eq_true]
    have h1 : (0#32 - 0#32) = 0#32 := by decide
    have h2 : poly &&& 0#32 = 0#32 := by decide
    rw [h1, h2, BitVec.xor_zero]

theorem bitStep_xor (a b : Reg) : bitStep (a ^^^ b) = bitStep a ^^^ bitStep b := by
  rw [bitStep_eq, bitStep_eq a, bitStep_eq b, BitVec.ushiftRight_xor_distrib]
  have hx : (a ^^^ b).getLsbD 0 = (a.getLsbD 0 ^^ b.getLsbD 0) := BitVec.getLsbD_xor
  rw [hx]
  cases a.getLsbD 0 <;> cases b.getLsbD 0 <;>
    simp only [Bool.xor_false, Bool.xor_true, Bool.not_true, Bool.not_false,
      Bool.false_eq_true, ↓reduceIte] <;>
    ac_nf <;> rw [← BitVec.xor_assoc, BitVec.xor_self, BitVec.zero_xor]


/-- `steps n c`: `n` register bit steps. -/
def steps : Nat → Reg → Reg
  | 0, c => c
  | n + 1, c => steps n (bitStep c)

theorem steps_xor (n : Nat) (a b : Reg) : steps n (a ^^^ b) = steps n a ^^^ steps n b := by
  induction n generalizing a b with
  | zero => rfl
  | succ n ih => simp only [steps, bitStep_xor, ih]

theorem steps_add (m n : Nat) (c : Reg) : steps (m + n) c = steps n (steps m c) := by
  induction m generalizing c with
  | zero => simp [steps]
  | succ m ih =>
    rw [Nat.succ_add]
    simp only [steps]
    exact ih _

theorem ushr_ushr (x : Reg) (a b : Nat) : x >>> a >>> b = x >>> (a + b) := by
  apply BitVec.eq_of_getLsbD_eq
  intro i _
  simp only [BitVec.getLsbD_ushiftRight, Nat.add_assoc]

theorem steps_low_zero (k : Nat) (x : Reg) (h : ∀ i, i < k → x.getLsbD i = false) :
    steps k x = x >>> k := by
  induction k generalizing x with
  | zero => simp [steps]
  | succ k ih =>
    have h0 : x.getLsbD 0 = false := h 0 (by omega)
    have hs : bitStep x = x >>> 1 := by
      rw [bitStep_eq, h0]; rfl
    simp only [steps, hs]
    rw [ih]
    · rw [ushr_ushr]
      congr 1
      omega
    · intro i hi
      rw [BitVec.getLsbD_ushiftRight]
      exact h (1 + i) (by omega)

def zext (b : Byte) : Reg := b.setWidth 32

/-- The definition, one byte: XOR the byte in, then eight bit steps. -/
def byteSpec (c : Reg) (b : Byte) : Reg := steps 8 (c ^^^ zext b)

/-- `TABLES[0]`: the register after eight bit steps of a lone byte. -/
def t0 (i : Byte) : Reg := steps 8 (zext i)

/-- `byte_round`: `(crc >> 8) ^ TABLES[0][(crc as u8) ^ byte]`. -/
def sarwate (c : Reg) (b : Byte) : Reg := (c >>> 8) ^^^ t0 (c.setWidth 8 ^^^ b)

theorem split_low_byte (c : Reg) (b : Byte) :
    c ^^^ zext b = ((c >>> 8) <<< 8) ^^^ zext (c.setWidth 8 ^^^ b) := by
  apply BitVec.eq_of_getLsbD_eq
  intro i hi
  simp only [zext, BitVec.getLsbD_xor, BitVec.getLsbD_shiftLeft, BitVec.getLsbD_ushiftRight,
    BitVec.getLsbD_setWidth]
  by_cases h8 : i < 8
  · simp [h8, hi]
  · have : 8 + (i - 8) = i := by omega
    simp [h8, hi, this, BitVec.getLsbD_of_ge b i (by omega)]

theorem sarwate_eq (c : Reg) (b : Byte) : sarwate c b = byteSpec c b := by
  unfold sarwate byteSpec t0
  rw [split_low_byte, steps_xor, steps_low_zero 8 ((c >>> 8) <<< 8)]
  · congr 1
    apply BitVec.eq_of_getLsbD_eq
    intro i hi
    simp only [BitVec.getLsbD_ushiftRight, BitVec.getLsbD_shiftLeft]
    have : 8 + i - 8 = i := by omega
    simp only [this]
    by_cases hc : 8 + i < 32
    · simp [hc]
    · have : c.getLsbD (8 + i) = false := BitVec.getLsbD_of_ge c (8 + i) (by omega)
      simp [hc, this]
  · intro i hi
    simp [BitVec.getLsbD_shiftLeft, hi]


/-- `slicing_tables`: `TABLES[k+1][i] = (TABLES[k][i] >> 8) ^ TABLES[0][TABLES[k][i] & 0xff]`. -/
def tab : Nat → Byte → Reg
  | 0, i => t0 i
  | k + 1, i => (tab k i >>> 8) ^^^ t0 ((tab k i).setWidth 8)

/-- The table recurrence is a byte round over a zero byte. -/
theorem tab_succ (k : Nat) (i : Byte) : tab (k + 1) i = sarwate (tab k i) 0#8 := by
  simp only [tab, sarwate, BitVec.xor_zero]

theorem zext_zero : zext 0#8 = 0#32 := by decide

theorem tab_eq (k : Nat) (i : Byte) : tab k i = steps (8 * (k + 1)) (zext i) := by
  induction k with
  | zero => rfl
  | succ k ih =>
    rw [tab_succ, sarwate_eq, byteSpec, zext_zero, BitVec.xor_zero, ih, ← steps_add]
    congr 1

/-- `u32::from_le_bytes([w0, w1, w2, w3])`. -/
def le32 (w0 w1 w2 w3 : Byte) : Reg :=
  zext w0 ||| (zext w1 <<< 8) ||| (zext w2 <<< 16) ||| (zext w3 <<< 24)

/-- `(x >> 8j) as u8`. -/
def lowByte (x : Reg) (j : Nat) : Byte := (x >>> (8 * j)).setWidth 8

/-- `word_round`. -/
def wordRound (c : Reg) (w0 w1 w2 w3 w4 w5 w6 w7 : Byte) : Reg :=
  let low := c ^^^ le32 w0 w1 w2 w3
  tab 7 (lowByte low 0) ^^^ tab 6 (lowByte low 1) ^^^ tab 5 (lowByte low 2) ^^^
    tab 4 (lowByte low 3) ^^^ tab 3 w4 ^^^ tab 2 w5 ^^^ tab 1 w6 ^^^ tab 0 w7

theorem getLsbD_zext (b : Byte) (j : Nat) : (zext b).getLsbD j = (decide (j < 8) && b.getLsbD j) := by
  unfold zext
  rw [BitVec.getLsbD_setWidth]
  by_cases h : j < 8
  · have : j < 32 := by omega
    simp [h, this]
  · simp [h, BitVec.getLsbD_of_ge b j (by omega)]

theorem le32_xor (w0 w1 w2 w3 : Byte) :
    le32 w0 w1 w2 w3 = zext w0 ^^^ (zext w1 <<< 8) ^^^ (zext w2 <<< 16) ^^^ (zext w3 <<< 24) := by
  apply BitVec.eq_of_getLsbD_eq
  intro i hi
  simp only [le32, BitVec.getLsbD_or, BitVec.getLsbD_xor, BitVec.getLsbD_shiftLeft, getLsbD_zext]
  rcases (by omega : i < 8 ∨ (8 ≤ i ∧ i < 16) ∨ (16 ≤ i ∧ i < 24) ∨ 24 ≤ i) with
    h | h | h | h
  · have a1 : i < 8 := h
    have a2 : i < 16 := by omega
    have a3 : i < 24 := by omega
    simp [a1, a2, a3, hi]
  · have a1 : ¬ i < 8 := by omega
    have a2 : i - 8 < 8 := by omega
    have a3 : i < 16 := h.2
    have a4 : i < 24 := by omega
    simp [a1, a2, a3, a4, hi]
  · have a1 : ¬ i < 8 := by omega
    have a2 : ¬ i - 8 < 8 := by omega
    have a3 : i - 16 < 8 := by omega
    have a4 : ¬ i < 16 := by omega
    have a5 : i < 24 := h.2
    simp [a1, a2, a3, a4, a5, hi]
  · have a1 : ¬ i < 8 := by omega
    have a2 : ¬ i - 8 < 8 := by omega
    have a3 : ¬ i - 16 < 8 := by omega
    have a4 : i - 24 < 8 := by omega
    have a5 : ¬ i < 16 := by omega
    have a6 : ¬ i < 24 := by omega
    simp [a1, a2, a3, a4, a5, a6, hi]


theorem getLsbD_lowByte (x : Reg) (j m : Nat) :
    (lowByte x j).getLsbD m = (decide (m < 8) && x.getLsbD (8 * j + m)) := by
  unfold lowByte
  rw [BitVec.getLsbD_setWidth, BitVec.getLsbD_ushiftRight]

theorem le32_lowBytes (x : Reg) :
    le32 (lowByte x 0) (lowByte x 1) (lowByte x 2) (lowByte x 3) = x := by
  apply BitVec.eq_of_getLsbD_eq
  intro i hi
  simp only [le32, BitVec.getLsbD_or, BitVec.getLsbD_shiftLeft, getLsbD_zext, getLsbD_lowByte]
  rcases (by omega : i < 8 ∨ (8 ≤ i ∧ i < 16) ∨ (16 ≤ i ∧ i < 24) ∨ 24 ≤ i) with
    h | h | h | h
  · have a2 : i < 16 := by omega
    have a3 : i < 24 := by omega
    simp [h, a2, a3, hi]
  · have a1 : ¬ i < 8 := by omega
    have a2 : i - 8 < 8 := by omega
    have a4 : i < 24 := by omega
    have e : 8 * 1 + (i - 8) = i := by omega
    simp [a1, a2, h.2, a4, hi, e]
  · have a1 : ¬ i < 8 := by omega
    have a2 : ¬ i - 8 < 8 := by omega
    have a3 : i - 16 < 8 := by omega
    have a4 : ¬ i < 16 := by omega
    have e : 8 * 2 + (i - 16) = i := by omega
    simp [a1, a2, a3, a4, h.2, hi, e]
  · have a1 : ¬ i < 8 := by omega
    have a2 : ¬ i - 8 < 8 := by omega
    have a3 : ¬ i - 16 < 8 := by omega
    have a4 : i - 24 < 8 := by omega
    have a5 : ¬ i < 16 := by omega
    have a6 : ¬ i < 24 := by omega
    have e : 8 * 3 + (i - 24) = i := by omega
    simp [a1, a2, a3, a4, a5, a6, hi, e]

/-- A byte placed `8j` bits up is consumed by `8j` steps as a pure shift. -/
theorem steps_shifted (b : Byte) (j n : Nat) (hj : j ≤ 3) :
    steps (8 * j + n) (zext b <<< (8 * j)) = steps n (zext b) := by
  rw [steps_add, steps_low_zero (8 * j)]
  · congr 1
    apply BitVec.eq_of_getLsbD_eq
    intro i hi
    rw [BitVec.getLsbD_ushiftRight, BitVec.getLsbD_shiftLeft, getLsbD_zext, getLsbD_zext]
    have e : 8 * j + i - 8 * j = i := by omega
    by_cases h8 : i < 8
    · have : 8 * j + i < 32 := by omega
      simp [e, h8, this]
    · simp [e, h8]
  · intro i hi
    rw [BitVec.getLsbD_shiftLeft]
    simp [hi]

theorem steps64_le32 (w0 w1 w2 w3 : Byte) :
    steps 64 (le32 w0 w1 w2 w3) =
      steps 64 (zext w0) ^^^ steps 56 (zext w1) ^^^ steps 48 (zext w2) ^^^ steps 40 (zext w3) := by
  have s1 : steps 64 (zext w1 <<< 8) = steps 56 (zext w1) := steps_shifted w1 1 56 (by omega)
  have s2 : steps 64 (zext w2 <<< 16) = steps 48 (zext w2) := steps_shifted w2 2 48 (by omega)
  have s3 : steps 64 (zext w3 <<< 24) = steps 40 (zext w3) := steps_shifted w3 3 40 (by omega)
  rw [le32_xor, steps_xor, steps_xor, steps_xor, s1, s2, s3]

/-- The definition over a byte sequence. -/
def crcSpec (c : Reg) (bytes : List Byte) : Reg := bytes.foldl byteSpec c

theorem wordRound_eq (c : Reg) (w0 w1 w2 w3 w4 w5 w6 w7 : Byte) :
    wordRound c w0 w1 w2 w3 w4 w5 w6 w7 = crcSpec c [w0, w1, w2, w3, w4, w5, w6, w7] := by
  have hlow := steps64_le32 (lowByte (c ^^^ le32 w0 w1 w2 w3) 0)
    (lowByte (c ^^^ le32 w0 w1 w2 w3) 1) (lowByte (c ^^^ le32 w0 w1 w2 w3) 2)
    (lowByte (c ^^^ le32 w0 w1 w2 w3) 3)
  rw [le32_lowBytes] at hlow
  have hc := steps64_le32 w0 w1 w2 w3
  unfold wordRound
  simp only [tab_eq]
  simp only [Nat.reduceMul, Nat.reduceAdd]
  rw [← hlow, steps_xor, hc]
  simp only [crcSpec, List.foldl, byteSpec, steps_xor, ← steps_add, Nat.reduceAdd]
  ac_nf


/-- `update`: eight-byte rounds over `as_chunks::<8>()`, then one byte round
    per remainder byte. -/
def update : Reg → List Byte → Reg
  | c, w0 :: w1 :: w2 :: w3 :: w4 :: w5 :: w6 :: w7 :: rest =>
      update (wordRound c w0 w1 w2 w3 w4 w5 w6 w7) rest
  | c, rest => rest.foldl sarwate c

theorem foldl_sarwate (c : Reg) (bytes : List Byte) : bytes.foldl sarwate c = crcSpec c bytes := by
  unfold crcSpec
  have : sarwate = byteSpec := by funext c b; exact sarwate_eq c b
  rw [this]

theorem update_eq (c : Reg) (bytes : List Byte) : update c bytes = crcSpec c bytes := by
  fun_induction update c bytes with
  | case1 c w0 w1 w2 w3 w4 w5 w6 w7 rest ih =>
    rw [ih, wordRound_eq]
    simp [crcSpec, List.foldl]
  | case2 c rest _ => exact foldl_sarwate c rest

/-- `checksum` and `Crc32cStream`: `!parts.fold(!0, update)`. -/
def checksum (parts : List (List Byte)) : Reg := ~~~(parts.foldl update (~~~0#32))

/-- The bit-at-a-time definition the Store used before: `!crc` after every
    byte of every part, in order. -/
def checksumSpec (parts : List (List Byte)) : Reg := ~~~(crcSpec (~~~0#32) parts.flatten)

theorem foldl_update (c : Reg) (parts : List (List Byte)) :
    parts.foldl update c = crcSpec c parts.flatten := by
  induction parts generalizing c with
  | nil => rfl
  | cons part parts ih =>
    rw [List.foldl_cons, ih, update_eq, List.flatten_cons]
    simp [crcSpec, List.foldl_append]

/-- Every checksum, so every frame, manifest, root and WAL byte the Store
    writes or verifies, is bit-identical to the bit-at-a-time definition. -/
theorem checksum_eq_spec (parts : List (List Byte)) : checksum parts = checksumSpec parts := by
  unfold checksum checksumSpec
  rw [foldl_update]

/-! ## Work -/

/-- Register steps the bit-at-a-time definition performs. -/
def bitwiseSteps (bytes : List Byte) : Nat := 8 * bytes.length

/-- (eight-byte rounds, single-byte rounds) `update` executes. -/
def updateRounds : List Byte → Nat × Nat
  | _ :: _ :: _ :: _ :: _ :: _ :: _ :: _ :: rest =>
      ((updateRounds rest).1 + 1, (updateRounds rest).2)
  | rest => (0, rest.length)

theorem updateRounds_eq (bytes : List Byte) :
    updateRounds bytes = (bytes.length / 8, bytes.length % 8) := by
  fun_induction updateRounds bytes with
  | case1 _ _ _ _ _ _ _ _ rest ih =>
    rw [ih]
    simp only [List.length_cons, Prod.mk.injEq]
    omega
  | case2 rest h =>
    match rest, h with
    | [], _ | [_], _ | [_, _], _ | [_, _, _], _ | [_, _, _, _], _ | [_, _, _, _, _], _
    | [_, _, _, _, _, _], _ | [_, _, _, _, _, _, _], _ => simp
    | _ :: _ :: _ :: _ :: _ :: _ :: _ :: _ :: _, h => exact (h _ _ _ _ _ _ _ _ _ rfl).elim

/-- Each byte is consumed by exactly one round. -/
theorem rounds_consume_every_byte (bytes : List Byte) :
    8 * (updateRounds bytes).1 + (updateRounds bytes).2 = bytes.length := by
  rw [updateRounds_eq]
  simp only
  omega

/-- At most `n / 8 + 7` table rounds against `8 n` register steps: one
    round per eight bytes in bulk, independent of the byte values. -/
theorem rounds_bound (bytes : List Byte) :
    (updateRounds bytes).1 + (updateRounds bytes).2 ≤ bytes.length / 8 + 7 ∧
      bitwiseSteps bytes = 64 * (bytes.length / 8) + 8 * (bytes.length % 8) := by
  rw [updateRounds_eq]
  simp only [bitwiseSteps]
  omega

/-- A 4 KiB page: 512 rounds instead of 32768 register steps. -/
theorem page_rounds (bytes : List Byte) (h : bytes.length = 4096) :
    updateRounds bytes = (512, 0) ∧ bitwiseSteps bytes = 32768 := by
  rw [updateRounds_eq, h]
  simp [bitwiseSteps, h]

/-! ## Vectors -/

def ascii (s : String) : List Byte := s.toList.map fun ch => BitVec.ofNat 8 ch.toNat

theorem castagnoli_check_value : checksum [ascii "123456789"] = 0xe3069283#32 := by decide

theorem split_check_value : checksum [ascii "1234", [], ascii "56789"] = 0xe3069283#32 := by decide

theorem empty_checksum : checksum [] = 0#32 := by decide

theorem table_entries :
    tab 0 1#8 = 0xf26b8303#32 ∧ tab 0 0x80#8 = 0x82f63b78#32 := by decide

end Crc32cSlicing
