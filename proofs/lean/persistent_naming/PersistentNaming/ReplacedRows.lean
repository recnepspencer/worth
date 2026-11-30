-- Production Rust this model mirrors (`python3 specs/proof_mirror_check.py`):
-- proof-mirror: crates/worth-relational-lineage/src/lineage/groups/group_table.rs:172-214 sha256:8426166f6c2ef207c54cc0a091a8956165532897e2d14d1f5bbecaac004e2ee3
-- proof-mirror: crates/worth-relational-lineage/src/lineage/groups/group_table.rs:217-229 sha256:e1746b108faf0e3766e542eb7126b5aa2fafff538bd6f22fc2a377b1b885bcb9
-- proof-mirror: crates/worth-relational-lineage/src/lineage/groups/group_table.rs:250-268 sha256:c3da395894bb90450502a178a7b56e105b23baf883dc2e62106ab47aa2954418

/-!
# A group row read behind its branch's head

Models one row of `GroupTable` (`groups/group_table.rs`): its current value with
the commit that wrote it, and the values later commits replaced, each filed under
the commit that did (`set`). A fork at `cutoff` hides the commits after it and
reads the row in one ordered seek (`get_funded`, `restored`): the current value
stands when no hidden commit wrote it; otherwise the row reads as the value the
first commit past the cutoff replaced, unless a hidden commit wrote that too.

* `read_eq_valueAt`: after any ascending writes, the read at any cutoff is the
  last write at or before it, however many commits, checkpoints or log records
  came after.
* `read_own_write`: a fork reads its own later write back.

Simplifications: one hidden range, so the loop of `restored` over several is its
first step; commits are naturals; the sides are lists, not ordered maps.
-/
namespace PersistentNaming.ReplacedRows

variable {α : Type}

/-- A value and the commit that wrote it. -/
abbrev Written (α : Type) := Nat × α

/-- A row: its current value, and the replaced ones newest first. -/
structure Row (α : Type) where
  current : Option (Written α)
  replaced : List (Nat × Written α)

/-- `GroupTable::set`: files the prior value, if any, and writes the next. -/
def set (c : Nat) (v : Option α) (r : Row α) : Row α where
  current := v.map fun x => (c, x)
  replaced := match r.current with
    | some prior => (c, prior) :: r.replaced
    | none => r.replaced

/-- A row after `writes`, newest first. -/
def replay : List (Nat × Option α) → Row α
  | [] => ⟨none, []⟩
  | (c, v) :: older => set c v (replay older)

/-- The value the first commit after `cutoff` replaced. -/
def firstReplaced (cutoff : Nat) : List (Nat × Written α) → Option (Written α)
  | [] => none
  | (c, prior) :: older =>
    match firstReplaced cutoff older with
    | some found => some found
    | none => if cutoff < c then some prior else none

/-- A value no hidden commit wrote. -/
def shown (cutoff : Nat) : Option (Written α) → Option α
  | some (since, x) => if since ≤ cutoff then some x else none
  | none => none

/-- `GroupTable::get_funded` on a fork at `cutoff`. -/
def read (cutoff : Nat) (r : Row α) : Option α :=
  match shown cutoff r.current with
  | some x => some x
  | none => shown cutoff (firstReplaced cutoff r.replaced)

/-- The last write at or before `cutoff`, of `writes` newest first. -/
def valueAt (cutoff : Nat) : List (Nat × Option α) → Option α
  | [] => none
  | (c, v) :: older => if c ≤ cutoff then v else valueAt cutoff older

/-- Commits strictly ascend, so newest first they descend. -/
def Descending : List (Nat × Option α) → Prop
  | [] => True
  | [_] => True
  | a :: b :: rest => b.1 < a.1 ∧ Descending (b :: rest)

theorem descending_tail {a : Nat × Option α} {l : List (Nat × Option α)}
    (h : Descending (a :: l)) : Descending l := by
  cases l with
  | nil => trivial
  | cons b rest => exact h.2

theorem replaced_bound : ∀ (l : List (Nat × Option α)) (n : Nat),
    (∀ w ∈ l, w.1 ≤ n) → ∀ e ∈ (replay l).replaced, e.1 ≤ n
  | [], _, _, e, he => by simp [replay] at he
  | (c, v) :: older, n, h, e, he => by
    have ih := replaced_bound older n fun w hw => h w (List.mem_cons_of_mem _ hw)
    have hc : c ≤ n := h (c, v) (List.mem_cons_self ..)
    simp only [replay, set] at he
    cases hcur : (replay older).current with
    | none => simp only [hcur] at he; exact ih e he
    | some p =>
      simp only [hcur, List.mem_cons] at he
      rcases he with he | he
      · subst he; exact hc
      · exact ih e he

theorem descending_bound : ∀ (l : List (Nat × Option α)) (a : Nat × Option α),
    Descending (a :: l) → ∀ w ∈ a :: l, w.1 ≤ a.1
  | [], a, _, w, hw => by simp at hw; simp [hw]
  | b :: rest, a, h, w, hw => by
    rcases List.mem_cons.mp hw with hw | hw
    · simp [hw]
    · exact Nat.le_trans (descending_bound rest b h.2 w hw) (Nat.le_of_lt h.1)

theorem firstReplaced_none (cutoff : Nat) : ∀ (h : List (Nat × Written α)),
    (∀ e ∈ h, e.1 ≤ cutoff) → firstReplaced cutoff h = none
  | [], _ => rfl
  | (c, p) :: older, h => by
    have hc : c ≤ cutoff := h (c, p) (List.mem_cons_self ..)
    have ih := firstReplaced_none cutoff older fun e he => h e (List.mem_cons_of_mem _ he)
    simp [firstReplaced, ih, Nat.not_lt.mpr hc]

theorem current_since {l : List (Nat × Option α)} {s : Nat} {x : α}
    (h : (replay l).current = some (s, x)) : ∃ v older, l = (s, v) :: older := by
  cases l with
  | nil => simp [replay] at h
  | cons w older =>
    obtain ⟨c, v⟩ := w
    cases v with
    | none => simp [replay, set] at h
    | some y => simp [replay, set] at h; exact ⟨some y, older, by rw [h.1]⟩

/-- A fork at `cutoff` reads the last write at or before it. -/
theorem read_eq_valueAt (cutoff : Nat) : ∀ (l : List (Nat × Option α)), Descending l →
    read cutoff (replay l) = valueAt cutoff l
  | [], _ => rfl
  | (c, v) :: older, h => by
    have ih := read_eq_valueAt cutoff older (descending_tail h)
    have bound := descending_bound older (c, v) h
    by_cases hc : c ≤ cutoff
    · have none_past : firstReplaced cutoff (replay ((c, v) :: older)).replaced = none :=
        firstReplaced_none cutoff _ (replaced_bound _ cutoff fun w hw =>
          Nat.le_trans (bound w hw) hc)
      unfold read
      rw [none_past]
      cases v <;> simp [replay, set, shown, valueAt, hc]
    · have hidden : shown cutoff (replay ((c, v) :: older)).current = none := by
        cases v <;> simp [replay, set, shown, hc]
      simp only [valueAt, hc, ite_false]
      rw [← ih]
      unfold read
      rw [hidden]
      cases hcur : (replay older).current with
      | none => simp [replay, set, hcur, shown]
      | some p =>
        obtain ⟨s, x⟩ := p
        have lt : cutoff < c := Nat.lt_of_not_le hc
        by_cases hs : s ≤ cutoff
        · obtain ⟨w, rest, hl⟩ := current_since hcur
          have older_bound : ∀ w ∈ older, w.1 ≤ s := by
            intro w hw
            subst hl
            exact descending_bound rest _ (descending_tail h) w hw
          have none_past : firstReplaced cutoff (replay older).replaced = none :=
            firstReplaced_none cutoff _ (replaced_bound older cutoff fun w hw =>
              Nat.le_trans (older_bound w hw) hs)
          simp [replay, set, hcur, firstReplaced, none_past, lt, shown, hs]
        · cases hf : firstReplaced cutoff (replay older).replaced with
          | none => simp [replay, set, hcur, firstReplaced, hf, lt, shown, hs]
          | some f => simp [replay, set, hcur, firstReplaced, hf, shown, hs]

/-- A fork's own write, past every commit it hides, reads back: the current
value's commit is not a hidden one. -/
theorem read_own_write (c : Nat) (x : α) (r : Row α) :
    shown c (set c (some x) r).current = some x := by
  simp [set, shown]

end PersistentNaming.ReplacedRows
