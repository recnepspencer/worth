/-
Checkpoint advancement consults the retained exact cadence inspection before
walking the uncovered journal entries.

Mirrors (worth-store-application `checkpoint/`)
  cadence.rs              `inspect`                       -> `inspectM`
  cadence/memo.rs         `CadenceMemo::after_inspection`,
                          `CadenceMemo::proves_not_due`   -> `memoOf`, `provesNotDue`
  operation.rs            `after_advancement`             -> `advanceM`
  (master `217dfeb0cd`)   `after_advancement`             -> `advanceWalkM`

Background upkeep wakes on two causes: a checkpoint that may be due, and a
WAL-first committed backlog at its soft bound. A backlog wake skipped the
commit-side memo check by design (the backlog must drain), but the upkeep
cycle then ran `after_advancement`, which always re-inspected: it read the
header of every uncovered entry of every checkpoint journal. Uncovered
entries accumulate until a checkpoint covers them (4,096 entries or 64 MiB
by default), so each drain cost O(entries since the last checkpoint): in the
`--release` parity probe each walk grew to 112 ms and 33,388 routing-block
loads by commit 640, every ~24 commits. Now advancement first asks the
retained memo, exactly as the commit side does, and walks only when the memo
cannot prove the answer.

A journal is its covered position and the payload bytes of every entry it
holds (`entries.length` is its head). The memo is the coverage, per-journal
uncovered bytes and per-journal growth tallies of a complete not-due
inspection. Journals only grow while their coverage stays put; growth is the
journal's total payload. The home trigger (idempotency budget, retention,
WAL bytes) is request-free and evaluated identically by both; it is a
parameter here.

  * `memo_proves_inspection_not_due`: a memo taken from a complete not-due
    inspection, over journals that only grew since, proves not due only when
    the walk reports not due;
  * `advance_eq_walk`: advancement answers exactly as the superseded
    always-walking advancement, whenever the memo was taken that way;
  * `stale_coverage_proves_nothing`, `count_crossing_proves_nothing`,
    `payload_crossing_proves_nothing`: moved coverage, a count trigger or a
    payload crossing never lets the memo answer (fail closed);
  * `advance_steps_bounded`: when the memo answers, advancement takes one step
    per journal however many entries are uncovered;
    `walk_steps_grow`: the superseded advancement visits every uncovered entry;
  * `vector_*`: the scenario replayed by
    `a_retained_not_due_inspection_answers_advancement_without_journal_reads`;
  * `mutant_growth_blind_memo_is_caught`: a memo that ignores growth since its
    inspection answers not due across a payload crossing.
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/operation.rs:255-297 sha256:7dc9d4e665161e7cd3d9de51e43c8ad9d59b44129d2abbcaa413ec1ea6140738
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/cadence.rs:25-108 sha256:3cd88d6967cf6509017a0fd8f4d25bf6a8b26deed8b05d31db2d471283acb94d
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/cadence/memo.rs:21-82 sha256:350050e455e788acb9a49032dfd2fe5d06d59ff58261290f19f8daff3003e0b4

namespace CadenceMemoUpkeep

structure Journal where
  covered : Nat
  entries : List Nat
deriving DecidableEq, Repr

def sum : List Nat → Nat
  | [] => 0
  | x :: xs => x + sum xs

def head (j : Journal) : Nat := j.entries.length
def uncoveredBytes (j : Journal) : Nat := sum (j.entries.drop j.covered)
def uncoveredCount (j : Journal) : Nat := head j - j.covered
def growth (j : Journal) : Nat := sum j.entries

def totalUncovered : List Journal → Nat
  | [] => 0
  | j :: js => uncoveredBytes j + totalUncovered js

def totalCount : List Journal → Nat
  | [] => 0
  | j :: js => uncoveredCount j + totalCount js

def countDue (entriesLimit : Nat) : List Journal → Bool
  | [] => false
  | j :: js => decide (entriesLimit ≤ uncoveredCount j) || countDue entriesLimit js

/-- `cadence::inspect`: due on the home trigger or any count trigger without
reading an entry; otherwise due when the uncovered payload reaches the
limit. -/
def inspectDue (home : Bool) (entriesLimit payloadLimit : Nat) (js : List Journal) : Bool :=
  home || countDue entriesLimit js || decide (payloadLimit ≤ totalUncovered js)

/-- The memo of one complete not-due inspection. -/
structure Memo where
  covered : List Nat
  uncovered : Nat
  growth : List Nat
deriving DecidableEq, Repr

def memoOf (js : List Journal) : Memo :=
  ⟨js.map (·.covered), totalUncovered js, js.map growth⟩

def growthSince : List Nat → List Journal → Nat
  | g :: gs, j :: js => (growth j - g) + growthSince gs js
  | _, _ => 0

/-- `proves_not_due`: same coverage, no home or count trigger, and the
memo's uncovered bytes plus growth since stay below the limit. -/
def provesNotDue (home : Bool) (entriesLimit payloadLimit : Nat) (m : Memo)
    (js : List Journal) : Bool :=
  decide (js.map (·.covered) = m.covered) && !home && !countDue entriesLimit js &&
    decide (m.uncovered + growthSince m.growth js < payloadLimit)

/-- Journals `after` hold `before`'s entries and possibly more, at the same
coverage, which never exceeds the earlier head. -/
inductive Grew : List Journal → List Journal → Prop
  | nil : Grew [] []
  | cons (j : Journal) (extra : List Nat) {js ks : List Journal} :
      j.covered ≤ j.entries.length → Grew js ks →
      Grew (j :: js) (⟨j.covered, j.entries ++ extra⟩ :: ks)

theorem sum_append (a b : List Nat) : sum (a ++ b) = sum a + sum b := by
  induction a with
  | nil => simp [sum]
  | cons x xs ih => simp [sum, ih]; omega

theorem drop_append_le (a b : List Nat) (n : Nat) (h : n ≤ a.length) :
    (a ++ b).drop n = a.drop n ++ b := by
  induction a generalizing n with
  | nil => simp at h; subst h; rfl
  | cons x xs ih =>
    cases n with
    | zero => rfl
    | succ n => simp [ih n (by simp at h; omega)]

theorem grew_uncovered (before after : List Journal) (h : Grew before after) :
    totalUncovered after =
      totalUncovered before + growthSince (before.map growth) after := by
  induction h with
  | nil => rfl
  | cons j extra hle _ ih =>
    simp only [totalUncovered, uncoveredBytes, growthSince, List.map, growth]
    rw [drop_append_le _ _ _ hle, sum_append, sum_append, ih]
    omega

theorem grew_covered (before after : List Journal) (h : Grew before after) :
    after.map (·.covered) = before.map (·.covered) := by
  induction h with
  | nil => rfl
  | cons j extra _ _ ih => simp [ih]

/-! ## Soundness and equivalence -/

theorem memo_proves_inspection_not_due (home : Bool) (entriesLimit payloadLimit : Nat)
    (before after : List Journal) (hg : Grew before after)
    (hp : provesNotDue home entriesLimit payloadLimit (memoOf before) after = true) :
    inspectDue home entriesLimit payloadLimit after = false := by
  unfold provesNotDue memoOf at hp
  simp only [Bool.and_eq_true, Bool.not_eq_true'] at hp
  obtain ⟨⟨⟨_, hhome⟩, hcount⟩, hbytes⟩ := hp
  have hb : totalUncovered before + growthSince (before.map growth) after < payloadLimit :=
    of_decide_eq_true hbytes
  have hu := grew_uncovered before after hg
  unfold inspectDue
  rw [hhome, hcount]
  simp only [Bool.false_or, decide_eq_false_iff_not]
  omega

structure TimeM (α : Type) where
  val : α
  steps : Nat

/-- The superseded advancement: counts per journal, then, unless a trigger
fires on counts, one header read per uncovered entry. -/
def advanceWalkM (home : Bool) (entriesLimit payloadLimit : Nat) (js : List Journal) :
    TimeM Bool :=
  if home || countDue entriesLimit js then ⟨true, js.length⟩
  else ⟨decide (payloadLimit ≤ totalUncovered js), js.length + totalCount js⟩

/-- `after_advancement`: the memo first (one growth tally per journal), the
walk only when the memo proves nothing. -/
def advanceM (home : Bool) (entriesLimit payloadLimit : Nat) (m : Memo) (js : List Journal) :
    TimeM Bool :=
  if provesNotDue home entriesLimit payloadLimit m js then ⟨false, js.length⟩
  else advanceWalkM home entriesLimit payloadLimit js

theorem walk_val (home : Bool) (entriesLimit payloadLimit : Nat) (js : List Journal) :
    (advanceWalkM home entriesLimit payloadLimit js).val =
      inspectDue home entriesLimit payloadLimit js := by
  unfold advanceWalkM inspectDue
  split <;> simp_all

theorem advance_eq_walk (home : Bool) (entriesLimit payloadLimit : Nat)
    (before after : List Journal) (hg : Grew before after) :
    (advanceM home entriesLimit payloadLimit (memoOf before) after).val =
      (advanceWalkM home entriesLimit payloadLimit after).val := by
  unfold advanceM
  split
  · rename_i hp
    rw [walk_val, memo_proves_inspection_not_due home entriesLimit payloadLimit before after hg hp]
  · rfl

/-! ## Fail-closed refusals -/

theorem stale_coverage_proves_nothing (home : Bool) (entriesLimit payloadLimit : Nat)
    (m : Memo) (js : List Journal) (h : js.map (·.covered) ≠ m.covered) :
    provesNotDue home entriesLimit payloadLimit m js = false := by
  simp [provesNotDue, h]

theorem count_crossing_proves_nothing (home : Bool) (entriesLimit payloadLimit : Nat)
    (m : Memo) (js : List Journal) (h : countDue entriesLimit js = true) :
    provesNotDue home entriesLimit payloadLimit m js = false := by
  simp [provesNotDue, h]

theorem payload_crossing_proves_nothing (home : Bool) (entriesLimit payloadLimit : Nat)
    (m : Memo) (js : List Journal) (h : payloadLimit ≤ m.uncovered + growthSince m.growth js) :
    provesNotDue home entriesLimit payloadLimit m js = false := by
  simp only [provesNotDue, Bool.and_eq_false_iff, decide_eq_false_iff_not]
  right; omega

/-! ## Step bounds -/

theorem advance_steps_bounded (home : Bool) (entriesLimit payloadLimit : Nat) (m : Memo)
    (js : List Journal) (hp : provesNotDue home entriesLimit payloadLimit m js = true) :
    (advanceM home entriesLimit payloadLimit m js).steps = js.length := by
  simp [advanceM, hp]

theorem walk_steps_grow (home : Bool) (entriesLimit payloadLimit : Nat) (js : List Journal)
    (h : (home || countDue entriesLimit js) = false) :
    (advanceWalkM home entriesLimit payloadLimit js).steps = js.length + totalCount js := by
  simp [advanceWalkM, h]

/-! ## Conformance vectors

The court checkpoints, commits four native commits (one canonical-commit
entry each), inspects (retaining the memo), commits a fifth and advances:
the memo answers with no entry read. The same memo under a one-entry trigger
answers nothing and the checkpoint runs. Five journals; only the canonical
commit journal grows. -/

def quiet : Journal := ⟨0, []⟩
def canonical (n : Nat) : Journal := ⟨0, List.replicate n 3000⟩
def home4 : List Journal := [canonical 4, quiet, quiet, quiet, quiet]
def home5 : List Journal := [canonical 5, quiet, quiet, quiet, quiet]
def unbounded : Nat := 1000000000

theorem vector_grew : Grew home4 home5 := by
  have hq : Grew [quiet, quiet, quiet, quiet] [quiet, quiet, quiet, quiet] :=
    .cons quiet [] (by decide) (.cons quiet [] (by decide)
      (.cons quiet [] (by decide) (.cons quiet [] (by decide) .nil)))
  have h := Grew.cons (canonical 4) [3000] (by decide) hq
  simpa [home4, home5, canonical, quiet] using h

theorem vector_inspection_walks_every_entry :
    (advanceWalkM false unbounded unbounded home4).steps = 5 + 4 := by decide

theorem vector_memo_answers_without_reads :
    (advanceM false unbounded unbounded (memoOf home4) home5).val = false ∧
      (advanceM false unbounded unbounded (memoOf home4) home5).steps = 5 := by decide

theorem vector_one_entry_trigger_checkpoints :
    (advanceM false 1 unbounded (memoOf home4) home5).val = true := by decide

/-! ## Mutant -/

/-- Answers from the memo's bytes alone, ignoring growth since. -/
def provesNotDueGrowthBlind (home : Bool) (entriesLimit payloadLimit : Nat) (m : Memo)
    (js : List Journal) : Bool :=
  decide (js.map (·.covered) = m.covered) && !home && !countDue entriesLimit js &&
    decide (m.uncovered < payloadLimit)

theorem mutant_growth_blind_memo_is_caught :
    provesNotDueGrowthBlind false unbounded 14000 (memoOf home4) home5 = true ∧
      inspectDue false unbounded 14000 home5 = true := by decide

end CadenceMemoUpkeep
