-- proof-mirror: crates/worth-runtime-bridge/src/subscription/live/touches.rs:271-279 sha256:6f2ae7ca6ab17e91b6dde0445a221ca7063d5089420d94fa603856f1d2b1d342
-- proof-mirror: crates/worth-relational-publication/src/publication/touch_window.rs:187-245 sha256:7bdc5df1719ebf54df7f1b73a0d4d9b6507c141091d923753666cebbe0ae3aa7
/-
One successful page consumes an ordered prefix of an already selected window.
It can cross irrelevant publications at capacity but leaves the next relevant
entry at the front of the unconsumed suffix. Resuming there preserves every
relevant commit exactly once. A refusal returns neither prefix nor cursor.
-/

namespace PublicationTouchWindow

abbrev Entry := Nat × Bool

def relevant (entries : List Entry) : List Entry :=
  entries.filter Prod.snd

def advance (capacity : Nat) (entries : List Entry) : List Entry × List Entry :=
  match entries with
  | [] => ([], [])
  | entry :: more =>
    if entry.2 then
      match capacity with
      | 0 => ([], entry :: more)
      | n + 1 =>
        let (selected, rest) := advance n more
        (entry :: selected, rest)
    else advance capacity more

theorem page_and_resume_preserve_relevant (capacity : Nat) (entries : List Entry) :
    (advance capacity entries).1 ++ relevant (advance capacity entries).2 = relevant entries := by
  induction entries generalizing capacity with
  | nil => rfl
  | cons entry more ih =>
    obtain ⟨position, hit⟩ := entry
    cases hit
    · simpa [advance, relevant] using ih capacity
    · cases capacity with
      | zero => rfl
      | succ n => simpa [advance, relevant] using congrArg (List.cons (position, true)) (ih n)

theorem full_page_leaves_next_relevant (position : Nat) (entries : List Entry) :
    advance 0 ((position, true) :: entries) = ([], (position, true) :: entries) := rfl

/-- The evicted prefix intersects the requested (after, through] interval
    exactly when the live window requires refresh. -/
theorem refresh_iff_missing_position (floor after through : Nat) :
    (after < floor ∧ after < through) ↔
      ∃ position : Nat, after < position ∧ position ≤ floor ∧ position ≤ through := by
  constructor
  · intro h
    exact ⟨after + 1, by omega, by omega, by omega⟩
  · rintro ⟨position, hAfter, hFloor, hThrough⟩
    exact ⟨by omega, by omega⟩

end PublicationTouchWindow
