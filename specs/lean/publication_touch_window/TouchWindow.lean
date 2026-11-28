-- proof-mirror: crates/worth-relational-publication/src/publication/touch_window.rs:164-222 sha256:7bdc5df1719ebf54df7f1b73a0d4d9b6507c141091d923753666cebbe0ae3aa7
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

end PublicationTouchWindow
