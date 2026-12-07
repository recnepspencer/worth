-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/managed_mutation/wal_first/successor_frames.rs:69-98 sha256:a13456c2670f9a408712707ec8c7b45467277598a27dbedd3fc5ca51db50fad5
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/managed_mutation/wal_first/successor_frames.rs:100-130 sha256:a34d950e46fa7735cde28c37c96e1d4d3d4fc3e470c2f0c5e3ec40760f77f1c7
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/managed_mutation/wal_first/successor_frames.rs:132-156 sha256:db6cbc52a24a9d46fdded32fa6ebdac671adadc09c20618e74bc370a57260c91
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/managed_mutation/wal_first/successor_frames.rs:158-191 sha256:33f64694ded820f8c3cb344cb55442c019b4c0dcee24b4157511e457d2a5ae76
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/managed_mutation/wal_first/successor_frames.rs:193-219 sha256:59d5f66d77636b2f8ec4168aff1e2e60c421d8de834351b71bcb753fed616cbf
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/managed_mutation/wal_first/successor_frames.rs:221-253 sha256:9852d6ed5ada199493da9f5632afea9331b85f45c007b6d513eb149c8cb00415
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/managed_mutation/wal_first/successor_frames.rs:255-275 sha256:635cfdfad5232c0b130b540da9f85d3371c14e23ca6f121b2c45081e4366d8d4
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/managed_mutation/wal_first/successor_frames.rs:277-298 sha256:8f4089a866e18748492750d0e006630960243e24270b67b0b320dd40eb621431
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/managed_mutation/wal_first.rs:67-107 sha256:1054c33a334a2ea6a507891ba354b7621d61bc60bcc4b9746e4a7a94487b278d
/-
WAL-first admission charges each commit's successor root at most the dirty
frames the copy-on-write planner can stage for it, so a commit admitted
WAL-first never exceeds the dirty-frame ceiling, while a batch appended past
the routing tree's last key is charged one shared rightmost path instead of
two blocks per record per level.

Mirrors (worth-store `physical_runtime/record_serving/publication/director/managed_mutation/`)
  wal_first/successor_frames.rs
    `bound`                                 -> `successorFrames`, `bound_covers_successor`,
                                               `capacity_change_never_admitted`
    `routing_frames`, `membership_frames`,
    `space_frames`                          -> `Keys`, `LiveTree`, `canonicalTreeFrames` arguments
    `canonical_tree_frames`                 -> `canonicalTreeFrames`, `charge_covers_staged`
    `path_rewrite`, `PathRewrite::frames`   -> `pathLoop`, `pathRewrite`, `PathRewrite.frames`
    `rewrite_keeps_canonical_height`        -> `keepsCanonicalHeight`, `keeps_canonical_sound`
    `levels_above`, `packed_frames`,
    `packed_levels`                         -> `levelsAbove`, `packedFrames`, `packedLevels`
  wal_first.rs `wal_first_planned_admission` charges the unread-root bound,
    and only when it does not fit and charged the routing repack, rereads
    with the routing root's fan-out      -> `RoutingRootFanout` maps to `LiveTree.rootEntries`;
                                               `charge_covers_staged` holds for any root width
                                               at most `rootEntries`
  manifest_routing/planner.rs, free_space_routing/successor.rs (the planner)
                                            -> `RewriteAdmitted`, `SuccessorHeights`, `staged`
  worth-store-physical-format `required_tree_level`
                                            -> `requiredLevel`
-/
import Std

namespace SuccessorFrameBound

/-! ## Arithmetic: `u64::div_ceil` for a nonzero capacity -/

def ceilDiv (a c : Nat) : Nat := (a + c - 1) / c

theorem ceilDiv_le_iff {a c x : Nat} (hc : 0 < c) : ceilDiv a c ≤ x ↔ a ≤ x * c := by
  unfold ceilDiv
  have key : (a + c - 1) / c < x + 1 ↔ a + c - 1 < (x + 1) * c := Nat.div_lt_iff_lt_mul hc
  have expand : (x + 1) * c = x * c + c := Nat.succ_mul x c
  rw [expand] at key
  constructor
  · intro h
    have := key.mp (by omega)
    omega
  · intro h
    have := key.mpr (by omega)
    omega

theorem le_ceilDiv_mul (a : Nat) {c : Nat} (hc : 0 < c) : a ≤ ceilDiv a c * c :=
  (ceilDiv_le_iff hc).mp (Nat.le_refl _)

theorem ceilDiv_mono {a b c : Nat} (h : a ≤ b) : ceilDiv a c ≤ ceilDiv b c :=
  Nat.div_le_div_right (by omega)

theorem ceilDiv_zero (c : Nat) : ceilDiv 0 c = 0 := by
  unfold ceilDiv
  rcases Nat.eq_zero_or_pos c with h | h
  · simp [h]
  · exact Nat.div_eq_of_lt (by omega)

/-- Keys past a block's own entries add whole blocks. -/
theorem ceilDiv_add_le {a b c : Nat} (hc : 0 < c) : ceilDiv (a + b) c ≤ a + ceilDiv b c := by
  apply (ceilDiv_le_iff hc).mpr
  have hb := le_ceilDiv_mul b hc
  have ha : a ≤ a * c := Nat.le_mul_of_pos_right a hc
  rw [Nat.add_mul]
  omega

/-- A block of at most `capacity` entries gains at most one block per
    `capacity` entries added. -/
theorem ceilDiv_block {w x c : Nat} (hc : 0 < c) (hw : w ≤ c) :
    ceilDiv (w + x) c ≤ 1 + ceilDiv x c := by
  apply (ceilDiv_le_iff hc).mpr
  have hx := le_ceilDiv_mul x hc
  rw [Nat.add_mul, Nat.one_mul]
  omega

theorem ceilDiv_le_one {a c : Nat} (hc : 0 < c) (h : a ≤ c) : ceilDiv a c ≤ 1 :=
  (ceilDiv_le_iff hc).mpr (by omega)

theorem ceilDiv_lt {b c : Nat} (hc : 2 ≤ c) (hb : 2 ≤ b) : ceilDiv b c < b := by
  have h := (ceilDiv_le_iff (c := c) (x := b - 1) (a := b) (by omega)).mpr (by
    have : b ≤ (b - 1) * 2 := by omega
    exact Nat.le_trans this (Nat.mul_le_mul_left _ hc))
  omega

/-! ## Mirrors of `levels_above`, `packed_levels`, `required_tree_level`

The Rust loops run while more than one block remains; with `capacity ≥ 2`
each pass at least halves the count, so `blocks` passes always suffice and
the fuel never runs out (`capacity < 2` is refused before any tree). -/

def levelsAboveF : Nat → Nat → Nat → Nat
  | 0, _, _ => 0
  | fuel + 1, blocks, c => if blocks ≤ 1 then 0 else 1 + levelsAboveF fuel (ceilDiv blocks c) c

/-- `levels_above`: branch levels a packed tree adds above `blocks` blocks. -/
def levelsAbove (blocks c : Nat) : Nat := levelsAboveF blocks blocks c

def packedLevelsF : Nat → Nat → Nat → Nat
  | 0, level, _ => level
  | fuel + 1, level, c => if level ≤ 1 then level else level + packedLevelsF fuel (ceilDiv level c) c

/-- `packed_levels`: blocks of a packed tree whose lowest level has `level` blocks. -/
def packedLevels (level c : Nat) : Nat := packedLevelsF level level c

/-- `packed_frames`. -/
def packedFrames (entries c : Nat) : Nat := packedLevels (ceilDiv entries c) c

/-- `required_tree_level`: the canonical height of `entries` entries. -/
def requiredLevel (entries c : Nat) : Option Nat :=
  if entries = 0 ∨ c < 2 then none else some (levelsAbove (ceilDiv entries c) c)

theorem one_le_ceilDiv {n c : Nat} (hc : 0 < c) (hn : 1 ≤ n) : 1 ≤ ceilDiv n c := by
  have := le_ceilDiv_mul n hc
  rcases Nat.eq_zero_or_pos (ceilDiv n c) with h0 | h0
  · rw [h0, Nat.zero_mul] at this; omega
  · exact h0

theorem levelsAboveF_le_iff {c : Nat} (hc : 2 ≤ c) :
    ∀ (k fuel b : Nat), 1 ≤ b → b ≤ fuel → (levelsAboveF fuel b c ≤ k ↔ b ≤ c ^ k) := by
  intro k
  induction k with
  | zero =>
    intro fuel b hb hf
    cases fuel with
    | zero => omega
    | succ fuel =>
      simp only [levelsAboveF]
      split
      · simp; omega
      · simp; omega
  | succ k ih =>
    intro fuel b hb hf
    cases fuel with
    | zero => omega
    | succ fuel =>
      simp only [levelsAboveF]
      have hpow : 1 ≤ c ^ (k + 1) := Nat.one_le_pow _ _ (by omega)
      split
      · constructor <;> intro <;> omega
      · rename_i h
        have hlt := ceilDiv_lt (c := c) (b := b) hc (by omega)
        have step := ih fuel (ceilDiv b c) (one_le_ceilDiv (by omega) hb) (by omega)
        rw [Nat.pow_succ]
        constructor
        · intro hl
          exact (ceilDiv_le_iff (by omega)).mp (step.mp (by omega))
        · intro hl
          have := step.mpr ((ceilDiv_le_iff (by omega)).mpr hl)
          omega

theorem levelsAbove_le_iff {c k b : Nat} (hc : 2 ≤ c) (hb : 1 ≤ b) :
    levelsAbove b c ≤ k ↔ b ≤ c ^ k :=
  levelsAboveF_le_iff hc k b b hb (Nat.le_refl _)

theorem levelsAbove_mono {c : Nat} (hc : 2 ≤ c) {a b : Nat} (h : a ≤ b) :
    levelsAbove a c ≤ levelsAbove b c := by
  rcases Nat.eq_zero_or_pos a with ha | ha
  · subst ha; simp [levelsAbove, levelsAboveF]
  · have own := (levelsAbove_le_iff (k := levelsAbove b c) hc (by omega : 1 ≤ b)).mp
      (Nat.le_refl _)
    exact (levelsAbove_le_iff hc ha).mpr (Nat.le_trans h own)

theorem levelsAbove_of_le_one {b c : Nat} (h : b ≤ 1) : levelsAbove b c = 0 := by
  unfold levelsAbove
  cases b with
  | zero => rfl
  | succ b => simp only [levelsAboveF]; simp [h]

theorem packedLevelsF_fuel {c : Nat} (hc : 2 ≤ c) :
    ∀ (n m level : Nat), level ≤ n → level ≤ m →
      packedLevelsF n level c = packedLevelsF m level c := by
  intro n
  induction n with
  | zero =>
    intro m level hn hm
    have : level = 0 := by omega
    subst this
    cases m <;> simp [packedLevelsF]
  | succ n ih =>
    intro m level hn hm
    cases m with
    | zero =>
      have : level = 0 := by omega
      subst this; simp [packedLevelsF]
    | succ m =>
      simp only [packedLevelsF]
      split
      · rfl
      · have hlt := ceilDiv_lt (c := c) (b := level) hc (by omega)
        rw [ih m (ceilDiv level c) (by omega) (by omega)]

theorem packedLevelsF_mono {c : Nat} (hc : 2 ≤ c) :
    ∀ (n a b : Nat), a ≤ b → b ≤ n → packedLevelsF n a c ≤ packedLevelsF n b c := by
  intro n
  induction n with
  | zero => intro a b hab hb; simp [packedLevelsF]; omega
  | succ n ih =>
    intro a b hab hb
    simp only [packedLevelsF]
    split
    · split
      · omega
      · omega
    · rename_i ha
      split
      · omega
      · have hlt := ceilDiv_lt (c := c) (b := b) hc (by omega)
        have := ih (ceilDiv a c) (ceilDiv b c) (ceilDiv_mono hab) (by omega)
        omega

theorem packedLevels_mono {c a b : Nat} (hc : 2 ≤ c) (h : a ≤ b) :
    packedLevels a c ≤ packedLevels b c := by
  unfold packedLevels
  rw [packedLevelsF_fuel hc a b a (Nat.le_refl _) h]
  exact packedLevelsF_mono hc b a b h (Nat.le_refl _)

theorem packedFrames_mono {c a b : Nat} (hc : 2 ≤ c) (h : a ≤ b) :
    packedFrames a c ≤ packedFrames b c :=
  packedLevels_mono hc (ceilDiv_mono h)

/-- A capacity-`c` tree of height `h` holds at most `c ^ (h + 1)` entries, so
    its canonical height is at most `h`. -/
theorem requiredLevel_le_of_fits {c n h : Nat} (hc : 2 ≤ c) (hn : 1 ≤ n)
    (fits : n ≤ c ^ (h + 1)) : ∃ r, requiredLevel n c = some r ∧ r ≤ h := by
  refine ⟨levelsAbove (ceilDiv n c) c, ?_, ?_⟩
  · simp only [requiredLevel]; simp; omega
  · apply (levelsAbove_le_iff hc (one_le_ceilDiv (by omega) hn)).mpr
    apply (ceilDiv_le_iff (by omega)).mpr
    rw [← Nat.pow_succ]; exact fits

theorem requiredLevel_mono {c a b ra rb : Nat} (hc : 2 ≤ c) (h : a ≤ b)
    (ha : requiredLevel a c = some ra) (hb : requiredLevel b c = some rb) : ra ≤ rb := by
  simp only [requiredLevel] at ha hb
  split at ha
  · cases ha
  · split at hb
    · cases hb
    · cases ha; cases hb
      exact levelsAbove_mono hc (ceilDiv_mono h)

theorem requiredLevel_pos {c n r : Nat} (h : requiredLevel n c = some r) : 1 ≤ n := by
  simp only [requiredLevel] at h
  split at h
  · cases h
  · omega

/-! ## Mirror of `path_rewrite`, `PathRewrite::frames` -/

structure Keys where
  anywhere : Nat
  pastLast : Nat

def touched (k : Keys) : Nat := k.anywhere + (if 0 < k.pastLast then 1 else 0)

/-- The `for _ in 0..level` loop: blocks below the root and the tail that
    reaches the root. -/
def pathLoop (c touched anywhere : Nat) : Nat → Nat → Nat × Nat
  | 0, tail => (0, tail)
  | levels + 1, tail =>
    let next := ceilDiv tail c
    let rest := pathLoop c touched anywhere levels next
    (touched + anywhere + next + rest.1, rest.2)

structure PathRewrite where
  belowRoot : Nat
  rootEntries : Nat

def pathRewrite (level c : Nat) (k : Keys) (rootEntries : Nat) : PathRewrite :=
  let loop := pathLoop c (touched k) k.anywhere level k.pastLast
  { belowRoot := loop.1, rootEntries := rootEntries + k.anywhere + loop.2 }

def PathRewrite.frames (p : PathRewrite) (c : Nat) : Nat :=
  p.belowRoot + packedLevels (ceilDiv p.rootEntries c) c

/-! ## Mirror of `rewrite_keeps_canonical_height`, `canonical_tree_frames` -/

def keepsCanonicalHeight (p : PathRewrite) (level c least : Nat) : Bool :=
  if p.rootEntries ≤ c then true
  else requiredLevel least c == some (level + levelsAbove (ceilDiv p.rootEntries c) c)

structure LiveTree where
  level : Nat
  entries : Nat
  rootEntries : Nat

def canonicalTreeFrames (t : LiveTree) (c : Nat) (k : Keys) (inserts : Nat)
    (mayShrink : Bool) : Nat × Bool :=
  let path := pathRewrite t.level c k t.rootEntries
  let incremental := path.frames c
  let canonical := t.level == 0 ||
    (!mayShrink && keepsCanonicalHeight path t.level c (t.entries + k.pastLast))
  if canonical then (incremental, false)
  else (max incremental (packedFrames (t.entries + inserts) c), true)

/-! ## The planner's level writes

A rewritten block holds `width ≤ capacity` entries before the update and
receives `mid` entries from keys (or extra child blocks from keys) that may
land anywhere and `tail` from the shared rightmost path; it is chunked into
`ceilDiv (width + mid + tail) capacity` blocks. -/

structure Block where
  width : Nat
  mid : Nat
  tail : Nat

def Block.out (c : Nat) (b : Block) : Nat := ceilDiv (b.width + b.mid + b.tail) c

def written (c : Nat) : List Block → Nat
  | [] => 0
  | b :: rest => b.out c + written c rest

def mids : List Block → Nat
  | [] => 0
  | b :: rest => b.mid + mids rest

def tails : List Block → Nat
  | [] => 0
  | b :: rest => b.tail + tails rest

def tailBlocks : List Block → Nat
  | [] => 0
  | b :: rest => (if b.tail = 0 then 0 else 1) + tailBlocks rest

theorem tails_zero : ∀ l : List Block, tailBlocks l = 0 → tails l = 0
  | [], _ => rfl
  | b :: rest, h => by
    simp only [tailBlocks] at h
    split at h
    · simp only [tails]; rename_i hb; rw [hb, tails_zero rest (by omega)]
    · omega

/-- Each block's extra blocks split into one per mid entry and the tail's
    `capacity`-sized share: what the level above receives. -/
theorem extras_split {c : Nat} (hc : 0 < c) (b : Block) (hw : b.width ≤ c) :
    b.out c ≤ 1 + b.mid + ceilDiv b.tail c := by
  unfold Block.out
  have h1 := ceilDiv_block (x := b.mid + b.tail) hc hw
  have h2 := ceilDiv_add_le (a := b.mid) (b := b.tail) hc
  rw [Nat.add_assoc]
  omega

theorem level_written {c : Nat} (hc : 0 < c) :
    ∀ l : List Block, (∀ b ∈ l, b.width ≤ c) → tailBlocks l ≤ 1 →
      written c l ≤ l.length + mids l + ceilDiv (tails l) c
  | [], _, _ => by simp [written, mids, tails, ceilDiv_zero]
  | b :: rest, hw, hone => by
    have hb := extras_split hc b (hw b (by simp))
    have hrw : ∀ x ∈ rest, x.width ≤ c := fun x hx => hw x (by simp [hx])
    simp only [tailBlocks] at hone
    simp only [written, mids, tails, List.length_cons]
    by_cases ht : b.tail = 0
    · have ih := level_written hc rest hrw (by simp [ht] at hone; omega)
      rw [ht, ceilDiv_zero] at hb
      rw [ht, Nat.zero_add]
      omega
    · simp [ht] at hone
      have hz := tails_zero rest (by omega)
      have ih := level_written hc rest hrw (by omega)
      rw [hz, ceilDiv_zero] at ih
      rw [hz]
      simp only [Nat.add_zero]
      omega

/-- The levels below the root, leaves first. Every level holds at most one
    block per key that may land anywhere plus the rightmost path's block, at
    most `anywhere` mid entries in all, and only the rightmost path receives
    the tail, which shrinks by `capacity` per level (`extras_split`). -/
def LevelsAdmitted (c touched anywhere : Nat) : Nat → List (List Block) → Prop
  | _, [] => True
  | tailIn, level :: above =>
    (∀ b ∈ level, b.width ≤ c) ∧ tailBlocks level ≤ 1 ∧ level.length ≤ touched ∧
    mids level ≤ anywhere ∧ tails level ≤ tailIn ∧
    LevelsAdmitted c touched anywhere (ceilDiv tailIn c) above

def writtenLevels (c : Nat) : List (List Block) → Nat
  | [] => 0
  | level :: above => written c level + writtenLevels c above

theorem levels_written {c touched anywhere : Nat} (hc : 0 < c) :
    ∀ (levels : List (List Block)) (tailIn : Nat),
      LevelsAdmitted c touched anywhere tailIn levels →
        writtenLevels c levels ≤ (pathLoop c touched anywhere levels.length tailIn).1
  | [], _, _ => by simp [writtenLevels, pathLoop]
  | level :: above, tailIn, ⟨hw, hone, hlen, hmid, htail, hrest⟩ => by
    have hl := level_written hc level hw hone
    have ht := ceilDiv_mono (c := c) htail
    have ih := levels_written hc above (ceilDiv tailIn c) hrest
    simp only [writtenLevels, List.length_cons, pathLoop]
    omega

/-- The tail that reaches the root after `levels` levels. -/
def tailAt (c : Nat) : Nat → Nat → Nat
  | 0, tail => tail
  | levels + 1, tail => tailAt c levels (ceilDiv tail c)

theorem pathLoop_tail (c touched anywhere : Nat) :
    ∀ levels tail, (pathLoop c touched anywhere levels tail).2 = tailAt c levels tail
  | 0, _ => rfl
  | levels + 1, tail => by
    simp only [pathLoop, tailAt]
    exact pathLoop_tail c touched anywhere levels (ceilDiv tail c)


/-! ## Soundness of the incremental charge -/

/-- The root level: the root block holds `width` entries before the update
    and receives the mid entries and the tail that reached it; the planner
    chunks it into blocks and packs branch levels above them. -/
structure RootRewrite where
  width : Nat
  mid : Nat
  tail : Nat

def RootRewrite.entries (r : RootRewrite) : Nat := r.width + r.mid + r.tail

def RootRewrite.frames (r : RootRewrite) (c : Nat) : Nat := packedLevels (ceilDiv r.entries c) c

/-- The planner's incremental writes: `levels` below the root, leaves first,
    then the root level and the packed branches above it. -/
def incrementalWrites (c : Nat) (levels : List (List Block)) (root : RootRewrite) : Nat :=
  writtenLevels c levels + root.frames c

/-- What the planner's rewrite of a live tree satisfies (module comment of
    `successor_frames.rs`): the levels are admitted for the routed keys, and
    the root block holds at most `rootEntries` entries before the update and
    receives at most the mid entries and the tail that reached it. -/
structure RewriteAdmitted (c : Nat) (t : LiveTree) (k : Keys)
    (levels : List (List Block)) (root : RootRewrite) : Prop where
  height : levels.length = t.level
  levels_admitted : LevelsAdmitted c (touched k) k.anywhere k.pastLast levels
  root_width : root.width ≤ t.rootEntries
  root_mid : root.mid ≤ k.anywhere
  root_tail : root.tail ≤ tailAt c t.level k.pastLast

theorem incremental_covered {c : Nat} (hc : 2 ≤ c) {t : LiveTree} {k : Keys}
    {levels : List (List Block)} {root : RootRewrite} (h : RewriteAdmitted c t k levels root) :
    incrementalWrites c levels root ≤ (pathRewrite t.level c k t.rootEntries).frames c ∧
      root.entries ≤ (pathRewrite t.level c k t.rootEntries).rootEntries := by
  have below := levels_written (by omega) levels k.pastLast h.levels_admitted
  rw [h.height] at below
  have tail := pathLoop_tail c (touched k) k.anywhere t.level k.pastLast
  have entries : root.entries ≤ (pathRewrite t.level c k t.rootEntries).rootEntries := by
    simp only [pathRewrite, RootRewrite.entries]
    rw [tail]
    have := h.root_width; have := h.root_mid; have := h.root_tail
    omega
  refine ⟨?_, entries⟩
  simp only [incrementalWrites, RootRewrite.frames, PathRewrite.frames]
  have := packedLevels_mono hc (ceilDiv_mono (c := c) entries)
  simp only [pathRewrite] at this below ⊢
  omega

/-- `rewrite_keeps_canonical_height` is sound: when it holds, the incremental
    successor (height `level` plus the packed levels above its root level)
    is at the canonical height of its entry count, so the planner keeps it. -/
theorem keeps_canonical_sound {c : Nat} (hc : 2 ≤ c) {p : PathRewrite}
    {level before past after rootActual height : Nat}
    (canonical_before : requiredLevel before c = some level)
    (grows : before + past ≤ after)
    (root_within : rootActual ≤ p.rootEntries)
    (top : height = level + levelsAbove (ceilDiv rootActual c) c)
    (fits : after ≤ c ^ (height + 1))
    (keeps : keepsCanonicalHeight p level c (before + past) = true) :
    requiredLevel after c = some height := by
  have hb := requiredLevel_pos canonical_before
  obtain ⟨r, hr, hle⟩ := requiredLevel_le_of_fits hc (by omega) fits
  rw [hr]
  congr 1
  unfold keepsCanonicalHeight at keeps
  split at keeps
  · rename_i hroot
    have one := ceilDiv_le_one (c := c) (by omega) (Nat.le_trans root_within hroot)
    rw [levelsAbove_of_le_one one] at top
    have := requiredLevel_mono hc (by omega : before ≤ after) canonical_before hr
    omega
  · have hl : requiredLevel (before + past) c =
        some (level + levelsAbove (ceilDiv p.rootEntries c) c) := by
      simpa using keeps
    have least := requiredLevel_mono hc grows hl hr
    have reach := levelsAbove_mono hc (ceilDiv_mono (c := c) root_within)
    omega

/-- The planner's successor heights and entry counts (`plan` of
    `manifest_routing/planner.rs` and `free_space_routing/successor.rs`). -/
structure SuccessorHeights (c : Nat) (t : LiveTree) (k : Keys) (inserts : Nat)
    (mayShrink : Bool) (root : RootRewrite) (after height : Nat) : Prop where
  /-- The live tree is at its canonical height (root manifest admission). -/
  canonical_before : requiredLevel t.entries c = some t.level
  /-- Root-level blocks, then packed branches above them. -/
  top : height = t.level + levelsAbove (ceilDiv root.entries c) c
  /-- Every block holds at most `capacity` entries. -/
  fits : after ≤ c ^ (height + 1)
  /-- Without drops nothing leaves, and keys past the last are new. -/
  grows : mayShrink = false → t.entries + k.pastLast ≤ after
  /-- A leaf root is rewritten as packed leaves under packed branches. -/
  leaf_packed : t.level = 0 → requiredLevel after c = some height
  /-- A repack writes at most the entries the update can leave. -/
  repack_size : after ≤ t.entries + inserts

/-- What the planner stages: its incremental blocks when they are at the
    canonical height, otherwise the canonical repack. -/
def staged (c : Nat) (levels : List (List Block)) (root : RootRewrite) (after height : Nat) :
    Nat :=
  if requiredLevel after c = some height then incrementalWrites c levels root
  else packedFrames after c

/-- Main theorem: `canonical_tree_frames` covers every frame the planner
    stages for a nonempty successor, incremental or repacked, and charges
    the repack whenever the planner repacks. -/
theorem charge_covers_staged {c : Nat} (hc : 2 ≤ c) {t : LiveTree} {k : Keys}
    {inserts : Nat} {mayShrink : Bool} {levels : List (List Block)} {root : RootRewrite}
    {after height : Nat}
    (rewrite : RewriteAdmitted c t k levels root)
    (heights : SuccessorHeights c t k inserts mayShrink root after height) :
    staged c levels root after height ≤ (canonicalTreeFrames t c k inserts mayShrink).1 ∧
      (requiredLevel after c ≠ some height →
        (canonicalTreeFrames t c k inserts mayShrink).2 = true) := by
  obtain ⟨incremental, root_within⟩ := incremental_covered hc rewrite
  simp only [canonicalTreeFrames]
  split
  · rename_i canonical
    have kept : requiredLevel after c = some height := by
      simp only [Bool.or_eq_true, beq_iff_eq, Bool.and_eq_true, Bool.not_eq_eq_eq_not,
        Bool.not_true] at canonical
      rcases canonical with leaf | ⟨noShrink, keeps⟩
      · exact heights.leaf_packed leaf
      · exact keeps_canonical_sound hc heights.canonical_before (heights.grows noShrink)
          root_within heights.top heights.fits keeps
    simp only [staged, kept, ite_true]
    exact ⟨incremental, fun h => absurd rfl h⟩
  · refine ⟨?_, fun _ => rfl⟩
    simp only [staged]
    split
    · exact Nat.le_trans incremental (Nat.le_max_left _ _)
    · exact Nat.le_trans (packedFrames_mono hc heights.repack_size) (Nat.le_max_right _ _)

/-- An empty successor publishes no root and stages only incremental blocks. -/
theorem empty_successor_covered {c : Nat} (hc : 2 ≤ c) {t : LiveTree} {k : Keys}
    {inserts : Nat} {mayShrink : Bool} {levels : List (List Block)} {root : RootRewrite}
    (rewrite : RewriteAdmitted c t k levels root) :
    incrementalWrites c levels root ≤ (canonicalTreeFrames t c k inserts mayShrink).1 := by
  have := (incremental_covered hc rewrite).1
  simp only [canonicalTreeFrames]
  split
  · exact this
  · exact Nat.le_trans this (Nat.le_max_left _ _)

/-! ## The whole successor (`bound`)

The root manifest and free-space header are always staged, then the payload
manifests and the three trees. A capacity change charges `u64::MAX`, which no
headroom admits: it never commits WAL-first. -/

def successorFrames (capacityKept : Bool) (payloadManifests routing membership space : Nat) :
    Option Nat :=
  if capacityKept then some (2 + payloadManifests + routing + membership + space) else none

theorem bound_covers_successor {payload routing membership space
    stagedRouting stagedMembership stagedSpace : Nat}
    (hr : stagedRouting ≤ routing) (hm : stagedMembership ≤ membership)
    (hs : stagedSpace ≤ space) :
    successorFrames true payload routing membership space =
        some (2 + payload + routing + membership + space) ∧
      2 + payload + stagedRouting + stagedMembership + stagedSpace ≤
        2 + payload + routing + membership + space := by
  exact ⟨rfl, by omega⟩

theorem capacity_change_never_admitted (payload routing membership space : Nat) :
    successorFrames false payload routing membership space = none := rfl

/-! ## Vectors: the Rust unit tests -/

theorem vector_deep_split :
    (pathRewrite 12 64 ⟨1, 0⟩ 64).frames 64 = 2 * 12 + 3 ∧
      (pathRewrite 12 64 ⟨0, 0⟩ 64).frames 64 = 1 := by decide

theorem vector_compaction_batch :
    (pathRewrite 2 64 ⟨20, 667⟩ 64).belowRoot = (21 + 20 + 11) + (21 + 20 + 1) ∧
      (pathRewrite 2 64 ⟨20, 667⟩ 64).frames 64 = 94 + 3 := by decide

theorem vector_overflow_charged :
    canonicalTreeFrames ⟨1, 10, 4⟩ 4 ⟨0, 3⟩ 3 false = (packedFrames 13 4, true) ∧
      (canonicalTreeFrames ⟨1, 10, 3⟩ 4 ⟨0, 3⟩ 3 false).2 = false := by decide

theorem vector_forced_height :
    (canonicalTreeFrames ⟨1, 16, 4⟩ 4 ⟨0, 1⟩ 1 false).2 = false := by decide

theorem vector_drops_charged :
    (canonicalTreeFrames ⟨1, 10, 1⟩ 4 ⟨1, 0⟩ 0 true).2 = true ∧
      (canonicalTreeFrames ⟨0, 3, 3⟩ 4 ⟨1, 0⟩ 0 true).2 = false := by decide

/-! ## Mutants

Each mutant is one plausible edit of `successor_frames.rs`. A concrete
rewrite admitted by `RewriteAdmitted` and `SuccessorHeights` stages more
frames than the mutant charges, while production covers it. -/

/-- A routing tree of 4,000 records in 64 leaves under a full root at
    capacity 64; one record appended past its last key splits the full
    rightmost leaf, overflows the root, and 4,001 records still fit height 1:
    the planner repacks 64 blocks. -/
def overflowLevels : List (List Block) := [[⟨64, 0, 1⟩]]
def overflowRoot : RootRewrite := ⟨64, 0, 1⟩
def overflowTree : LiveTree := ⟨1, 4000, 64⟩
def overflowKeys : Keys := ⟨0, 1⟩

theorem overflow_admitted :
    RewriteAdmitted 64 overflowTree overflowKeys overflowLevels overflowRoot ∧
      SuccessorHeights 64 overflowTree overflowKeys 1 false overflowRoot 4001 2 := by
  refine ⟨⟨by decide, ?_, by decide, by decide, by decide⟩, ⟨by decide, by decide, by decide,
    fun _ => by decide, fun h => by simp [overflowTree] at h, by decide⟩⟩
  simp only [LevelsAdmitted, overflowLevels, overflowKeys, touched]
  decide

theorem overflow_staged : staged 64 overflowLevels overflowRoot 4001 2 = 64 := by decide

theorem prod_covers_overflow :
    staged 64 overflowLevels overflowRoot 4001 2 ≤
      (canonicalTreeFrames overflowTree 64 overflowKeys 1 false).1 := by decide

/-- Charging an unread root as empty misses the root overflow. -/
theorem mutant_unread_root_as_empty :
    (canonicalTreeFrames ⟨1, 4000, 0⟩ 64 overflowKeys 1 false).1 <
      staged 64 overflowLevels overflowRoot 4001 2 := by decide

/-- Never charging the repack (master's incremental term alone). -/
def noRepack (t : LiveTree) (c : Nat) (k : Keys) : Nat :=
  (pathRewrite t.level c k t.rootEntries).frames c

theorem mutant_no_repack_charge :
    noRepack overflowTree 64 overflowKeys < staged 64 overflowLevels overflowRoot 4001 2 := by
  decide

/-- Accepting a forced height when the rewrite's highest height is merely
    at least the least canonical one. -/
def keepsAtLeast (p : PathRewrite) (level c least : Nat) : Bool :=
  if p.rootEntries ≤ c then true
  else match requiredLevel least c with
    | some r => decide (r ≤ level + levelsAbove (ceilDiv p.rootEntries c) c)
    | none => false

theorem mutant_forced_at_most :
    keepsAtLeast (pathRewrite 1 64 overflowKeys 64) 1 64 4001 = true ∧
      noRepack overflowTree 64 overflowKeys < staged 64 overflowLevels overflowRoot 4001 2 := by
  decide

/-- Charging the keys past the last key as one unsplit path. -/
def tailFreeLoop (c touched anywhere : Nat) : Nat → Nat
  | 0 => 0
  | levels + 1 => touched + anywhere + tailFreeLoop c touched anywhere levels

theorem mutant_tail_unsplit :
    tailFreeLoop 64 1 0 2 < writtenLevels 64 [[⟨64, 0, 667⟩], [⟨64, 0, 11⟩]] ∧
      writtenLevels 64 [[⟨64, 0, 667⟩], [⟨64, 0, 11⟩]] ≤
        (pathRewrite 2 64 ⟨0, 667⟩ 64).belowRoot := by decide

/-- Master's `tree_frames` charged nothing when no key reached the tree, but
    the planner rewrites the root block anyway. -/
theorem mutant_untouched_root :
    0 < (RootRewrite.frames ⟨3, 0, 0⟩ 4) ∧
      RootRewrite.frames ⟨3, 0, 0⟩ 4 ≤ (pathRewrite 1 4 ⟨0, 0⟩ 4).frames 4 := by decide

/-- Ignoring drops: one record dropped from 4,097 under a root of two
    children leaves 4,096, canonical at height 1, while the rewrite keeps
    height 2; the planner repacks 65 blocks. -/
def shrinkLevels : List (List Block) := [[⟨64, 0, 0⟩], [⟨64, 0, 0⟩]]
def shrinkRoot : RootRewrite := ⟨2, 0, 0⟩

theorem shrink_admitted :
    RewriteAdmitted 64 ⟨2, 4097, 2⟩ ⟨1, 0⟩ shrinkLevels shrinkRoot ∧
      SuccessorHeights 64 ⟨2, 4097, 2⟩ ⟨1, 0⟩ 0 true shrinkRoot 4096 2 := by
  refine ⟨⟨by decide, ?_, by decide, by decide, by decide⟩, ⟨by decide, by decide, by decide,
    fun h => by simp at h, fun h => by simp at h, by decide⟩⟩
  simp only [LevelsAdmitted, shrinkLevels, touched]
  decide

theorem mutant_drops_ignored :
    (canonicalTreeFrames ⟨2, 4097, 2⟩ 64 ⟨1, 0⟩ 0 false).1 <
        staged 64 shrinkLevels shrinkRoot 4096 2 ∧
      staged 64 shrinkLevels shrinkRoot 4096 2 ≤
        (canonicalTreeFrames ⟨2, 4097, 2⟩ 64 ⟨1, 0⟩ 0 true).1 := by decide

end SuccessorFrameBound
