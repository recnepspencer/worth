import RefusalNonInterference.Checks

/-! Assumptions & Code-Path Map
The safe codes in crates/worth-store/src/error.rs are checked against adjudicated
by crates/worth-store/tests/suite/refusal_specs.rs. The table rules on disclosure,
not on whether a durable artifact actually has the format its marker claims.

Rust witnesses:
  crates/worth-query-runtime/tests/suite/refusal_rulings.rs::every_safe_code_of_the_front_door_is_ruled_on
  crates/worth-store/tests/suite/refusal_specs.rs::every_storage_refusal_is_s8_safe_and_ruled_on
  crates/worth-home/tests/suite/refusal_twins.rs::a_revert_answers_as_the_refusal_model_says
  crates/worth-home/tests/suite/refusal_twins.rs::retiring_a_name_answers_as_the_refusal_model_says
  crates/worth-home/tests/suite/refusal_twins/names.rs::minting_a_name_answers_as_the_refusal_model_says
  crates/worth-relational/tests/suite/refusal_specs.rs::a_gate_refusal_is_safe_only_under_a_declared_public_reason
-/

namespace RefusalNonInterference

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
  ("HOST_DERIVED_WRITE", .request),
  ("HOST_FORMULA_REFUSED", .request), ("HOST_OUTSIDE_FOOTPRINT", .request),
  ("HOST_UNDECLARED_EFFECT", .request), ("HOST_INVALID_REPORT", .request),
  ("HOST_LIVE_CLOSED", .request), ("HOST_IDEMPOTENCY_UNKNOWN", .shown),
  ("HOST_IDEMPOTENCY_CONFLICT", .shown), ("HOST_IN_FLIGHT", .shown), ("HOST_RELEASE_UNAVAILABLE", .request),
  ("REL_RELEASE_UNAVAILABLE", .request),
  ("HOST_ACCESS_DENIED", .request), ("HOST_UNCONFINED_READ", .request),
  ("MERGE_DUPLICATE_PLAN_SUBJECT", .request), ("MERGE_MALFORMED_PLAN_DIGEST", .request),
  -- The home as a whole.
  ("REL_IDENTITY", .home), ("REL_TIME_UNAVAILABLE", .home), ("REL_DECISION_UNAVAILABLE", .home),
  ("REL_CORRUPT", .home), ("REL_HOME_CLOSED", .home), ("REL_POISONED", .home),
  ("REL_CORRUPT_BLOB", .home), ("REL_UPLOAD_FINISHED", .home),
  ("HOST_PRODUCER_UNREGISTERED", .home), ("HOST_RECIPE_BINDING", .home),
  ("MERGE_HISTORY_UNAVAILABLE", .home),
  -- The home's storage, which names no row.
  ("STORE_ARCHIVE_BEHIND", .home), ("STORE_ARCHIVE_DIVERGED", .home),
  ("STORE_ARCHIVE_LIMIT", .home), ("STORE_ARCHIVE_PRESSURE", .home),
  ("STORE_ARCHIVE_STATE", .home), ("STORE_BACKUP_INDETERMINATE", .home),
  ("STORE_BLOB_MISSING", .home), ("STORE_BUDGET_EXCEEDED", .home),
  ("STORE_CACHE_SATURATED", .home), ("STORE_CHECKPOINT_AHEAD", .home),
  ("STORE_CHECKPOINT_BEHIND", .home), ("STORE_CHUNK_CORRUPT", .home), ("STORE_CORRUPT", .home),
  ("STORE_UNSUPPORTED_FORMAT", .home),
  ("STORE_CRASHED", .home), ("STORE_DIRECTORY_OCCUPIED", .home), ("STORE_EXHAUSTED", .home),
  ("STORE_FOREIGN_COMMIT", .home), ("STORE_FOREIGN_HOME", .home),
  ("STORE_FULL_SYNC_UNAVAILABLE", .home), ("STORE_INVALID_CONFIG", .home),
  ("STORE_INVALID_NAME", .home), ("STORE_LEASE_BUSY", .home), ("STORE_LEASE_MISSING", .home),
  ("STORE_MEDIA", .home), ("STORE_NOT_FOUND", .home), ("STORE_OUTSIDE_COVERAGE", .home),
  ("STORE_PAGE_MISSING", .home), ("STORE_PIN_REFUSED", .home), ("STORE_POISONED", .home),
  ("STORE_READ_ONLY_SNAPSHOT", .home), ("STORE_REPLICA_ROLE", .home),
  ("STORE_SEED_OVER_HISTORY", .home),
  ("STORE_SEEK_BEFORE_START", .home), ("STORE_STALE_GENERATION", .home),
  ("STORE_TOO_LARGE", .home), ("STORE_WRITER_LOCKED", .home),
  -- A branch the caller entered.
  ("REL_UNKNOWN_BRANCH", .branch), ("REL_UNKNOWN_COMMIT", .branch),
  ("REL_SNAPSHOT_STALE", .branch), ("REL_CONFLICT_REWOUND", .branch),
  ("REL_CONTENDED", .branch),
  ("REL_CONFLICT_BRANCH_GONE", .branch), ("REL_HEAD_MOVED", .branch), ("REL_TAG_MOVED", .branch),
  ("REL_NOTHING_TO_UNDO", .branch), ("REL_NOTHING_TO_REDO", .branch),
  ("REL_GESTURE_ACTIVE", .branch), ("REL_NOT_A_GESTURE", .branch),
  ("REL_MERGE_PLAN_CHANGED", .branch), ("REL_EFFECT_POSTURE", .branch),
  ("REL_BRANCH_NEEDS_RECONCILIATION", .branch),
  ("HOST_CONTENDED", .branch), ("HOST_UNKNOWN_BOOKMARK", .branch),
  ("HOST_SPECULATIVE_EFFECT", .branch), ("HOST_SNAPSHOT_STALE", .branch),
  ("HOST_SPECULATIVE_BRANCH", .branch),
  ("MERGE_WALK_BUDGET_EXHAUSTED", .branch), ("MERGE_NO_COMMON_ANCESTOR", .branch),
  -- What the caller is shown.
  ("REL_FROZEN", .shown), ("REL_REDUCTION_WITHHELD", .shown),
  ("REL_UNKNOWN_NAME", .shown), ("REL_NAMING", .shown), ("REL_EFFECT_CANNOT_REWIND", .shown),
  ("REL_EFFECT_ALREADY_SENT", .shown), ("REL_LEASE_CHANGED", .shown),
  ("REL_OBSERVATION_UNAVAILABLE", .shown), ("HOST_OBSERVATION_UNAVAILABLE", .shown),
  ("HOST_NOT_FOUND", .shown), ("HOST_WITHHELD", .shown), ("HOST_ANSWER_REFUSED", .shown),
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
