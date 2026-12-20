/- Assumptions & Code-Path Map
System guarantee: conditionalEquivalence and disclosedNoninterference.

Assumptions:
  The same heads, policy, choices and deterministic settlement supply each
  field's target, source and three-way answer to both operations. A natural
  number encodes the complete row coordinate and settled field value.
  The list is in query order. Visible fields include the viewer's derived
  values. Equal visible inputs require disclosure and derivation to respect
  that boundary. A missing three-way answer is a disputed field.

Modeled Rust paths:
  - crates/worth-home/src/merge_preview.rs (Home::reviewed)
  - crates/worth-home/src/blind.rs (Home::unseen_kept)
  - crates/worth-home/src/merging/landing.rs
  - crates/worth-query-host/src/session/review.rs (MergeReview::with_candidate)
Unmodeled Rust paths:
  Authorization, settlement internals, release races and persistence are
  premises or independent runtime checks. An actual landing can refuse for
  additional reasons. The Workshop court executes the vectors below.
-/
namespace MergeCandidate

inductive Path where
  | fastForward | upToDate | divergent
structure Field where
  target : Nat
  source : Nat
  answer : Option Nat
  visible : Bool

def landing (p : Path) (f : Field) : Option Nat :=
  match p with
  | .fastForward => some f.source
  | .upToDate => some f.target
  | .divergent => f.answer

def preview (p : Path) (f : Field) : Option Nat :=
  match p with
  | .fastForward => some f.source
  | .upToDate => some f.target
  | .divergent => if f.visible then f.answer else some (f.answer.getD f.target)

def readRows (pick : Field → Option Nat) : List Field → Option (List Nat)
  | [] => some []
  | f :: fs => do
    let v ← pick f
    let rest ← readRows pick fs
    return if f.visible then v :: rest else rest

theorem conditionalEquivalence (p : Path) (fs : List Field) (out : List Nat)
    (ok : readRows (landing p) fs = some out) :
    readRows (preview p) fs = some out := by
  induction fs generalizing out with
  | nil => exact ok
  | cons f fs ih =>
    cases h : landing p f with
    | none => simp [readRows, h] at ok
    | some v =>
      have same : preview p f = some v := by
        cases p <;> simp [landing, preview] at h ⊢
        all_goals simp [h]
      cases tail : readRows (landing p) fs with
      | none => simp [readRows, h, tail] at ok
      | some vs =>
        rw [← ok]
        simp only [readRows, h, same, ih vs tail, tail]

theorem hiddenKeepsTarget (x y : Nat) :
    preview .divergent ⟨x, y, none, false⟩ = some x := rfl

theorem projected (p : Path) (fs : List Field) :
    readRows (preview p) fs = readRows (preview p) (fs.filter Field.visible) := by
  induction fs with
  | nil => rfl
  | cons f fs ih =>
    cases h : f.visible with
    | true => simp only [List.filter_cons, h, ↓reduceIte, readRows, ih]
    | false =>
      cases p <;> simp [h, readRows, preview] at ih ⊢ <;> exact ih

theorem disclosedNoninterference (p : Path) (a b : List Field)
    (twins : a.filter Field.visible = b.filter Field.visible) :
    readRows (preview p) a = readRows (preview p) b := by
  rw [projected p a, projected p b, twins]

-- Workshop quantity and settled total, in path order followed by both twins.
def vectors : List Nat := [7, 70, 4, 40, 7, 70, 7, 70, 7, 70]

def order : List Field := [⟨4, 7, some 7, true⟩, ⟨40, 70, some 70, true⟩]

theorem workshop :
    (do
      let fast ← readRows (preview .fastForward) order
      let current ← readRows (preview .upToDate) order
      let merged ← readRows (preview .divergent) order
      let clear ← readRows (preview .divergent) (order ++ [⟨10, 1, some 10, false⟩])
      let disputed ← readRows (preview .divergent) (order ++ [⟨20, 30, none, false⟩])
      pure (fast ++ current ++ merged ++ clear ++ disputed)) = some vectors := by decide

end MergeCandidate
