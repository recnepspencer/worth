import AnswerLine

/- Assumptions & Code-Path Map
System guarantee:
  approved_case_is_landed_case, unrelated_edit_keeps_votes and
  approved_release_rests_on_current_answers.
Modeled Rust paths:
  crates/worth-relational/src/approval/case.rs ReadView::review_case and
  crates/worth-relational/src/kernel/approved_case.rs case_frames, admit_case.
  crates/worth-query-host/src/memo/answers/approved_case.rs evaluate_case and
  crates/worth-query-host/src/write/action.rs ActionRun::seal re-evaluate
  the typed output and each AnswerLine on the opening root.
  crates/worth-relational/src/commit/expect.rs Tx::head_fenced and
  crates/worth-home/src/session.rs Home::seal_and_submit pin publication.
Assumptions:
  Canonical encoding and injective commitments on the compared values.
  Natural numbers represent the framed action and subject input, producer
  name and version, answer identities and clock ticks. The output projection
  models the producer in the Rust witness. The finite list of
  signers is the eligible non-author population from crates/worth-authz/src/governance/quorum.rs.
  Case deadline is the earliest applicable limit. The line deadline here
  is separate so deadline and standing mutants have independent witnesses.
  The case_vector theorem witnesses each seam, including the second answer
  retiring through an intermediate change, and is replayed in Rust.
Rust witnesses:
  crates/worth-query-host/tests/suite/approved_case.rs::persisted_approval_matches_the_lean_vector.
Unmodeled Rust paths:
  Codecs and hashing, policy eligibility, disclosure, nonce persistence,
  clocks, vote replacement and recovery of the underlying history.
-/
namespace ApprovedCase

structure Basis where
  input : Nat
  producer : Nat
  diameter : Nat
  margin : Nat
  refs : List Nat
  deadline : Nat
  head : Nat
  color : Nat

structure Key where
  input : Nat
  producer : Nat
  diameter : Nat
  acceptable : Bool
  refs : List Nat
  deadline : Nat
  deriving DecidableEq

def key (b : Basis) : Key :=
  ⟨b.input, b.producer, b.diameter, 0 < b.margin, b.refs, b.deadline⟩

def votes (approved : Key) (b : Basis) (signers : List Nat) : List Nat :=
  if approved = key b then signers.eraseDups else []

def current (now : Nat) (p : AnswerLine.Line) : Bool :=
  AnswerLine.verdict p now 100 == .current

def admitted (approved : Key) (b : Basis) (signers : List Nat)
    (answers : List AnswerLine.Line) (now published : Nat) : Bool :=
  published == b.head && now < b.deadline &&
  2 ≤ (votes approved b signers).length && answers.length == b.refs.length &&
  answers.all (current now)

theorem approved_case_is_landed_case (a : Key) (b : Basis) (s : List Nat)
    (ps : List AnswerLine.Line) (now published : Nat)
    (h : admitted a b s ps now published = true) : a = key b ∧ published = b.head := by
  by_cases same : a = key b
  · simp [admitted] at h
    exact ⟨same, h.1.1.1.1⟩
  · simp [admitted, votes, same] at h

theorem unrelated_edit_keeps_votes (a : Key) (b : Basis) (s : List Nat)
    (head color : Nat) :
    votes a { b with head, color } s = votes a b s := by rfl

theorem approved_release_rests_on_current_answers (a : Key) (b : Basis) (s : List Nat)
    (ps : List AnswerLine.Line) (now published : Nat)
    (h : admitted a b s ps now published = true) :
    now < b.deadline ∧ ∀ p ∈ ps, AnswerLine.verdict p now 100 = .current := by
  simp [admitted, current] at h
  exact ⟨h.1.1.1.2, h.2⟩

def basis : Basis := ⟨8, 3, 10, 5, [1, 2], 10, 1, 0⟩

def run (b : Basis) (p : AnswerLine.Line := .ask) (now : Nat := 0)
    (s : List Nat := [1, 2]) : Nat :=
  if admitted (key basis) b s [.ask, p] now b.head then 1 else 0

def outcomes : List Nat :=
  [run basis, run { basis with head := 2, color := 1 },
   run { basis with diameter := 11, head := 2 },
   run { basis with head := 3 } (AnswerLine.back .field),
   run basis .ask 10, run basis .ask 0 [1, 1],
   run { basis with margin := 1, head := 2 }]

def caseVector : List Nat := [1, 1, 0, 0, 0, 0, 1]

theorem case_vector : outcomes = caseVector ∧ caseVector = [1, 1, 0, 0, 0, 0, 1] := by decide
end ApprovedCase
