/-!
# Refusals tell a caller nothing about rows it may not read (S8)

Every operation is a list of checks; the first that refuses names the
refusal, and the HTTP edge turns it into a problem response. A refusal marked
safe is told in full; any other is answered exactly as a route that does not
exist. Two homes are *twins* for a caller when everything the caller is shown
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
  A1 The edge reads nothing of a refusal but its spec, and answers an unsafe
     one as a missing route: `Error::problem` (crates/worth-http/src/error.rs)
     over `Error::spec` (crates/worth-relational/src/error/spec.rs,
     crates/worth-query-host/src/error/spec.rs, crates/worth-store/src/error.rs,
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
  - crates/worth-query-host/src/error/spec.rs
  - crates/worth-http/src/error.rs
  - crates/worth-home/src/replay.rs
  - crates/worth-relational/src/naming/visibility.rs
  - crates/worth-relational/src/naming/ops.rs (`prepare_birth`)
  - crates/worth-relational/src/constraints/gates.rs

Unmodeled Rust paths:
  - Authorization refusals (crates/worth-authz/src/error/spec.rs): every one is
    unsafe, so the edge withholds all of them.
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
crates/worth-query-host/tests/suite/refusal_rulings.rs,
crates/worth-merge/tests/suite/refusal_rulings.rs and
crates/worth-store/tests/suite/refusal_specs.rs, and the codes HTTP served in
crates/worth-http/tests/suite/refusal_twins.rs are ruled a principal's.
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

/-- No earlier check. -/
def unguarded : Check := fun _ => none

/-- The caller's head token names the branch's head: D3. -/
def expectHead (b token : Nat) : Check := fun w =>
  if w.branch b = token then none else some ⟨.headMoved, 409, true, none⟩

theorem a_moved_head_is_a_branch_fact (c : Caller) (b token : Nat) :
    Decided c .branch unguarded (expectHead b token) :=
  ⟨_, fun v => if v.branch b = token then none else some ⟨.headMoved, 409, true, none⟩, rfl,
    fun _ _ => rfl⟩

/-! ## Replay -/

def enter (allowed : Bool) : Check := fun _ =>
  if allowed then none else some ⟨.enterDenied, 403, false, none⟩

/-- The actor reads every row the commit wrote, or the commit is withheld. -/
def readsCommit (c : Caller) (k : Nat) : Check := fun w =>
  match shownCommit c w k with
  | some _ => none
  | none => some ⟨.unknownEntity, 404, false, none⟩

def custody (k : Nat) : Check := fun w =>
  match w.commit k with
  | some x => if x.sent then some ⟨.effectCannotRewind, 409, true, none⟩ else none
  | none => none

def replay (c : Caller) (allowed : Bool) (k : Nat) : List Check :=
  [enter allowed, readsCommit c k, custody k]

theorem shown_commit_is_the_commit {c : Caller} {w : World} {k : Nat} {x : Commit}
    (h : shownCommit c w k = some x) : w.commit k = some x :=
  (Option.filter_eq_some_iff.mp h).1

theorem twins_show_a_commit_alike {c : Caller} {w w' : World} (t : Twin c w w') (k : Nat) :
    shownCommit c w k = shownCommit c w' k := congrFun (congrArg Seen.commit t) k

theorem replay_is_exact (c : Caller) (allowed : Bool) (k : Nat) :
    Exact (Twin c) (replay c allowed k) := by
  refine ⟨fun _ _ _ => rfl, fun w w' h => ?_, fun w w' h => ?_, trivial⟩
  · simp [readsCommit, twins_show_a_commit_alike h.1 k]
  · obtain ⟨⟨t, _⟩, read, _⟩ := h
    have same := twins_show_a_commit_alike t k
    cases hs : shownCommit c w k with
    | none => simp [readsCommit, hs] at read
    | some x =>
      simp [custody, shown_commit_is_the_commit hs, shown_commit_is_the_commit (same ▸ hs)]

theorem replay_answers_alike (c : Caller) (allowed : Bool) (k : Nat) {w w' : World}
    (t : Twin c w w') : respond (replay c allowed k) w = respond (replay c allowed k) w' :=
  exact_answers_alike (replay_is_exact c allowed k) t

/-- Custody is decided from what the caller is shown only once the rows the
commit wrote have been read. -/
theorem custody_is_shown_to_a_reader (c : Caller) (k : Nat) :
    Decided c .shown (readsCommit c k) (custody k) := by
  refine ⟨_, fun v => match v.commit k with
    | some x => if x.sent then some ⟨.effectCannotRewind, 409, true, none⟩ else none
    | none => none, rfl, fun w read => ?_⟩
  cases hs : shownCommit c w k with
  | none => simp [readsCommit, hs] at read
  | some x => simp [custody, shown_commit_is_the_commit hs, seen, hs]

/-! ## Persistent names -/

/-- A name the caller is not shown is unknown, whether never born, retired or
held by a hidden row. -/
def knownName (c : Caller) (n : Nat) : Check := fun w =>
  match shownName c w n with
  | some _ => none
  | none => some ⟨.unknownName, 404, true, none⟩

/-- A retired name takes no further operation. -/
def live (n : Nat) : Check := fun w =>
  match w.name n with
  | some x => if x.live then none else some ⟨.naming, 422, true, none⟩
  | none => some ⟨.unknownName, 404, true, none⟩

def shownHolder (c : Caller) (r : Nat) : Check := fun w =>
  match shownRow c w r with
  | some _ => none
  | none => some ⟨.unknownEntity, 404, false, none⟩

/-- A row holds one name. -/
def unnamed (r : Nat) : Check := fun w =>
  match w.row r with
  | some x => if x.named then some ⟨.naming, 422, true, none⟩ else none
  | none => none

def retire (c : Caller) (n : Nat) : List Check := [knownName c n, live n]

def birth (c : Caller) (r : Nat) : List Check := [shownHolder c r, unnamed r]

/-- Names are unique across every scope: one that lives, or whose last holder
the caller is not shown, is taken. -/
def untaken (c : Caller) (n : Nat) : Check := fun w =>
  match w.name n with
  | some x => if x.live || !c x.scope then some ⟨.nameTaken, 409, false, none⟩ else none
  | none => none

/-- A retired name comes back on the row it was last on. -/
def restores (c : Caller) (r n : Nat) : Check := fun w =>
  match shownName c w n with
  | some x => if x.holder = r then none else some ⟨.naming, 422, true, none⟩
  | none => none

/-- Name row `r` by a name that may have been born before. -/
def mint (c : Caller) (r n : Nat) : List Check := birth c r ++ [untaken c n, restores c r n]

theorem shown_name_is_the_name {c : Caller} {w : World} {n : Nat} {x : Name}
    (shown : shownName c w n = some x) : w.name n = some x :=
  (Option.filter_eq_some_iff.mp shown).1

theorem twins_show_a_name_alike {c : Caller} {w w' : World} (t : Twin c w w') (n : Nat) :
    shownName c w n = shownName c w' n := congrFun (congrArg Seen.name t) n

theorem retire_answers_alike (c : Caller) (n : Nat) {w w' : World} (t : Twin c w w') :
    respond (retire c n) w = respond (retire c n) w' := by
  suffices exact : Exact (Twin c) (retire c n) from exact_answers_alike exact t
  refine ⟨fun w w' h => ?_, fun w w' h => ?_, trivial⟩
  · simp [knownName, twins_show_a_name_alike h n]
  · obtain ⟨t, known, _⟩ := h
    have same := twins_show_a_name_alike t n
    cases hs : shownName c w n with
    | none => simp [knownName, hs] at known
    | some x => simp [live, shown_name_is_the_name hs, shown_name_is_the_name (same ▸ hs)]

theorem birth_is_exact (c : Caller) (r : Nat) : Exact (Twin c) (birth c r) := by
  have alike : ∀ {w w'}, Twin c w w' → shownRow c w r = shownRow c w' r :=
    fun h => congrFun (congrArg Seen.row h) r
  refine ⟨fun w w' h => ?_, fun w w' h => ?_, trivial⟩
  · simp [shownHolder, alike h]
  · obtain ⟨t, held, _⟩ := h
    have same := alike t
    cases hs : shownRow c w r with
    | none => simp [shownHolder, hs] at held
    | some x =>
      have here := (Option.filter_eq_some_iff.mp hs).1
      have there := (Option.filter_eq_some_iff.mp (same ▸ hs)).1
      simp [unnamed, here, there]

theorem birth_answers_alike (c : Caller) (r : Nat) {w w' : World} (t : Twin c w w') :
    respond (birth c r) w = respond (birth c r) w' :=
  exact_answers_alike (birth_is_exact c r) t

theorem exact_then_sound {cs ds : List Check} : ∀ {T : World → World → Prop},
    Exact T cs → (∀ T' : World → World → Prop, (∀ w w', T' w w' → T w w') → Sound T' ds) →
      Sound T (cs ++ ds) := by
  induction cs with
  | nil => intro T _ rest; exact rest T fun _ _ t => t
  | cons c cs ih =>
    intro T exact rest
    refine ⟨fun w w' s t refused _ => ?_, ih exact.2 fun T' within => rest T' fun w w' t =>
      (within w w' t).1⟩
    rcases t with t | t
    · rw [← exact.1 w w' t, refused]
    · rw [exact.1 w' w t, refused]

/-- D1 for names: whether the name is taken by a hidden row is all a caller
that mints it learns, and never whether it lives. -/
theorem minting_tells_at_most_that_it_withheld (c : Caller) (r n : Nat) {w w' : World}
    (t : Twin c w w') :
    respond (mint c r n) w = respond (mint c r n) w' ∨
      respond (mint c r n) w = some absentRoute ∨
        respond (mint c r n) w' = some absentRoute := by
  refine only_a_withheld_answer_can_differ (exact_then_sound (birth_is_exact c r) ?_) t
  intro T within
  refine ⟨fun w w' s _ refused safe => ?_, fun w w' s t refused _ => ?_, trivial⟩
  · simp only [untaken] at refused
    split at refused <;> try split at refused
    all_goals simp at refused
    simp [← refused] at safe
  · have same : shownName c w n = shownName c w' n :=
      t.elim (fun t => twins_show_a_name_alike (within _ _ t.1) n)
        fun t => (twins_show_a_name_alike (within _ _ t.1) n).symm
    simpa [restores, same] using refused

/-- A name a hidden row holds is refused alike whether it lives or is retired. -/
theorem a_hidden_name_is_taken_live_or_retired (c : Caller) (n : Nat) (w : World) (x : Name)
    (born : w.name n = some x) (hidden : c x.scope = false) :
    untaken c n w = some ⟨.nameTaken, 409, false, none⟩ := by
  simp [untaken, born, hidden]

/-! ## Landings: rules and gates judged over every row -/

abbrev Rule := (Nat → Option Row) → Bool

/-- An invariant, law or unique index: whatever it finds is withheld. -/
def rule (trips : Rule) : Check := fun w =>
  if trips w.row then some ⟨.ruleViolated, 409, false, none⟩ else none

/-- A branch gate, told only under the tag its author published. -/
def gate (trips : Rule) (tag : Option Nat) : Check := fun w =>
  if trips w.row then some ⟨.gateRefused, 409, tag.isSome, tag⟩ else none

structure Landing where
  rules : List Rule
  gates : List (Rule × Option Nat)

def Landing.checks (l : Landing) : List Check :=
  l.rules.map rule ++ l.gates.map fun g => gate g.1 g.2

/-- D2: homes whose published gates agree. -/
def Published (l : Landing) (w w' : World) : Prop :=
  ∀ g ∈ l.gates, g.2.isSome = true → g.1 w.row = g.1 w'.row

theorem sound_of_each {cs : List Check} : ∀ {T : World → World → Prop},
    (∀ c ∈ cs, ∀ w w' s, T w w' ∨ T w' w → c w = some s → s.safe = true → c w' = some s) →
    Sound T cs := by
  induction cs with
  | nil => intros; trivial
  | cons c cs ih =>
    intro T h
    refine ⟨h c (by simp), ih fun d hd w w' s t => h d (by simp [hd]) w w' s ?_⟩
    exact t.imp (·.1) (·.1)

theorem landing_is_sound (l : Landing) : Sound (Published l) l.checks := by
  refine sound_of_each fun c hc w w' s t refused safe => ?_
  rcases List.mem_append.mp hc with hc | hc
  · obtain ⟨trips, _, rfl⟩ := List.mem_map.mp hc
    simp only [rule] at refused
    split at refused <;> simp at refused
    simp [← refused] at safe
  · obtain ⟨g, hg, rfl⟩ := List.mem_map.mp hc
    simp only [gate] at refused ⊢
    split at refused <;> simp at refused
    rename_i trips
    have tagged : g.2.isSome = true := by simpa [← refused] using safe
    have agree : g.1 w.row = g.1 w'.row := t.elim (· g hg tagged) fun p => (p g hg tagged).symm
    simp [← agree, trips, refused]

/-- A landing answers homes that differ in hidden rows alike, or withholds. -/
theorem landing_tells_at_most_that_it_withheld (l : Landing) {w w' : World}
    (published : Published l w w') :
    respond l.checks w = respond l.checks w' ∨ respond l.checks w = some absentRoute ∨
      respond l.checks w' = some absentRoute :=
  only_a_withheld_answer_can_differ (landing_is_sound l) published

/-! ## Batches -/

/-- A refused stage answers under its own code with its cause's posture. -/
def staged (s : Spec) : Spec := { s with code := .stage }

theorem a_stage_keeps_its_posture (s : Spec) :
    (staged s).safe = s.safe ∧
      (answer (staged s) = absentRoute ↔ s.safe = false) := by
  refine ⟨rfl, ?_⟩
  cases h : s.safe <;> simp [answer, staged, h, absentRoute]

/-! ## The defects these rules replace -/

/-- The caller reads scope 0. Row 0 is shown; row 1 is hidden. -/
def clerk : Caller := fun scope => scope == 0

def plain : World where
  home := 0
  branch := fun _ => 0
  row := fun r => if r = 0 then some ⟨0, 1, false⟩ else if r = 1 then some ⟨9, 3, true⟩ else none
  name := fun n => if n = 1 then some ⟨1, true, 9⟩ else none
  commit := fun k =>
    if k = 0 then some ⟨[0], false⟩ else if k = 1 then some ⟨[1], false⟩ else
    if k = 2 then some ⟨[0], true⟩ else none

/-- The hidden row alarms, its name is retired and its commit's effect sent. -/
def altered : World :=
  { plain with
    row := fun r => if r = 0 then some ⟨0, 1, false⟩ else if r = 1 then some ⟨9, 13, false⟩ else none
    name := fun n => if n = 1 then some ⟨1, false, 9⟩ else none
    commit := fun k =>
      if k = 0 then some ⟨[0], false⟩ else if k = 1 then some ⟨[1], true⟩ else
      if k = 2 then some ⟨[0], true⟩ else none }

theorem altered_is_a_twin : Twin clerk plain altered := by
  have rows : shownRow clerk plain = shownRow clerk altered := by
    funext r
    simp only [shownRow, plain, altered]
    split
    · rfl
    · split <;> simp [Option.filter, clerk]
  simp only [Twin, seen]
  rw [rows]
  congr 1
  · funext n
    by_cases h : n = 1 <;> simp [shownName, plain, altered, h, clerk, Option.filter]
  · funext k
    simp only [shownCommit, rows]
    by_cases h : k = 0
    · simp [plain, altered, h]
    · by_cases h1 : k = 1
      · simp [plain, altered, h1, shownRow, clerk, Option.filter]
      · simp [plain, altered, h, h1]

/-- Custody asked before the rows are read. -/
def custodyFirst (c : Caller) (k : Nat) : List Check :=
  [enter true, custody k, readsCommit c k]

theorem custody_first_leaks :
    respond (custodyFirst clerk 1) plain ≠ respond (custodyFirst clerk 1) altered := by decide

/-- Asked of a caller who read nothing, custody has no ruling at all. -/
theorem unread_custody_has_no_ruling (r : Ruling) :
    ¬ Decided clerk r unguarded (custody 1) := by
  intro ruled
  have same := ruled_check_answers_alike (fun _ _ _ => rfl) ruled altered_is_a_twin
  exact absurd same (by decide)

/-- A name looked up past the caller's view. -/
theorem raw_lookup_leaks : respond [live 1] plain ≠ respond [live 1] altered := by decide

/-- The hidden row stands under another name: this one was never born. -/
def unborn : World := { plain with name := fun _ => none }

theorem unborn_is_a_twin : Twin clerk plain unborn := by
  simp only [Twin, seen]
  congr 1
  funext n
  by_cases h : n = 1 <;> simp [shownName, plain, unborn, h, clerk]

/-- The collision told under the code of a name never born. -/
def collisionTold (c : Caller) (n : Nat) : Check := fun w =>
  match w.name n with
  | some x => if x.live || !c x.scope then some ⟨.unknownName, 404, true, none⟩ else none
  | none => none

/-- Neither answer is withheld: the caller reads a hidden name off the code. -/
theorem a_told_collision_leaks :
    respond [collisionTold clerk 1] unborn = none ∧
      respond [collisionTold clerk 1] plain = some ⟨.unknownName, 404, none⟩ := by decide

/-- D1 is a declassification: a hidden name still refuses, as a withheld one. -/
theorem a_taken_name_is_withheld :
    respond (mint clerk 0 1) unborn = none ∧
      respond (mint clerk 0 1) plain = some absentRoute ∧
      respond (mint clerk 0 1) altered = some absentRoute := by decide

/-- A row named past the caller's view. -/
theorem raw_holder_leaks : respond [unnamed 1] plain ≠ respond [unnamed 1] altered := by decide

def alarmed : Rule := fun row => (row 1).any (·.value == 13)

/-- The gate told with no published tag. -/
def toldUntagged (trips : Rule) : Check := fun w =>
  if trips w.row then some ⟨.gateRefused, 409, true, none⟩ else none

/-- Neither answer is withheld: the writer reads the hidden alarm off the code. -/
theorem untagged_gate_leaks :
    respond [toldUntagged alarmed] plain = none ∧
      respond [toldUntagged alarmed] altered = some ⟨.gateRefused, 409, none⟩ := by decide

/-- D2 is a declassification: a tagged gate over hidden rows tells them. -/
theorem a_published_tag_tells_its_verdict :
    respond (Landing.checks ⟨[], [(alarmed, some 1)]⟩) plain = none ∧
      respond (Landing.checks ⟨[], [(alarmed, some 1)]⟩) altered =
        some ⟨.gateRefused, 409, some 1⟩ := by decide

/-- D1 is a declassification: an untagged gate still refuses. -/
theorem a_withheld_gate_still_refuses :
    respond (Landing.checks ⟨[], [(alarmed, none)]⟩) plain = none ∧
      respond (Landing.checks ⟨[], [(alarmed, none)]⟩) altered = some absentRoute := by decide

/-- Every answer is reached: a replay lands, is withheld, and is told. -/
theorem replay_reaches_every_answer :
    respond (replay clerk true 0) plain = none ∧
      respond (replay clerk true 1) plain = some absentRoute ∧
      respond (replay clerk true 2) plain = some ⟨.effectCannotRewind, 409, none⟩ ∧
      respond (replay clerk false 0) plain = some absentRoute := by decide

/-! ## Conformance vectors -/

/-- 0 lands, 1 is withheld, 2 is told. -/
def tell (cs : List Check) (w : World) : Nat :=
  match respond cs w with
  | none => 0
  | some p => if p = absentRoute then 1 else 2

def emitting (scopes : List Nat) (sent : Bool) : World :=
  { plain with
    row := fun r => scopes[r]?.map fun scope => ⟨scope, 1, false⟩
    commit := fun k => if k = 0 then some ⟨List.range scopes.length, sent⟩ else none }

/-- Reverting a commit on a hidden row, on a hidden row beside a shown one, then
on a shown row; its effect absent, pending, then sent. -/
def revertVector : List Nat := [1, 1, 1, 1, 1, 1, 0, 0, 2]

theorem revert_vector_holds :
    [[9], [9, 0], [0]].flatMap (fun scopes => [false, false, true].map fun sent =>
      tell (replay clerk true 0) (emitting scopes sent)) = revertVector := by decide

/-- Row 1 stands in `scope`; whether name 1 is live on it, retired from it or
was never born is `held`. Row 0 is shown and has no name. -/
def naming (scope : Nat) (held : Option Bool) : World :=
  { plain with
    row := fun r => if r = 0 then some ⟨0, 1, false⟩ else if r = 1 then some ⟨scope, 3, true⟩ else none
    name := fun n => if n = 1 then held.map (⟨1, ·, scope⟩) else none }

/-- Retiring a name: on a hidden row, then a shown one; the name held, never
born, then retired. -/
def nameVector : List Nat := [2, 2, 2, 0, 2, 2]

theorem name_vector_holds :
    [9, 0].flatMap (fun scope => [some true, none, some false].map fun held =>
      tell (retire clerk 1) (naming scope held)) = nameVector := by decide

/-- Minting that name for another row, over the same six homes. -/
def mintVector : List Nat := [1, 0, 1, 1, 0, 2]

theorem mint_vector_holds :
    [9, 0].flatMap (fun scope => [some true, none, some false].map fun held =>
      tell (mint clerk 0 1) (naming scope held)) = mintVector := by decide

/-- A tripped gate: with no tag, then with one. -/
def gateVector : List Nat := [1, 2]

theorem gate_vector_holds :
    [none, some 1].map (fun tag => tell [gate alarmed tag] altered) = gateVector := by decide

/-! ## Every safe code, ruled on -/

/-- Each refusal code marked safe, by the facts its check may read. -/
def adjudicated : List (String × Ruling) := [
  -- The request's own shape, the declared schema, or the caller's handles.
  ("REL_VALUE", .request), ("REL_SPATIAL", .request), ("REL_EXECUTION_STOPPED", .request),
  ("REL_SIGNAL", .request), ("REL_UNKNOWN_TABLE", .request), ("REL_UNKNOWN_ASPECT", .request),
  ("REL_UNKNOWN_RELATION", .request), ("REL_UNKNOWN_ACTION", .request),
  ("REL_WRONG_TABLE", .request), ("REL_SHAPE", .request), ("REL_RESERVED_CLUSTER", .request),
  ("REL_INITIAL_OWNER", .request), ("REL_SCHEMA", .request), ("REL_FOREIGN_VIEW", .request),
  ("REL_LINEAGE_POSTURE", .request), ("REL_INVALID_MERGE_KEEPER", .request),
  ("REL_MAIN_BRANCH", .request), ("REL_BREAK_GLASS", .request),
  ("REL_UNKNOWN_BRANCH_POLICY", .request), ("REL_APPROVALS_BYPASSED", .request),
  ("REL_CO_DISCLOSED_GRANT", .home),
  ("HOST_DECLARATION", .request), ("HOST_EXECUTION_STOPPED", .request),
  ("HOST_UNSUPPORTED", .request), ("HOST_UNDECLARED", .request), ("HOST_CURSOR", .request),
  ("HOST_STEP_UP_REQUIRED", .shown), ("HOST_UNDECLARED_WRITE", .request),
  ("HOST_FORMULA_REFUSED", .request), ("HOST_OUTSIDE_FOOTPRINT", .request),
  ("HOST_UNDECLARED_EFFECT", .request), ("HOST_INVALID_REPORT", .request),
  ("HOST_LIVE_CLOSED", .request), ("HOST_IDEMPOTENCY_UNKNOWN", .shown),
  ("HOST_NOT_EXECUTED", .shown), ("HOST_RELEASE_UNAVAILABLE", .request),
  ("REL_RELEASE_UNAVAILABLE", .request),
  ("HOST_ACCESS_DENIED", .request), ("HOST_UNCONFINED_READ", .request),
  ("MERGE_DUPLICATE_PLAN_SUBJECT", .request), ("MERGE_MALFORMED_PLAN_DIGEST", .request),
  -- The home as a whole.
  ("REL_IDENTITY", .home), ("REL_TIME_UNAVAILABLE", .home), ("REL_DECISION_UNAVAILABLE", .home),
  ("REL_CORRUPT", .home), ("REL_HOME_CLOSED", .home), ("REL_POISONED", .home),
  ("REL_CORRUPT_BLOB", .home), ("REL_UPLOAD_FINISHED", .home),
  ("HOST_PRODUCER_UNREGISTERED", .home), ("MERGE_HISTORY_UNAVAILABLE", .home),
  -- The home's storage, which names no row.
  ("STORE_ARCHIVE_BEHIND", .home), ("STORE_ARCHIVE_DIVERGED", .home),
  ("STORE_ARCHIVE_LIMIT", .home), ("STORE_ARCHIVE_PRESSURE", .home),
  ("STORE_ARCHIVE_STATE", .home), ("STORE_BACKUP_INDETERMINATE", .home),
  ("STORE_BLOB_MISSING", .home), ("STORE_BUDGET_EXCEEDED", .home),
  ("STORE_CACHE_SATURATED", .home), ("STORE_CHECKPOINT_AHEAD", .home),
  ("STORE_CHECKPOINT_BEHIND", .home), ("STORE_CHUNK_CORRUPT", .home), ("STORE_CORRUPT", .home),
  ("STORE_CRASHED", .home), ("STORE_DIRECTORY_OCCUPIED", .home), ("STORE_EXHAUSTED", .home),
  ("STORE_FOREIGN_COMMIT", .home), ("STORE_FOREIGN_HOME", .home),
  ("STORE_FULL_SYNC_UNAVAILABLE", .home), ("STORE_INVALID_CONFIG", .home),
  ("STORE_INVALID_NAME", .home), ("STORE_LEASE_BUSY", .home), ("STORE_LEASE_MISSING", .home),
  ("STORE_MEDIA", .home), ("STORE_NOT_FOUND", .home), ("STORE_OUTSIDE_COVERAGE", .home),
  ("STORE_PAGE_MISSING", .home), ("STORE_PIN_REFUSED", .home), ("STORE_POISONED", .home),
  ("STORE_REPLICA_ROLE", .home), ("STORE_SEED_OVER_HISTORY", .home),
  ("STORE_SEEK_BEFORE_START", .home), ("STORE_STALE_GENERATION", .home),
  ("STORE_TOO_LARGE", .home), ("STORE_WRITER_LOCKED", .home),
  -- A branch the caller entered.
  ("REL_UNKNOWN_BRANCH", .branch), ("REL_UNKNOWN_COMMIT", .branch),
  ("REL_SNAPSHOT_STALE", .branch), ("REL_CONFLICT_REWOUND", .branch),
  ("REL_CONFLICT_BRANCH_GONE", .branch), ("REL_HEAD_MOVED", .branch), ("REL_TAG_MOVED", .branch),
  ("REL_NOTHING_TO_UNDO", .branch), ("REL_NOTHING_TO_REDO", .branch),
  ("REL_GESTURE_ACTIVE", .branch), ("REL_NOT_A_GESTURE", .branch),
  ("REL_MERGE_PLAN_CHANGED", .branch), ("REL_EFFECT_POSTURE", .branch),
  ("REL_BRANCH_NEEDS_RECONCILIATION", .branch),
  ("HOST_CONTENDED", .branch), ("HOST_UNKNOWN_BOOKMARK", .branch), ("HOST_GESTURE_OPEN", .branch),
  ("HOST_SPECULATIVE_EFFECT", .branch), ("HOST_SNAPSHOT_STALE", .branch),
  ("HOST_SPECULATIVE_BRANCH", .branch),
  ("MERGE_WALK_BUDGET_EXHAUSTED", .branch), ("MERGE_NO_COMMON_ANCESTOR", .branch),
  -- What the caller is shown.
  ("REL_UNKNOWN_NAME", .shown), ("REL_NAMING", .shown), ("REL_EFFECT_CANNOT_REWIND", .shown),
  ("REL_EFFECT_ALREADY_SENT", .shown), ("REL_LEASE_CHANGED", .shown),
  ("REL_OBSERVATION_UNAVAILABLE", .shown), ("HOST_OBSERVATION_UNAVAILABLE", .shown),
  ("HOST_NOT_FOUND", .shown), ("HOST_WITHHELD", .shown),
  ("MERGE_COUNTER_OUT_OF_RANGE", .shown), ("MERGE_FOREIGN_COUNTER_EVENTS", .shown),
  -- The operating process.
  ("REL_UNKNOWN_EFFECT", .operator), ("REL_STALE_CLAIM", .operator),
  ("REL_EFFECT_STATE", .operator), ("REL_EFFECT_PIN_MISMATCH", .operator),
  ("REL_EFFECT_DISPATCH_HELD", .operator), ("REL_HOLDERS_REMAIN", .operator),
  ("REL_SPECULATIVE_BRANCHES", .operator), ("REL_ENVIRONMENT_FORK_SHARES_HOME", .operator),
  -- A gate's published tag.
  ("REL_GATE_REFUSED", .published)]

/-- Whatever an adjudicated code's check is decided from, it is one basis the
theorems above cover, or the code is an operator's or a published gate's. -/
theorem every_safe_code_has_a_basis :
    ∀ e ∈ adjudicated, e.2.basis.isSome = true ∨ e.2 = .operator ∨ e.2 = .published := by
  intro e _
  cases e.2 <;> simp [Ruling.basis]

end RefusalNonInterference
