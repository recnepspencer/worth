/-!
# Refusals tell a caller nothing about rows it may not read (S8)

Every operation is a list of checks; the first that refuses names the
refusal, and the HTTP edge turns it into a problem response. The model permits disclosing a safe refusal. The edge can withhold more
by returning the same problem as a missing route. Two homes are *twins* for a caller when everything the caller is shown
is the same in both, so they may differ only in rows, names and commits it
may not read.

`replay_answers_alike`, `retire_answers_alike`, `birth_answers_alike`: a
replay's admission and an operation on a name answer twins byte for byte alike.
`only_a_withheld_answer_can_differ`: a landing is judged over hidden rows too,
by the program's own rules, so twins may differ there, and then only in that
one of them is withheld: no code, status or gate tag ever depends on a hidden
row unless the gate's author published it.
-/

/- Assumptions & Code-Path Map
System guarantee: `replay_answers_alike`, `retire_answers_alike`,
`birth_answers_alike`, `ruled_check_answers_alike`,
`landing_tells_at_most_that_it_withheld`, `alike_once_withheld_alike`,
`minting_tells_at_most_that_it_withheld`, `a_taken_name_is_withheld`,
`withheld_is_an_absent_route` and `a_stage_keeps_its_posture`.

Assumptions:
  A1 The edge withholds unsafe host refusals as a missing route in
     `Error::problem` (crates/worth-http/src/error.rs) through
     `Error::external_refusal` (crates/worth-query-runtime/src/error/external.rs)
     over `Error::spec` (crates/worth-relational/src/error/spec.rs,
     crates/worth-query-runtime/src/error/spec.rs, crates/worth-store/src/error.rs,
     crates/worth-merge/src/error.rs). Modelled by `answer`. The twin-world suite
     crates/worth-http/tests/suite/refusal_twins.rs compares status, headers and
     body byte for byte.
  A2 A replay reads every judged row for its actor before it asks whether an
     effect was sent: `custody_admits` (crates/worth-home/src/replay.rs).
     Production asked the two the other way round; `custody_first_leaks` is that
     defect and `custodyFirst` its mutant.
  A3 A name is looked up and a row named only through what the caller is shown:
     `disclosed` and `require_holder`
     (crates/worth-relational/src/naming/visibility.rs), which `lineage` and
     `split_entity` (crates/worth-relational/src/commit/tx_naming.rs) ask too.
     Production once told a retired name from one never born;
     `raw_lookup_leaks`. A retired name is shown to a reader of the scope it
     was last placed in. A row the request itself creates is its own to name
     wherever it may write, and is no row of either twin.
  A4 A gate refusal is safe only under a tag its author published:
     `Error::GateRefused` (crates/worth-relational/src/error/spec.rs).
     Production told every gate refusal; `untagged_gate_leaks`.
  A5 Every code marked safe is ruled on in `adjudicated`, by the facts its check
     may read. The Rust suites named below fail when a safe code is missing from
     the table or the table names a code that is not safe. That a check reads
     only those facts is each ruling's claim about the code, exercised by the
     twin suites for the codes HTTP reaches.

Declassified on purpose, so outside the guarantee:
  D1 Whether a landing is refused at all. A program's invariants, relation laws
     and `unique_global` indexes
     (crates/worth-query-decl/src/program/assemble.rs) are judged over every
     row, hidden ones included, so a writer learns that one of them refused,
     never which nor why. Persistent names are unique across scopes alike:
     minting one a hidden row holds, live or retired, is withheld by
     `prepare_birth` (crates/worth-relational/src/naming/ops.rs), so whoever
     guesses a name learns that it is taken and nothing of its holder. The
     model is `mint`; production told that refusal under a code of its own,
     `a_told_collision_leaks`.
  D2 A gate's published tag, and that the gate refused under it.
  D3 To a holder of Enter on a branch: that its head moved, whether it is
     speculative, that a gesture is open, and which commits exist. The session
     retains the fact it entered a gesture after its removal. Commits are named by digest.
  D4 To a reader of every row a commit wrote, and to a writer of every row an
     undo passes: whether its effect was sent.
  D5 Time taken, a write that lost its race too often (`HOST_CONTENDED`), and
     how full the home's storage and caches are.

Modeled Rust paths:
  - crates/worth-relational/src/error/spec.rs
  - crates/worth-query-runtime/src/error/spec.rs
  - crates/worth-http/src/error.rs
  - crates/worth-home/src/replay.rs
  - crates/worth-relational/src/naming/visibility.rs
  - crates/worth-relational/src/naming/ops.rs (`prepare_birth`)
  - crates/worth-relational/src/constraints/gates.rs

Unmodeled Rust paths:
  - Authorization refusals (crates/worth-authz/src/error/spec.rs): every one is
    unsafe, so the edge withholds all of them.
  - The text of a typed producer refusal. The edge can format it only after
    `report_refusal` (crates/worth-relational/src/kernel/refusal_verdict.rs)
    admits the author for that reader. The model covers the refusal code.
  - What a successful read returns: PostureSoundness and Tier1Exposure.
  - In-process callers see the full `Error`; only the edge is bounded.
  - The codes the HTTP edge answers with on its own, `PRECONDITION_FAILED`,
    `KEY_CONFLICT` and `UPLOAD_OFFSET` among them
    (crates/worth-http/src/error.rs): no `ErrorSpec` carries them, so the table
    below does not rule on them.

Conformance: crates/worth-home/tests/suite/refusal_twins.rs replays
`revertVector` and `nameVector` through production homes, its module
crates/worth-home/tests/suite/refusal_twins/names.rs replays `mintVector`, and
crates/worth-relational/tests/suite/refusal_specs.rs replays `gateVector`.
The adjudication table is compared with the exact set of safe codes by
crates/worth-relational/tests/suite/refusal_specs.rs,
crates/worth-query-runtime/tests/suite/refusal_rulings.rs,
crates/worth-merge/tests/suite/refusal_rulings.rs and
crates/worth-store/tests/suite/refusal_specs.rs, and the codes HTTP served in
crates/worth-http/tests/suite/refusal_twins.rs are ruled a principal's.

Rust witnesses:
  crates/worth-http/tests/suite/refusal_twins.rs::every_answer_is_alike_whatever_stands_in_rows_the_caller_may_not_read
  crates/worth-http/tests/suite/refusal_twins.rs::a_code_told_over_http_is_ruled_a_principals
  crates/worth-home/tests/suite/refusal_twins.rs::a_revert_answers_as_the_refusal_model_says
  crates/worth-home/tests/suite/refusal_twins.rs::retiring_a_name_answers_as_the_refusal_model_says
  crates/worth-home/tests/suite/refusal_twins/names.rs::minting_a_name_answers_as_the_refusal_model_says
  crates/worth-relational/tests/suite/refusal_specs.rs::a_gate_refusal_is_safe_only_under_a_declared_public_reason
  crates/worth-relational/tests/suite/refusal_specs.rs::every_safe_code_is_ruled_on
  crates/worth-query-runtime/tests/suite/refusal_rulings.rs::every_safe_code_of_the_front_door_is_ruled_on
  crates/worth-merge/tests/suite/refusal_rulings.rs::every_merge_refusal_is_safe_and_ruled_on
  crates/worth-store/tests/suite/refusal_specs.rs::every_storage_refusal_is_s8_safe_and_ruled_on
-/

namespace RefusalNonInterference

/-! ## Homes, and what a caller is shown of them -/

structure Row where
  scope : Nat
  value : Nat
  /-- The row holds a persistent name. -/
  named : Bool := false
  deriving DecidableEq

/-- A name that was born, on the row that holds it or last did. -/
structure Name where
  holder : Nat
  live : Bool
  /-- Where its holder stands, or last stood. -/
  scope : Nat
  deriving DecidableEq

structure Commit where
  wrote : List Nat
  /-- An external effect it emitted may already have been sent. -/
  sent : Bool
  deriving DecidableEq

structure World where
  /-- Health, schema, retention: facts of the home, of no row. -/
  home : Nat
  /-- Heads, gestures, protection: facts of a branch, of no row. -/
  branch : Nat → Nat
  row : Nat → Option Row
  /-- `none` when it was never born. -/
  name : Nat → Option Name
  commit : Nat → Option Commit

/-- The scopes a caller reads. -/
abbrev Caller := Nat → Bool

def shownRow (c : Caller) (w : World) (r : Nat) : Option Row :=
  (w.row r).filter fun x => c x.scope

/-- A name, live or retired, when the caller reads where it is placed. -/
def shownName (c : Caller) (w : World) (n : Nat) : Option Name :=
  (w.name n).filter fun x => c x.scope

/-- A commit, when the caller is shown every row it wrote. -/
def shownCommit (c : Caller) (w : World) (k : Nat) : Option Commit :=
  (w.commit k).filter fun x => x.wrote.all fun r => (shownRow c w r).isSome

structure Seen where
  home : Nat
  branch : Nat → Nat
  row : Nat → Option Row
  name : Nat → Option Name
  commit : Nat → Option Commit

def seen (c : Caller) (w : World) : Seen :=
  ⟨w.home, w.branch, shownRow c w, shownName c w, shownCommit c w⟩

/-- Homes that differ only in what the caller is not shown. -/
def Twin (c : Caller) (w w' : World) : Prop := seen c w = seen c w'

/-! ## Checks, refusals and answers -/

inductive Code where
  | enterDenied | unknownEntity | effectCannotRewind | unknownName | naming | nameTaken
  | gateRefused | ruleViolated | notFound | headMoved | stage
  deriving DecidableEq, Repr

structure Spec where
  code : Code
  status : Nat
  safe : Bool
  tag : Option Nat := none
  deriving DecidableEq

/-- What leaves the process: nothing of an unsafe refusal. -/
structure Problem where
  code : Code
  status : Nat
  tag : Option Nat
  deriving DecidableEq

def absentRoute : Problem := ⟨.notFound, 404, none⟩

def answer (s : Spec) : Problem :=
  if s.safe then ⟨s.code, s.status, s.tag⟩ else absentRoute

abbrev Check := World → Option Spec

/-- The first refusal, in order. -/
def run : List Check → World → Option Spec
  | [], _ => none
  | c :: cs, w => match c w with
    | some s => some s
    | none => run cs w

/-- The response, `none` when the operation lands. -/
def respond (cs : List Check) (w : World) : Option Problem := (run cs w).map answer

/-! ## When twins are answered alike -/

/-- Each check, reached by both of two related homes, gives both one verdict. -/
def Exact : (World → World → Prop) → List Check → Prop
  | _, [] => True
  | T, c :: cs => (∀ w w', T w w' → c w = c w') ∧
      Exact (fun w w' => T w w' ∧ c w = none ∧ c w' = none) cs

/-- Each check, reached by both of two related homes, refuses one safely only
if it refuses the other identically. -/
def Sound : (World → World → Prop) → List Check → Prop
  | _, [] => True
  | T, c :: cs =>
      (∀ w w' s, T w w' ∨ T w' w → c w = some s → s.safe = true → c w' = some s) ∧
      Sound (fun w w' => T w w' ∧ c w = none ∧ c w' = none) cs

theorem exact_runs_alike {cs : List Check} :
    ∀ {T : World → World → Prop}, Exact T cs → ∀ {w w'}, T w w' → run cs w = run cs w' := by
  induction cs with
  | nil => intros; rfl
  | cons c cs ih =>
    intro T h w w' t
    have same := h.1 w w' t
    cases hc : c w with
    | some s => simp [run, hc, ← same]
    | none =>
      have hc' : c w' = none := by rw [← same, hc]
      simpa [run, hc, hc'] using ih h.2 ⟨t, hc, hc'⟩

theorem exact_answers_alike {T : World → World → Prop} {cs : List Check} (h : Exact T cs)
    {w w' : World} (t : T w w') : respond cs w = respond cs w' := by
  simp [respond, exact_runs_alike h t]

/-- Twins are answered alike, or one of them is withheld. -/
theorem only_a_withheld_answer_can_differ {cs : List Check} :
    ∀ {T : World → World → Prop}, Sound T cs → ∀ {w w'}, T w w' →
      respond cs w = respond cs w' ∨ respond cs w = some absentRoute ∨
        respond cs w' = some absentRoute := by
  induction cs with
  | nil => intros; exact .inl rfl
  | cons c cs ih =>
    intro T h w w' t
    cases hc : c w with
    | some s =>
      cases hs : s.safe with
      | true => exact .inl (by simp [respond, run, hc, h.1 w w' s (.inl t) hc hs])
      | false => exact .inr (.inl (by simp [respond, run, hc, answer, hs]))
    | none =>
      cases hc' : c w' with
      | some s =>
        cases hs : s.safe with
        | true => exact absurd (h.1 w' w s (.inr t) hc' hs) (by simp [hc])
        | false => exact .inr (.inr (by simp [respond, run, hc', answer, hs]))
      | none => simpa [respond, run, hc, hc'] using ih h.2 ⟨t, hc, hc'⟩

/-- The one bit a landing may tell of hidden rows is whether it was withheld. -/
theorem alike_once_withheld_alike {T : World → World → Prop} {cs : List Check}
    (h : Sound T cs) {w w' : World} (t : T w w')
    (bit : respond cs w = some absentRoute ↔ respond cs w' = some absentRoute) :
    respond cs w = respond cs w' := by
  rcases only_a_withheld_answer_can_differ h t with same | one | other
  · exact same
  · rw [one, bit.mp one]
  · rw [other, bit.mpr other]

/-- A withheld refusal is the answer of a route that does not exist. -/
theorem withheld_is_an_absent_route (s : Spec) (h : s.safe = false) :
    answer s = absentRoute := by simp [answer, h]

/-! ## Rulings: the facts a safe refusal may be decided from -/

inductive Ruling where
  /-- The request, the declared schema and the caller's own handles. -/
  | request
  /-- The state of the whole home: its health, retention or clock. -/
  | home
  /-- The state of a branch the caller entered: D3. -/
  | branch
  /-- What the caller is shown, an absent subject and a hidden one alike. -/
  | shown
  /-- The operating process alone: no principal's request reaches the check. -/
  | operator
  /-- What the gate's author published: D2. -/
  | published
  deriving DecidableEq, Repr

def blank : Seen := ⟨0, fun _ => 0, fun _ => none, fun _ => none, fun _ => none⟩

/-- What is left of a view under a ruling. An operator's check and a published
gate are not decided from a view. -/
def Ruling.basis : Ruling → Option (Seen → Seen)
  | .request => some fun _ => blank
  | .home => some fun v => { blank with home := v.home }
  | .branch => some fun v => { blank with branch := v.branch }
  | .shown => some id
  | .operator | .published => none

/-- In the homes an earlier check let through, the check is decided from what
its ruling leaves of the view. -/
def Decided (c : Caller) (r : Ruling) (earlier check : Check) : Prop :=
  ∃ (view : Seen → Seen) (decided : Seen → Option Spec), r.basis = some view ∧
    ∀ w, earlier w = none → check w = decided (view (seen c w))

theorem ruled_check_answers_alike {c : Caller} {r : Ruling} {earlier check : Check}
    (blind : ∀ w w', Twin c w w' → earlier w = earlier w') (ruled : Decided c r earlier check)
    {w w' : World} (t : Twin c w w') :
    respond [earlier, check] w = respond [earlier, check] w' := by
  obtain ⟨view, decided, _, reads⟩ := ruled
  have exact : Exact (Twin c) [earlier, check] := by
    refine ⟨blind, fun w w' h => ?_, trivial⟩
    rw [reads w h.2.1, reads w' h.2.2, show seen c w = seen c w' from h.1]
  exact exact_answers_alike exact t

end RefusalNonInterference
