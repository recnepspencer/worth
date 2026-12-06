/-
Rewriting one field of a durable frame without reading the bytes after it.

Mirrors
  workspaces/worth-store/crates/worth-store-physical-format/src/record_framing/
    crc32c.rs                  `bit_step` -> `bitStep`, `byte_round` -> `sarwate`
    crc32c_zero_extension.rs   `zero_extension_operators` -> `zeroOp`,
                               `apply_operator` -> `applyOp`,
                               `extend_over_zero_bytes` -> `extend 32 0`,
                               `field_replacement_delta` -> `restampDelta`,
                               `checksum_with_field_inserted` -> `sealedArtifact`
    durable_frame.rs           `restamp_data_frame_page_lsn` -> `restamp`,
                               `sealed_frame_artifact_checksum` -> `sealedArtifact`
  workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/
    access/segment_membership/update_planning.rs  `stage`             -> `sealedArtifact`
    planning/rebased_root/projection.rs           `free_space_checksum` -> `sealedArtifact`

CRC32C is linear over XOR, so replacing a field changes the checksum by the
field's byte difference carried over the bytes after it as zeros
(`checksum_field_replacement`), and carrying a register over `n` zero bytes
is one 32-column table per set bit of `n` (`zeroOp_eq`, `extend_eq`). The
restamp is the reseal on a verified frame (`restamp_eq_reseal`) and never
makes a corrupted frame verify (`restamp_preserves_verification`). The
checksum of every byte of a sealed frame follows from its stored frame
checksum in the same way (`sealed_artifact_eq_iff_verified`), so a planner
that has just sealed a block references it by that derived checksum instead
of a second pass over its bytes (`sealed_artifact_eq_artifact_checksum`).

`checksumSpec` is the bit-at-a-time definition; `specs/lean/crc32c_slicing`
proves the production `checksum` equal to it on every input.
-/
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/record_framing/crc32c.rs:24-26 sha256:15880183ebb8a7d0ef03987a1dc298a342d039c40f81aab4e9c403cae7ea22f8
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/record_framing/crc32c.rs:84-89 sha256:5a3384ceba4ebfeff17950b2714ed6d575bf65931a4a0d26015b7ac44af8b0ca
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/record_framing/crc32c_zero_extension.rs:14-97 sha256:f1a8a88a2de2e3951f75a17926b3fbc12e4fad57039ddaaa711e1ffb38916912
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/record_framing/durable_frame.rs:180-240 sha256:e63d374ff07ca1e91b1ab86b9572be0c76dca4487e4f6d3f3cb0ed605abee5a7
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/segment_membership/update_planning.rs:251-258 sha256:c54640bfdd53120d8cb8d1d786204610b03ca98f68a089d8fadcaa41fddf3430
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/planning/rebased_root/projection.rs:278-281 sha256:7137df2b1df409968bbda75c0ccf97c29df20785214c7c4de7bfab4f9eb75db7
namespace Crc32cFieldRestamp

abbrev Reg := BitVec 32
abbrev Byte := BitVec 8

/-! ## The CRC32C definition (as in `specs/lean/crc32c_slicing`) -/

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

theorem bitStep_zero : bitStep 0#32 = 0#32 := by decide

/-- `steps n c`: `n` register bit steps. -/
def steps : Nat → Reg → Reg
  | 0, c => c
  | n + 1, c => steps n (bitStep c)

theorem steps_xor (n : Nat) (a b : Reg) : steps n (a ^^^ b) = steps n a ^^^ steps n b := by
  induction n generalizing a b with
  | zero => rfl
  | succ n ih => simp only [steps, bitStep_xor, ih]

theorem steps_zero (n : Nat) : steps n 0#32 = 0#32 := by
  induction n with
  | zero => rfl
  | succ n ih => simp only [steps, bitStep_zero, ih]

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

theorem zext_xor (a b : Byte) : zext (a ^^^ b) = zext a ^^^ zext b := by
  apply BitVec.eq_of_getLsbD_eq
  intro i hi
  simp only [zext, BitVec.getLsbD_setWidth, BitVec.getLsbD_xor]
  simp [hi]

theorem zext_zero : zext 0#8 = 0#32 := by decide

/-- The definition, one byte: XOR the byte in, then eight bit steps. -/
def byteSpec (c : Reg) (b : Byte) : Reg := steps 8 (c ^^^ zext b)

/-- The definition over a byte sequence. -/
def crcSpec (c : Reg) (bytes : List Byte) : Reg := bytes.foldl byteSpec c

/-- The bit-at-a-time checksum over every part: `checksum`
(`Crc32cSlicing.checksum_eq_spec`). -/
def checksumSpec (parts : List (List Byte)) : Reg := ~~~(crcSpec (~~~0#32) parts.flatten)

/-! ## `byte_round` is the definition -/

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

theorem foldl_sarwate (c : Reg) (bytes : List Byte) :
    bytes.foldl sarwate c = crcSpec c bytes := by
  unfold crcSpec
  have : sarwate = byteSpec := by funext c b; exact sarwate_eq c b
  rw [this]

/-! ## The definition is linear -/

/-- Equal-length messages: the register difference is the register of the
byte difference from zero. -/
theorem crcSpec_xor (a b : Reg) (xs ys : List Byte) (h : xs.length = ys.length) :
    crcSpec (a ^^^ b) (List.zipWith (· ^^^ ·) xs ys) = crcSpec a xs ^^^ crcSpec b ys := by
  induction xs generalizing a b ys with
  | nil =>
    cases ys with
    | nil => rfl
    | cons _ _ => simp at h
  | cons x xs ih =>
    cases ys with
    | nil => simp at h
    | cons y ys =>
      simp only [List.length_cons, Nat.add_right_cancel_iff] at h
      simp only [List.zipWith_cons_cons, crcSpec, List.foldl_cons] at ih ⊢
      have hb : byteSpec (a ^^^ b) (x ^^^ y) = byteSpec a x ^^^ byteSpec b y := by
        unfold byteSpec
        rw [zext_xor, ← steps_xor]
        ac_nf
      rw [hb]
      exact ih _ _ _ h

theorem crcSpec_append (c : Reg) (xs ys : List Byte) :
    crcSpec c (xs ++ ys) = crcSpec (crcSpec c xs) ys := by
  simp [crcSpec, List.foldl_append]

/-- Zero bytes only advance the register: eight bit steps each. -/
theorem crcSpec_zeros (c : Reg) (n : Nat) :
    crcSpec c (List.replicate n 0#8) = steps (8 * n) c := by
  induction n generalizing c with
  | zero => rfl
  | succ n ih =>
    rw [List.replicate_succ]
    simp only [crcSpec, List.foldl_cons] at ih ⊢
    rw [ih, byteSpec, zext_zero, BitVec.xor_zero, ← steps_add]
    congr 1
    omega

theorem zipWith_xor_zeros (xs : List Byte) :
    List.zipWith (· ^^^ ·) xs (List.replicate xs.length 0#8) = xs := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    simp only [List.length_cons, List.replicate_succ, List.zipWith_cons_cons, BitVec.xor_zero]
    rw [ih]

theorem zipWith_xor_cancel (old new : List Byte) (h : old.length = new.length) :
    List.zipWith (· ^^^ ·) old (List.zipWith (· ^^^ ·) old new) = new := by
  induction old generalizing new with
  | nil => cases new with
    | nil => rfl
    | cons _ _ => simp at h
  | cons o old ih =>
    cases new with
    | nil => simp at h
    | cons n new =>
      simp only [List.length_cons, Nat.add_right_cancel_iff] at h
      simp only [List.zipWith_cons_cons]
      rw [ih new h, ← BitVec.xor_assoc, BitVec.xor_self, BitVec.zero_xor]

theorem not_xor (x y : Reg) : ~~~(x ^^^ y) = ~~~x ^^^ y := by
  apply BitVec.eq_of_getLsbD_eq
  intro i hi
  simp only [BitVec.getLsbD_not, BitVec.getLsbD_xor, hi, decide_true, Bool.true_and]
  cases x.getLsbD i <;> cases y.getLsbD i <;> rfl

/-! ## Field replacement -/

/-- The checksum change when the field `old` becomes `new` with `trailing`
covered bytes after it: the field's byte difference, carried over the
trailing bytes as zeros. -/
def fieldDelta (old new : List Byte) (trailing : Nat) : Reg :=
  steps (8 * trailing) (crcSpec 0#32 (List.zipWith (· ^^^ ·) old new))

/-- Replacing a field changes the checksum by `fieldDelta`, whatever the
bytes before (`pre`) and after (`post`) it. -/
theorem checksum_field_replacement (pre old new post : List Byte)
    (h : old.length = new.length) :
    checksumSpec [pre ++ new, post] =
      checksumSpec [pre ++ old, post] ^^^ fieldDelta old new post.length := by
  unfold checksumSpec fieldDelta
  simp only [List.flatten_cons, List.flatten_nil, List.append_nil, crcSpec_append]
  have hlen : old.length = (List.zipWith (· ^^^ ·) old new).length := by
    simp [List.length_zipWith, h]
  have hnew := crcSpec_xor (crcSpec (~~~0#32) pre) 0#32 old
    (List.zipWith (· ^^^ ·) old new) hlen
  rw [zipWith_xor_cancel old new h, BitVec.xor_zero] at hnew
  rw [hnew]
  have hpost := crcSpec_xor (crcSpec (crcSpec (~~~0#32) pre) old)
    (crcSpec 0#32 (List.zipWith (· ^^^ ·) old new)) post
    (List.replicate post.length 0#8) (by simp)
  rw [zipWith_xor_zeros, crcSpec_zeros] at hpost
  rw [hpost, not_xor]

/-! ## Zero-extension operators -/

/-- `1u32 << bit`. -/
def unit (j : Nat) : Reg := 1#32 <<< j

/-- `apply_operator` up to column `j`: XOR of the columns of the set bits
of `c` below `j`. -/
def applyUpTo (cols : Nat → Reg) (c : Reg) : Nat → Reg
  | 0 => 0#32
  | j + 1 => applyUpTo cols c j ^^^ (if c.getLsbD j then cols j else 0#32)

/-- `apply_operator`: the linear map with columns `cols`, applied to `c`. -/
def applyOp (cols : Nat → Reg) (c : Reg) : Reg := applyUpTo cols c 32

/-- The bits of `c` below `j`, one unit at a time. -/
def lowPart (c : Reg) : Nat → Reg
  | 0 => 0#32
  | j + 1 => lowPart c j ^^^ (if c.getLsbD j then unit j else 0#32)

theorem getLsbD_unit (j i : Nat) (hj : j < 32) (hi : i < 32) :
    (unit j).getLsbD i = decide (i = j) := by
  unfold unit
  rw [BitVec.getLsbD_shiftLeft]
  by_cases hij : i = j
  · subst hij; simp [hi]
  · by_cases hlt : i < j
    · simp [hlt, hij, hi]
    · have : i - j ≠ 0 := by omega
      simp [hlt, hij, hi, BitVec.getLsbD_one, this]

theorem getLsbD_lowPart (c : Reg) (j i : Nat) (hj : j ≤ 32) (hi : i < 32) :
    (lowPart c j).getLsbD i = (decide (i < j) && c.getLsbD i) := by
  induction j with
  | zero => simp [lowPart]
  | succ j ih =>
    simp only [lowPart, BitVec.getLsbD_xor]
    rw [ih (by omega)]
    by_cases hb : c.getLsbD j
    · simp only [hb, ↓reduceIte]
      rw [getLsbD_unit j i (by omega) hi]
      by_cases hij : i = j
      · subst hij; simp [hb]
      · by_cases hlt : i < j
        · have : i < j + 1 := by omega
          simp [hlt, hij, this]
        · have : ¬ i < j + 1 := by omega
          simp [hlt, hij, this]
    · simp only [hb, Bool.false_eq_true, ↓reduceIte, BitVec.getLsbD_zero, Bool.xor_false]
      by_cases hij : i = j
      · subst hij; simp [hb]
      · by_cases hlt : i < j
        · have : i < j + 1 := by omega
          simp [hlt, this]
        · have : ¬ i < j + 1 := by omega
          simp [hlt, this]

theorem lowPart_full (c : Reg) : lowPart c 32 = c := by
  apply BitVec.eq_of_getLsbD_eq
  intro i hi
  rw [getLsbD_lowPart c 32 i (by omega) hi]
  simp [hi]

theorem applyUpTo_eq (cols : Nat → Reg) (s : Nat) (c : Reg)
    (hcols : ∀ j, j < 32 → cols j = steps s (unit j)) (j : Nat) (hj : j ≤ 32) :
    applyUpTo cols c j = steps s (lowPart c j) := by
  induction j with
  | zero => simp [applyUpTo, lowPart, steps_zero]
  | succ j ih =>
    simp only [applyUpTo, lowPart, steps_xor]
    rw [ih (by omega)]
    by_cases hb : c.getLsbD j
    · simp [hb, hcols j (by omega)]
    · simp [hb, steps_zero]

/-- A column table of a register map applies that map to every register. -/
theorem applyOp_eq (cols : Nat → Reg) (s : Nat) (c : Reg)
    (hcols : ∀ j, j < 32 → cols j = steps s (unit j)) :
    applyOp cols c = steps s c := by
  unfold applyOp
  rw [applyUpTo_eq cols s c hcols 32 (by omega), lowPart_full]

/-- `zero_extension_operators`: `ZERO_EXTENSION[0][j]` is eight bit steps of
`1 << j`; `ZERO_EXTENSION[k + 1]` applies `ZERO_EXTENSION[k]` to its own
columns. -/
def zeroOp : Nat → Nat → Reg
  | 0, j => steps 8 (unit j)
  | k + 1, j => applyOp (zeroOp k) (zeroOp k j)

/-- `ZERO_EXTENSION[k]` is the register map of `2^k` zero bytes. -/
theorem zeroOp_eq (k j : Nat) (hj : j < 32) : zeroOp k j = steps (8 * 2 ^ k) (unit j) := by
  induction k generalizing j with
  | zero => simp [zeroOp]
  | succ k ih =>
    simp only [zeroOp]
    rw [applyOp_eq (zeroOp k) (8 * 2 ^ k) (zeroOp k j) ih, ih j hj, ← steps_add]
    congr 1
    rw [Nat.pow_succ]
    omega

/-- `extend_over_zero_bytes`: one operator per set bit of `remaining`, the
`k`-th bit selecting `ZERO_EXTENSION[k]`; `fuel` is the bit width. -/
def extend : Nat → Nat → Nat → Reg → Reg
  | 0, _, _, c => c
  | fuel + 1, k, remaining, c =>
    if remaining = 0 then c
    else
      extend fuel (k + 1) (remaining / 2)
        (if remaining % 2 = 1 then applyOp (zeroOp k) c else c)

theorem extend_eq (fuel k remaining : Nat) (c : Reg) (h : remaining < 2 ^ fuel) :
    extend fuel k remaining c = steps (8 * 2 ^ k * remaining) c := by
  induction fuel generalizing k remaining c with
  | zero =>
    have : remaining = 0 := by simp at h; omega
    subst this; simp [extend, steps]
  | succ fuel ih =>
    unfold extend
    by_cases h0 : remaining = 0
    · subst h0; simp [steps]
    · simp only [h0, ↓reduceIte]
      have hhalf : remaining / 2 < 2 ^ fuel := by rw [Nat.pow_succ] at h; omega
      rw [ih (k + 1) (remaining / 2) _ hhalf]
      have hop : applyOp (zeroOp k) c = steps (8 * 2 ^ k) c :=
        applyOp_eq (zeroOp k) (8 * 2 ^ k) c (fun j hj => zeroOp_eq k j hj)
      have hsplit : 8 * 2 ^ k * remaining =
          8 * 2 ^ k * (remaining % 2) + 8 * 2 ^ (k + 1) * (remaining / 2) := by
        have hr := Nat.mod_add_div remaining 2
        rw [Nat.pow_succ]
        conv => lhs; rw [← hr]
        rw [Nat.mul_add]
        congr 1
        ac_rfl
      by_cases hodd : remaining % 2 = 1
      · simp only [hodd, ↓reduceIte, hop]
        rw [hsplit, hodd, steps_add, Nat.mul_one]
      · have heven : remaining % 2 = 0 := by omega
        simp only [hodd, ↓reduceIte]
        rw [hsplit, heven, Nat.mul_zero, Nat.zero_add]

/-- `extend_over_zero_bytes` over a `u32` count is `8 · n` bit steps: the
register after `n` zero bytes. -/
theorem extend_over_zero_bytes_eq (n : Nat) (c : Reg) (h : n < 2 ^ 32) :
    extend 32 0 n c = crcSpec c (List.replicate n 0#8) := by
  rw [extend_eq 32 0 n c h, crcSpec_zeros]

/-! ## The restamp -/

/-- `field_replacement_delta`: `byte_round` over the field's byte
difference from zero, then extended over the trailing bytes. -/
def restampDelta (old new : List Byte) (trailing : Nat) : Reg :=
  extend 32 0 trailing ((List.zipWith (· ^^^ ·) old new).foldl sarwate 0#32)

theorem restampDelta_eq (old new : List Byte) (trailing : Nat) (h : trailing < 2 ^ 32) :
    restampDelta old new trailing = fieldDelta old new trailing := by
  unfold restampDelta fieldDelta
  rw [foldl_sarwate, extend_eq 32 0 trailing _ h]

/-- `restamp_data_frame_page_lsn` (checksum part): the stored checksum XOR
the field's delta. -/
def restamp (stored : Reg) (old new : List Byte) (trailing : Nat) : Reg :=
  stored ^^^ restampDelta old new trailing

/-- On a verified frame the restamp is the reseal: bit-identical to
recomputing the checksum over every covered byte (`refresh_checksum`). -/
theorem restamp_eq_reseal (pre old new post : List Byte) (stored : Reg)
    (hlen : old.length = new.length) (hpost : post.length < 2 ^ 32)
    (hverified : stored = checksumSpec [pre ++ old, post]) :
    restamp stored old new post.length = checksumSpec [pre ++ new, post] := by
  unfold restamp
  rw [restampDelta_eq old new post.length hpost, hverified,
    checksum_field_replacement pre old new post hlen]

/-- The restamp never launders: the restamped frame verifies exactly when
the submitted frame did. -/
theorem restamp_preserves_verification (pre old new post : List Byte) (stored : Reg)
    (hlen : old.length = new.length) (hpost : post.length < 2 ^ 32) :
    (restamp stored old new post.length = checksumSpec [pre ++ new, post]) ↔
      (stored = checksumSpec [pre ++ old, post]) := by
  unfold restamp
  rw [restampDelta_eq old new post.length hpost, checksum_field_replacement pre old new post hlen]
  constructor
  · intro h
    have := congrArg (· ^^^ fieldDelta old new post.length) h
    simpa [BitVec.xor_assoc, BitVec.xor_self, BitVec.xor_zero] using this
  · intro h; rw [h]

/-! ## The whole-artifact checksum of a sealed frame

A frame's stored checksum covers every byte but the checksum field
(`checksumSpec [head, payload]`); a manifest reference carries the checksum
of every byte (`checksumSpec [head ++ stored ++ payload]`). The two differ by
the checksum field's own contribution, carried over the payload as zeros. -/

/-- `sealed_frame_artifact_checksum`: `byte_round` over the 44 header bytes,
then over the four stored bytes, and the field's contribution extended over
the payload, XORed into the stored checksum. -/
def sealedArtifact (head field payload : List Byte) (stored : Reg) : Reg :=
  let headRegister := head.foldl sarwate (~~~0#32)
  stored ^^^ extend 32 0 payload.length (field.foldl sarwate headRegister ^^^ headRegister)

theorem artifact_frame_relation (head field payload : List Byte) :
    checksumSpec [head ++ field ++ payload] =
      checksumSpec [head, payload] ^^^
        steps (8 * payload.length)
          (crcSpec (crcSpec (~~~0#32) head) field ^^^ crcSpec (~~~0#32) head) := by
  unfold checksumSpec
  simp only [List.flatten_cons, List.flatten_nil, List.append_nil, crcSpec_append]
  have hpost := crcSpec_xor (crcSpec (~~~0#32) head)
    (crcSpec (crcSpec (~~~0#32) head) field ^^^ crcSpec (~~~0#32) head) payload
    (List.replicate payload.length 0#8) (by simp)
  rw [zipWith_xor_zeros, crcSpec_zeros] at hpost
  have hx : crcSpec (~~~0#32) head ^^^
      (crcSpec (crcSpec (~~~0#32) head) field ^^^ crcSpec (~~~0#32) head) =
      crcSpec (crcSpec (~~~0#32) head) field := by
    rw [BitVec.xor_comm (crcSpec (crcSpec (~~~0#32) head) field), ← BitVec.xor_assoc,
      BitVec.xor_self, BitVec.zero_xor]
  rw [hx] at hpost
  rw [hpost, not_xor]

/-- The derived checksum is the whole-artifact checksum exactly when the
stored checksum verifies the frame: a reference built from it never vouches
for bytes that fail their own frame check. -/
theorem sealed_artifact_eq_iff_verified (head field payload : List Byte) (stored : Reg)
    (h : payload.length < 2 ^ 32) :
    sealedArtifact head field payload stored = checksumSpec [head ++ field ++ payload] ↔
      stored = checksumSpec [head, payload] := by
  unfold sealedArtifact
  simp only [foldl_sarwate]
  rw [extend_eq 32 0 payload.length _ h, artifact_frame_relation]
  simp only [Nat.pow_zero, Nat.mul_one]
  constructor
  · intro hs
    have := congrArg (· ^^^ steps (8 * payload.length)
      (crcSpec (crcSpec (~~~0#32) head) field ^^^ crcSpec (~~~0#32) head)) hs
    simpa [BitVec.xor_assoc, BitVec.xor_self, BitVec.xor_zero] using this
  · intro hs; rw [hs]

/-- On a sealed frame it is the whole-artifact checksum, bit for bit. -/
theorem sealed_artifact_eq_artifact_checksum (head field payload : List Byte) (stored : Reg)
    (h : payload.length < 2 ^ 32) (hverified : stored = checksumSpec [head, payload]) :
    sealedArtifact head field payload stored = checksumSpec [head ++ field ++ payload] :=
  (sealed_artifact_eq_iff_verified head field payload stored h).mpr hverified

/-! ## Work -/

/-- Byte rounds the restamp runs for an eight-byte field: eight, whatever the
frame length; a reseal runs one round per eight covered bytes. -/
def restampByteRounds (field : List Byte) : Nat := field.length

/-- Operator applications: one per set bit of the trailing count, so at most
32 for any `u32` count. -/
def operatorApplications : Nat → Nat → Nat
  | 0, _ => 0
  | fuel + 1, remaining =>
    if remaining = 0 then 0
    else remaining % 2 + operatorApplications fuel (remaining / 2)

theorem operatorApplications_le (fuel remaining : Nat) :
    operatorApplications fuel remaining ≤ fuel := by
  induction fuel generalizing remaining with
  | zero => simp [operatorApplications]
  | succ fuel ih =>
    unfold operatorApplications
    split
    · omega
    · have := ih (remaining / 2); omega

/-- A 16 KiB page: the trailing count `16384 - 48` has nine set bits, so the
restamp applies nine 32-column operators where a reseal reads 16380 bytes. -/
theorem page_restamp_work :
    operatorApplications 32 (16384 - 48) = 9 ∧ (16384 - 4) / 8 = 2047 := by
  decide

end Crc32cFieldRestamp
