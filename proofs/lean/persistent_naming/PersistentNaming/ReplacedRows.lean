-- Production Rust this model mirrors (`python3 specs/proof_mirror_check.py`):
-- proof-mirror: crates/worth-relational-lineage/src/lineage/groups/group_table.rs:129-210 sha256:05afd46fb1c3cfbf72743742b33be84ce7bf43376c355abf7a92d821c5a587af
-- proof-mirror: crates/worth-relational-lineage/src/lineage/groups/group_table.rs:229-248 sha256:7348de4b9d3629acb1773198fe5cb6e0478b12085d0c9d28fb168bd2f9807cba
-- proof-mirror: crates/worth-relational-lineage/src/lineage/groups/group_table_capture.rs:22-82 sha256:21242633a91d42805b8ad80d3a3819338f428c58c4d76c42603d28579d084dcb

/-!
# Group rows across historical forks

A row has a current value and a newest-first replacement log. Each range
`(after, through]` masks one abandoned suffix. A fork anchors its search at
the current value's write or the last deletion, then reads the earliest
replacement within that range. A birth has no replaced prior.

Lists model ordered seeks and commits are naturals. The model has no cold
pages: checkpointing removes hidden replacements and materializes the read.
-/
namespace PersistentNaming.ReplacedRows

variable {α : Type}
abbrev Written (α : Type) := Nat × α
abbrev Range := Nat × Nat

structure Row (α : Type) where
  current : Option (Written α)
  replaced : List (Nat × Written α)

def Range.hides (r : Range) (c : Nat) : Bool := r.1 < c && c ≤ r.2

def hides (ranges : List Range) (c : Nat) : Bool :=
  ranges.any fun r => r.hides c

/-- Fold the new cutoff into any overlapping or superseded suffix. -/
def hide (ranges : List Range) (cutoff through : Nat) : List Range :=
  let after := ranges.findSome? fun r =>
    if r.1 ≤ cutoff && cutoff ≤ r.2 then some r.1 else none
  let after := after.getD cutoff
  let through := ranges.foldl (fun bound r => max bound r.2) through
  if after < through then (after, through) :: ranges.filter (fun r => r.1 < after)
  else ranges

def shown (ranges : List Range) (v : Option (Written α)) : Option (Written α) :=
  v.filter fun w => !hides ranges w.1

def firstReplaced (range : Range) : List (Nat × Written α) → Option (Written α)
  | [] => none
  | (c, prior) :: older =>
    (firstReplaced range older).or (if range.hides c then some prior else none)

def latest (r : Row α) : Option Nat :=
  (r.current.map Prod.fst).or (r.replaced.head?.map Prod.fst)

def read (ranges : List Range) (r : Row α) : Option (Written α) :=
  (shown ranges r.current).or do
    let commit ← latest r
    let range ← ranges.find? fun range => range.hides commit
    shown ranges (firstReplaced range r.replaced)

/-- The caller passes the view's prior, so its own writes never record an
abandoned branch's value. -/
def set (c : Nat) (v : Option α) (prior : Option (Written α)) (r : Row α) : Row α :=
  ⟨v.map fun x => (c, x),
    match prior with
    | some p => (c, p) :: r.replaced
    | none => r.replaced⟩

def write (ranges : List Range) (c : Nat) (v : Option α) (r : Row α) : Row α :=
  set c v (read ranges r) r

def settle (ranges : List Range) (r : Row α) : Row α :=
  ⟨read ranges r, r.replaced.filter fun entry => !hides ranges entry.1⟩

theorem firstReplaced_outside (range : Range) (entries : List (Nat × Written α))
    (outside : ∀ e ∈ entries, range.hides e.1 = false) :
    firstReplaced range entries = none := by
  induction entries with
  | nil => rfl
  | cons e rest ih =>
    obtain ⟨c, p⟩ := e
    have hc := outside (c, p) (List.mem_cons_self ..)
    simp [firstReplaced, hc, ih (fun e he => outside e (List.mem_cons_of_mem _ he))]

theorem firstReplaced_stays (range : Range) (entries : List (Nat × Written α))
    (c : Nat) (prior first : Written α) (h : firstReplaced range entries = some first) :
    firstReplaced range ((c, prior) :: entries) = some first := by
  simp [firstReplaced, h]

/-- Once the selected segment has a replacement, appending more writes cannot
change its earliest entry. Records outside the selected range are irrelevant. -/
theorem firstReplaced_push (range : Range) (entries : List (Nat × Written α))
    (c : Nat) (prior : Written α) (hc : range.hides c = true) :
    firstReplaced range ((c, prior) :: entries) =
      (firstReplaced range entries).or (some prior) := by
  simp [firstReplaced, hc]

/-- Apply a segment before it is hidden. Every write reads the row produced
by the previous write in that segment. -/
def installSuffix (writes : List (Nat × Option α)) (r : Row α) : Row α :=
  writes.foldl (fun row (c, v) => set c v row.current row) r

theorem hidden_of_range (ranges : List Range) (range : Range) (c : Nat)
    (mem : range ∈ ranges) (inside : range.hides c = true) :
    hides ranges c = true :=
  List.any_eq_true.mpr ⟨range, mem, inside⟩

/-- Once a segment has written the row, later in-range writes preserve the
visible undo result, including when the segment began with an absent row. -/
theorem suffix_preserves_undo (ranges : List Range) (range : Range) (r : Row α)
    (writes : List (Nat × Option α)) (mem : range ∈ ranges)
    (inside : ∀ w ∈ writes, range.hides w.1 = true)
    (current : shown ranges r.current = none) :
    shown ranges (firstReplaced range (installSuffix writes r).replaced) =
      shown ranges (firstReplaced range r.replaced) := by
  induction writes generalizing r with
  | nil => rfl
  | cons w rest ih =>
    obtain ⟨c, v⟩ := w
    have hc := inside (c, v) (List.mem_cons_self ..)
    have hcHidden := hidden_of_range ranges range c mem hc
    simp only [installSuffix, List.foldl_cons]
    change shown ranges (firstReplaced range
      (installSuffix rest (set c v r.current r)).replaced) = _
    rw [ih _ (fun w hw => inside w (List.mem_cons_of_mem _ hw))]
    · cases h : r.current with
      | none => simp [set]
      | some prior =>
        rw [h] at current
        simp only [set, firstReplaced_push _ _ _ _ hc]
        cases firstReplaced range r.replaced <;> simp_all [shown]
    · cases v <;> simp [set, shown, hcHidden]

/-- Hiding a nonempty write segment restores the value at its cutoff. The
segment can follow any number of earlier hidden ranges. -/
theorem suffix_restores_cutoff (ranges : List Range) (range : Range) (r : Row α)
    (first : Nat × Option α) (rest : List (Nat × Option α)) (mem : range ∈ ranges)
    (inside : ∀ w ∈ first :: rest, range.hides w.1 = true)
    (visible : shown ranges r.current = r.current)
    (outside : firstReplaced range r.replaced = none) :
    shown ranges (firstReplaced range (installSuffix (first :: rest) r).replaced) =
      r.current := by
  obtain ⟨c, v⟩ := first
  have hc := inside (c, v) (List.mem_cons_self ..)
  have hcHidden := hidden_of_range ranges range c mem hc
  change shown ranges (firstReplaced range
    (installSuffix rest (set c v r.current r)).replaced) = _
  rw [suffix_preserves_undo _ _ _ _ mem (fun w hw => inside w (List.mem_cons_of_mem _ hw))]
  · cases h : r.current with
    | none => simp [set, outside, shown]
    | some prior => simpa [set, h, firstReplaced_push _ _ _ _ hc, outside] using visible
  · cases v <;> simp [set, shown, hcHidden]

/-- A read anchored within the just-hidden segment agrees with the cutoff
snapshot, even when other hidden ranges precede the selected segment. -/
theorem read_eq_cutoff (ranges : List Range) (range : Range) (r : Row α) (c : Nat)
    (first : Nat × Option α) (rest : List (Nat × Option α)) (mem : range ∈ ranges)
    (inside : ∀ w ∈ first :: rest, range.hides w.1 = true)
    (visible : shown ranges r.current = r.current)
    (outside : firstReplaced range r.replaced = none)
    (current : shown ranges (installSuffix (first :: rest) r).current = none)
    (anchor : latest (installSuffix (first :: rest) r) = some c)
    (selected : ranges.find? (fun range => range.hides c) = some range) :
    read ranges (installSuffix (first :: rest) r) = r.current := by
  unfold read
  rw [current]
  simpa [anchor, selected] using suffix_restores_cutoff ranges range r first rest
    mem inside visible outside

/-- If the row was born in the selected segment, there is no prior, or the
earliest recorded prior was itself written in the segment. Older segments
cannot supply a row to this cutoff. -/
theorem read_hidden_birth (ranges : List Range) (range : Range) (r : Row α) (c : Nat)
    (current : shown ranges r.current = none) (anchor : latest r = some c)
    (selected : ranges.find? (fun range => range.hides c) = some range)
    (prior : shown ranges (firstReplaced range r.replaced) = none) :
    read ranges r = none := by
  simp [read, current, anchor, selected, prior]

theorem read_own_write (ranges : List Range) (c : Nat) (x : α) (r : Row α)
    (visible : hides ranges c = false) :
    read ranges (write ranges c (some x) r) = some (c, x) := by
  simp [read, write, set, shown, visible]

theorem settle_forgets_hidden (ranges : List Range) (r : Row α) (e : Nat × Written α)
    (he : e ∈ (settle ranges r).replaced) : hides ranges e.1 = false := by
  simpa [settle] using (List.mem_filter.mp he).2

end PersistentNaming.ReplacedRows
