import RefusalNonInterference.Core

/-! Assumptions & Code-Path Map
Replay checks custody after reads in crates/worth-home/src/replay.rs. Naming
checks disclosure in crates/worth-relational/src/naming/visibility.rs. The replay
and naming theorems rely on the assumptions and counterexamples mapped in Core.

Rust witnesses:
  crates/worth-home/tests/suite/refusal_twins.rs::retiring_a_name_answers_as_the_refusal_model_says
  crates/worth-home/tests/suite/refusal_twins/names.rs::minting_a_name_answers_as_the_refusal_model_says
-/

namespace RefusalNonInterference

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

end RefusalNonInterference
