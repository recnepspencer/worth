import ReclamationSafety

/-!
# The live set names every blob a home can still show

Collection deletes what the live set does not name, so
`ReclamationSafety.live_objects_survive` is worth what the live set covers.
This models how a home traces it: what its home rows, held snapshots,
unfinished publications and branch heads' derived state hold directly, and
what every commit wrote or settled that can be walked to from a branch, a
redo tip, a tag, a held snapshot or an unfinished publication.

A field is traced as it is stored. A `Bytes` or `Text` field too long to
stay in its row is the blob that holds its bytes, and what a producer settled
is traced where it is kept, whether or not a row ever took it.

`a_needed_blob_is_never_collected` is the claim, over every version a commit
in that history shows. `the_live_set_names_only_what_is_held` is the other
half: a blob nothing holds is not kept by the trace.
`spilled_column_gc_composition` and
`unreachable_spilled_blob_reclaimed_within_budget` are both halves for long
fields, through the store's own pass.
-/

/- Assumptions & Code-Path Map
System guarantee: `the_live_set_covers_every_version`,
`a_needed_blob_is_never_collected`, `a_needed_chunk_is_never_collected`,
`the_live_set_names_only_what_is_held`, `spilled_column_gc_composition` and
`unreachable_spilled_blob_reclaimed_within_budget`.

Assumptions:
  A1 A commit logs every row its snapshot changes against its first parent,
     producer outputs included, and the first commit is empty. So a version is
     its first parent's rows under its own writes: `Version`.
  A2 A logged commit never changes, so the walks over the root, the cut and
     the latest graph are one walk: `walk` in
     crates/worth-home/src/blob_gc.rs shares one `seen` set across them.
  A3 The publications not yet in the traced root are the pending ones and the
     suffix the checkpoint respliced: `reclaim_blobs`
     (crates/worth-home/src/blob_gc/reclaim.rs) reads the first under the writer lock
     and the second as the checkpoint lands. `unfinished` is both. What such
     a publication settled is its commit's `derivedDelta`: `direct` and
     `staged` (crates/worth-home/src/blob_gc.rs) mark it from the delta
     itself, before the graph they walk holds the node.
  A4 A held snapshot reads branch rows at its commit, and of the home rows
     only the records: `Records` in
     crates/worth-relational/src/rows/key.rs.
  A5 A blob written to the store and referenced by no publication yet is
     young, or held by a lease, and the store keeps it:
     ReclamationSafety.lean.
  A6 A value holds a blob only when it is one: `held_blob`
     (crates/worth-value/src/value.rs), whose match names every kind.
     `kindVector`. A stored field holds that blob, or the one holding its own
     bytes: `held_blob` (crates/worth-relational/src/rows/spill.rs), read for
     every field of a cell by `held_blobs`
     (crates/worth-relational/src/rows/cell.rs). `storedValueVector`.
  A7 A long field is its blob from the moment it enters a row, and the bytes
     are stored before the commit naming them is logged: `disposition`
     (crates/worth-relational/src/rows/spill.rs) and `keep_spills`
     (crates/worth-relational/src/commit/spills.rs). Its identity is a
     collision-free hash of its bytes, so one blob is one content.
  A8 What a producer settled is kept in two places, and nowhere else outside
     the rows: the delta of the commit that settled it and the derived state
     of each branch head. `held_blobs` and `settled_cells`
     (crates/worth-relational/src/derived/blobs.rs) name every cell of both,
     the value, its anchor and the rows it emitted.

Modeled Rust paths:
  - crates/worth-home/src/blob_gc.rs (`trace`, `collect`, `home_row`, `staged`,
    `walk`, `mark`, `direct`)
  - crates/worth-home/src/blob_gc/reclaim.rs (`reclaim_blobs`)
  - crates/worth-value/src/value.rs (`held_blob`)
  - crates/worth-relational/src/rows/spill.rs (`held_blob`)
  - crates/worth-relational/src/rows/cell.rs (`held_blobs`)
  - crates/worth-relational/src/derived/blobs.rs (`held_blobs`)

Unmodeled Rust paths:
  - A commit the graph does not hold, or a row that does not decode, refuses
    the pass before anything is deleted. Here `trace` answers none, as it
    does when `fuel`, which production has no need of, runs out.
  - Backups and archives trace the same roots and count uploads apart:
    crates/worth-home/src/inventory.rs.
  - Whether a spilled field's bytes are in memory. The trace reads the
    reference alone, so a home reopened cold traces what a warm one does.

Conformance: crates/worth-home/tests/suite/blob_live_set.rs replays
  `keptVector` and the homes of `storedValueVector`. A producer's long output
  is taken by its row there, so that replay checks what is kept and not which
  root kept it: `a_settled_output_is_a_root` tells the roots apart.
  crates/worth-relational/tests/suite/stored_value_conformance.rs replays its
  kinds. crates/worth-home/tests/suite/blob_live_set/readable_versions.rs
  compares what collection leaves with every version random work can still
  show. crates/worth-value/tests/suite/shared_values.rs replays `kindVector`.
  crates/worth-home/tests/suite/blob_retention.rs holds a publication open
  across the cut.

Rust witnesses:
  crates/worth-home/tests/suite/blob_live_set.rs::collection_keeps_long_fields_and_settled_outputs_until_their_branch_is_deleted
  crates/worth-home/tests/suite/blob_live_set.rs::collection_leaves_the_blobs_the_lean_model_says_are_held
  crates/worth-relational/tests/suite/stored_value_conformance.rs::a_stored_field_holds_a_blob_only_as_a_blob_or_as_a_long_field
  crates/worth-home/tests/suite/blob_live_set/readable_versions.rs::every_version_a_home_can_show_still_reads_after_collection
  crates/worth-value/tests/suite/shared_values.rs::only_a_blob_value_keeps_a_blob_alive
  crates/worth-home/tests/suite/blob_retention.rs::a_write_after_the_checkpoint_cut_preserves_new_references_without_stalling_collection
-/

namespace BlobLiveSet

/-! ## What holds a blob -/

/-- Every kind a value can be, in the order of its tag. -/
inductive Value
  | bool | int | uint | float | decimal | bigInt | text | bytes | date | timestamp | entity | name
  | blob (id : Nat)
  | secret | stamp
deriving Repr, DecidableEq

def heldBlob : Value → Option Nat
  | .blob id => some id
  | .bool | .int | .uint | .float | .decimal | .bigInt | .text | .bytes | .date | .timestamp
  | .entity | .name | .secret | .stamp => none

/-- A field as a row stores it: the value, or the blob holding the bytes of
a `Bytes` or `Text` field too long to stay in the row. -/
inductive StoredValue
  | inline (v : Value)
  | spilledBytes (id : Nat)
  | spilledText (id : Nat)
deriving Repr, DecidableEq

def StoredValue.heldBlob : StoredValue → Option Nat
  | .inline v => BlobLiveSet.heldBlob v
  | .spilledBytes id => some id
  | .spilledText id => some id

/-- What a stored field keeps, said apart from the function that traces it. -/
inductive StoredValue.Holds : StoredValue → Nat → Prop
  | blob (id : Nat) : Holds (.inline (.blob id)) id
  | bytes (id : Nat) : Holds (.spilledBytes id) id
  | text (id : Nat) : Holds (.spilledText id) id

abbrev StoredCell := List StoredValue

def held (cell : StoredCell) : List Nat := cell.filterMap StoredValue.heldBlob

/-- One of the cell's fields keeps `blob`. -/
def Carries (cell : StoredCell) (blob : Nat) : Prop := ∃ v ∈ cell, v.Holds blob

/-- A long field of the cell has its bytes in `blob`. -/
def Spills (cell : StoredCell) (blob : Nat) : Prop :=
  .spilledBytes blob ∈ cell ∨ .spilledText blob ∈ cell

/-- One logged row: its key and what it holds after, or a deletion. -/
structure Write where
  key : Nat
  after : Option StoredCell
deriving Repr, DecidableEq

def writesHeld (writes : List Write) : List Nat :=
  writes.flatMap fun w => (w.after.map held).getD []

/-- A commit's node. `derivedDelta` is what its producers settled, before and
after, whether or not a row ever took the output. -/
structure Commit where
  parents : List Nat
  writes : List Write
  derivedDelta : List StoredCell
deriving Repr, DecidableEq

def commitHeld (node : Commit) : List Nat :=
  writesHeld node.writes ++ node.derivedDelta.flatMap held

abbrev Graph := Nat → Option Commit

/-- A home row. A tag holds a commit; any other row holds its cell. -/
inductive HomeRow
  | tag (commit : Nat)
  | row (cell : StoredCell)
deriving Repr, DecidableEq

def HomeRow.held : HomeRow → List Nat
  | .tag _ => []
  | .row cell => BlobLiveSet.held cell

def HomeRow.tagged : HomeRow → Option Nat
  | .tag commit => some commit
  | .row _ => none

/-- A branch. `coldParts` is the derived state its head settled: every
output, the ones no row holds among them. -/
structure Branch where
  head : Nat
  redo : Option Nat
  coldParts : List StoredCell
deriving Repr, DecidableEq

/-- A snapshot a reader holds: the commit it reads, and the records. -/
structure Pin where
  commit : Option Nat
  records : List StoredCell
deriving Repr, DecidableEq

/-- A publication the traced root does not show yet. `effects` are the blobs
its effects send. -/
structure Staged where
  commit : Option Nat
  home : List HomeRow
  effects : List Nat
deriving Repr, DecidableEq

structure Home where
  graph : Graph
  branches : List Branch
  home : List HomeRow
  pins : List Pin
  unfinished : List Staged

/-! ## How the home traces it -/

structure Reach where
  seen : List Nat
  live : List Nat

/-- `Reachability::walk`: every parent of every commit, each one once. `none`
when the graph lacks a commit the walk was sent to, or `fuel` ran out. -/
def walk (g : Graph) : Nat → List Nat → Reach → Option Reach
  | _, [], reach => some reach
  | 0, _ :: _, _ => none
  | fuel + 1, commit :: tips, reach =>
    if commit ∈ reach.seen then walk g fuel tips reach else
    match g commit with
    | none => none
    | some node =>
      walk g fuel (node.parents ++ tips) ⟨commit :: reach.seen, commitHeld node ++ reach.live⟩

def branchTips (branches : List Branch) : List Nat :=
  branches.flatMap fun b => b.head :: b.redo.toList

def tips (h : Home) : List Nat :=
  branchTips h.branches ++ h.home.filterMap HomeRow.tagged ++ h.pins.filterMap (·.commit) ++
    h.unfinished.flatMap fun s => s.commit.toList ++ s.home.filterMap HomeRow.tagged

def direct (h : Home) : List Nat :=
  h.home.flatMap HomeRow.held ++ h.pins.flatMap (·.records.flatMap held) ++
    (h.unfinished.flatMap fun s => s.home.flatMap HomeRow.held ++ s.effects) ++
    h.branches.flatMap (·.coldParts.flatMap held)

def trace (fuel : Nat) (h : Home) : Option (List Nat) :=
  (walk h.graph fuel (tips h) ⟨[], direct h⟩).map (·.live)

/-! ## What a home can still show -/

/-- `key` holds `cell` in the version `commit` shows: the commit wrote it, or
its first parent shows it and the commit left it alone. -/
inductive Version (g : Graph) : Nat → Nat → StoredCell → Prop
  | wrote {commit node key cell} :
      g commit = some node → ⟨key, some cell⟩ ∈ node.writes → Version g commit key cell
  | kept {commit node first rest key cell} :
      g commit = some node → node.parents = first :: rest →
      (∀ w ∈ node.writes, w.key ≠ key) → Version g first key cell → Version g commit key cell

/-- `old` is in the history of `new`, through any parent of a merge. -/
inductive Past (g : Graph) : Nat → Nat → Prop
  | here (commit) : Past g commit commit
  | back {old parent commit node} :
      g commit = some node → parent ∈ node.parents → Past g old parent → Past g old commit

/-- What names a commit from outside the graph. -/
inductive Names (h : Home) : Nat → Prop
  | head {b} : b ∈ h.branches → Names h b.head
  | redo {b commit} : b ∈ h.branches → b.redo = some commit → Names h commit
  | tag {commit} : .tag commit ∈ h.home → Names h commit
  | pin {p commit} : p ∈ h.pins → p.commit = some commit → Names h commit
  | landing {s commit} : s ∈ h.unfinished → s.commit = some commit → Names h commit
  | tagging {s commit} : s ∈ h.unfinished → .tag commit ∈ s.home → Names h commit

/-- What holds a blob from outside the graph. -/
inductive Holds (h : Home) : Nat → Prop
  | row {cell blob} : .row cell ∈ h.home → Carries cell blob → Holds h blob
  | record {p cell blob} : p ∈ h.pins → cell ∈ p.records → Carries cell blob → Holds h blob
  | landing {s cell blob} : s ∈ h.unfinished → .row cell ∈ s.home → Carries cell blob → Holds h blob
  | sending {s blob} : s ∈ h.unfinished → blob ∈ s.effects → Holds h blob
  | settled {b cell blob} : b ∈ h.branches → cell ∈ b.coldParts → Carries cell blob → Holds h blob

/-- A blob some reader, undo, redo, replay or recovery could still ask for. -/
inductive Needs (h : Home) (blob : Nat) : Prop
  | held : Holds h blob → Needs h blob
  | shown {named old key cell} :
      Names h named → Past h.graph old named → Version h.graph old key cell →
      Carries cell blob → Needs h blob
  | produced {named old node cell} :
      Names h named → Past h.graph old named → h.graph old = some node →
      cell ∈ node.derivedDelta → Carries cell blob → Needs h blob

theorem mem_held {blob : Nat} {cell : StoredCell} : blob ∈ held cell ↔ Carries cell blob := by
  simp only [held, Carries, List.mem_filterMap]
  constructor
  · rintro ⟨v, mem, is⟩
    refine ⟨v, mem, ?_⟩
    cases v with
    | inline v =>
      cases v with
      | blob id =>
        simp only [StoredValue.heldBlob, heldBlob, Option.some.injEq] at is
        subst is
        exact .blob _
      | _ => simp [StoredValue.heldBlob, heldBlob] at is
    | spilledBytes id =>
      simp only [StoredValue.heldBlob, Option.some.injEq] at is
      subst is
      exact .bytes _
    | spilledText id =>
      simp only [StoredValue.heldBlob, Option.some.injEq] at is
      subst is
      exact .text _
  · rintro ⟨v, mem, holds⟩
    exact ⟨v, mem, by cases holds <;> rfl⟩

theorem spills_carry {cell : StoredCell} {blob : Nat} (spills : Spills cell blob) :
    Carries cell blob := by
  rcases spills with bytes | text
  · exact ⟨_, bytes, .bytes _⟩
  · exact ⟨_, text, .text _⟩

theorem mem_writesHeld {blob : Nat} {writes : List Write} :
    blob ∈ writesHeld writes ↔ ∃ key cell, ⟨key, some cell⟩ ∈ writes ∧ Carries cell blob := by
  simp only [writesHeld, List.mem_flatMap]
  constructor
  · rintro ⟨⟨key, after⟩, mem, is⟩
    cases after with
    | none => simp at is
    | some cell => exact ⟨key, cell, mem, mem_held.mp is⟩
  · rintro ⟨key, cell, mem, is⟩
    exact ⟨_, mem, mem_held.mpr is⟩

theorem mem_commitHeld {blob : Nat} {node : Commit} :
    blob ∈ commitHeld node ↔
      (∃ key cell, ⟨key, some cell⟩ ∈ node.writes ∧ Carries cell blob) ∨
        ∃ cell ∈ node.derivedDelta, Carries cell blob := by
  simp only [commitHeld, List.mem_append, mem_writesHeld, List.mem_flatMap, mem_held]

/-! ## The walk reaches all of a history and nothing else -/

/-- Every commit seen was read, its blobs are live and its parents are seen
or still to visit. -/
def Closed (g : Graph) (tips : List Nat) (reach : Reach) : Prop :=
  ∀ commit ∈ reach.seen, ∃ node, g commit = some node ∧
    (∀ p ∈ node.parents, p ∈ reach.seen ∨ p ∈ tips) ∧
    ∀ blob ∈ commitHeld node, blob ∈ reach.live

theorem walk_closes (g : Graph) : ∀ (fuel : Nat) (tips : List Nat) (reach out : Reach),
    walk g fuel tips reach = some out → Closed g tips reach →
    Closed g [] out ∧ (∀ c ∈ tips, c ∈ out.seen) ∧ (∀ c ∈ reach.seen, c ∈ out.seen) ∧
      ∀ b ∈ reach.live, b ∈ out.live := by
  intro fuel
  induction fuel with
  | zero =>
    intro tips reach out ran closed
    cases tips with
    | nil => simp only [walk, Option.some.injEq] at ran; subst ran; exact ⟨closed, by simp, by simp, by simp⟩
    | cons => simp [walk] at ran
  | succ fuel ih =>
    intro tips reach out ran closed
    cases tips with
    | nil => simp only [walk, Option.some.injEq] at ran; subst ran; exact ⟨closed, by simp, by simp, by simp⟩
    | cons commit tips =>
      simp only [walk] at ran
      split at ran
      · rename_i known
        have shut : Closed g tips reach := by
          intro c mem
          obtain ⟨node, at_, parents, blobs⟩ := closed c mem
          refine ⟨node, at_, fun p hp => ?_, blobs⟩
          rcases parents p hp with seen | waiting
          · exact .inl seen
          · rcases List.mem_cons.mp waiting with rfl | waiting
            · exact .inl known
            · exact .inr waiting
        obtain ⟨done, visited, grew, kept⟩ := ih tips reach out ran shut
        refine ⟨done, fun c mem => ?_, grew, kept⟩
        rcases List.mem_cons.mp mem with rfl | mem
        · exact grew _ known
        · exact visited c mem
      · split at ran
        · simp at ran
        · rename_i node found
          have shut : Closed g (node.parents ++ tips)
              ⟨commit :: reach.seen, commitHeld node ++ reach.live⟩ := by
            intro c mem
            rcases List.mem_cons.mp mem with rfl | mem
            · exact ⟨node, found, fun p hp => .inr (List.mem_append_left _ hp),
                fun b hb => List.mem_append_left _ hb⟩
            · obtain ⟨other, at_, parents, blobs⟩ := closed c mem
              refine ⟨other, at_, fun p hp => ?_, fun b hb => List.mem_append_right _ (blobs b hb)⟩
              rcases parents p hp with seen | waiting
              · exact .inl (List.mem_cons_of_mem _ seen)
              · rcases List.mem_cons.mp waiting with rfl | waiting
                · exact .inl List.mem_cons_self
                · exact .inr (List.mem_append_right _ waiting)
          obtain ⟨done, visited, grew, kept⟩ := ih _ _ out ran shut
          refine ⟨done, fun c mem => ?_, fun c mem => grew c (List.mem_cons_of_mem _ mem),
            fun b hb => kept b (List.mem_append_right _ hb)⟩
          rcases List.mem_cons.mp mem with rfl | mem
          · exact grew _ List.mem_cons_self
          · exact visited c (List.mem_append_right _ mem)

theorem closed_holds_the_past {g : Graph} {reach : Reach} (closed : Closed g [] reach)
    {old new : Nat} (past : Past g old new) : new ∈ reach.seen → old ∈ reach.seen := by
  induction past with
  | here => exact id
  | back at_ parent _ ih =>
    intro seen
    obtain ⟨node, found, parents, _⟩ := closed _ seen
    rw [at_, Option.some.injEq] at found
    subst found
    exact ih ((parents _ parent).resolve_right (by simp))

theorem closed_holds_every_version {g : Graph} {reach : Reach} (closed : Closed g [] reach)
    {commit key : Nat} {cell : StoredCell} (version : Version g commit key cell) :
    commit ∈ reach.seen → ∀ blob, Carries cell blob → blob ∈ reach.live := by
  induction version with
  | wrote at_ wrote =>
    intro seen blob mem
    obtain ⟨node, found, _, blobs⟩ := closed _ seen
    rw [at_, Option.some.injEq] at found
    subst found
    exact blobs blob (mem_commitHeld.mpr (.inl ⟨_, _, wrote, mem⟩))
  | kept at_ parents _ _ ih =>
    intro seen
    obtain ⟨node, found, up, _⟩ := closed _ seen
    rw [at_, Option.some.injEq] at found
    subst found
    exact ih ((up _ (by simp [parents])).resolve_right (by simp))

theorem closed_holds_every_settled_output {g : Graph} {reach : Reach} (closed : Closed g [] reach)
    {commit : Nat} {node : Commit} (at_ : g commit = some node) (seen : commit ∈ reach.seen)
    {cell : StoredCell} (mem : cell ∈ node.derivedDelta) {blob : Nat} (carries : Carries cell blob) :
    blob ∈ reach.live := by
  obtain ⟨other, found, _, blobs⟩ := closed _ seen
  rw [at_, Option.some.injEq] at found
  subst found
  exact blobs blob (mem_commitHeld.mpr (.inr ⟨_, mem, carries⟩))

theorem walk_adds_only_the_past (g : Graph) : ∀ (fuel : Nat) (tips : List Nat) (reach out : Reach),
    walk g fuel tips reach = some out → ∀ b ∈ out.live, b ∈ reach.live ∨
      ∃ tip ∈ tips, ∃ old, Past g old tip ∧ ∃ node, g old = some node ∧ b ∈ commitHeld node := by
  intro fuel
  induction fuel with
  | zero =>
    intro tips reach out ran b mem
    cases tips with
    | nil => simp only [walk, Option.some.injEq] at ran; subst ran; exact .inl mem
    | cons => simp [walk] at ran
  | succ fuel ih =>
    intro tips reach out ran b mem
    cases tips with
    | nil => simp only [walk, Option.some.injEq] at ran; subst ran; exact .inl mem
    | cons commit tips =>
      simp only [walk] at ran
      split at ran
      · rcases ih tips reach out ran b mem with old | ⟨tip, ht, rest⟩
        · exact .inl old
        · exact .inr ⟨tip, List.mem_cons_of_mem _ ht, rest⟩
      · split at ran
        · simp at ran
        · rename_i node found
          rcases ih _ _ out ran b mem with live | ⟨tip, ht, old, past, rest⟩
          · rcases List.mem_append.mp live with wrote | live
            · exact .inr ⟨commit, List.mem_cons_self, commit, .here _, node, found, wrote⟩
            · exact .inl live
          · rcases List.mem_append.mp ht with parent | ht
            · exact .inr ⟨commit, List.mem_cons_self, old, .back found parent past, rest⟩
            · exact .inr ⟨tip, List.mem_cons_of_mem _ ht, old, past, rest⟩

/-! ## The roots are every name and every holder -/

theorem mem_tips {h : Home} {commit : Nat} : commit ∈ tips h ↔ Names h commit := by
  simp only [tips, branchTips, List.mem_append, List.mem_flatMap, List.mem_filterMap,
    List.mem_cons, Option.mem_toList]
  constructor
  · rintro (((⟨b, hb, rfl | redo⟩ | ⟨row, hr, is⟩) | ⟨p, hp, is⟩) | ⟨s, hs, is | ⟨row, hr, is⟩⟩)
    · exact .head hb
    · exact .redo hb redo
    · cases row <;> simp_all [HomeRow.tagged]; exact .tag hr
    · exact .pin hp is
    · exact .landing hs is
    · cases row <;> simp_all [HomeRow.tagged]; exact .tagging hs hr
  · intro named
    cases named with
    | head hb => exact .inl (.inl (.inl ⟨_, hb, .inl rfl⟩))
    | redo hb redo => exact .inl (.inl (.inl ⟨_, hb, .inr redo⟩))
    | tag hr => exact .inl (.inl (.inr ⟨_, hr, rfl⟩))
    | pin hp is => exact .inl (.inr ⟨_, hp, is⟩)
    | landing hs is => exact .inr ⟨_, hs, .inl is⟩
    | tagging hs hr => exact .inr ⟨_, hs, .inr ⟨_, hr, rfl⟩⟩

theorem mem_direct {h : Home} {blob : Nat} : blob ∈ direct h ↔ Holds h blob := by
  simp only [direct, List.mem_append, List.mem_flatMap]
  constructor
  · rintro (((⟨row, hr, is⟩ | ⟨p, hp, cell, hc, is⟩) | ⟨s, hs, ⟨row, hr, is⟩ | sends⟩) |
      ⟨b, hb, cell, hc, is⟩)
    · cases row <;> simp only [HomeRow.held, List.not_mem_nil, mem_held] at is; exact .row hr is
    · exact .record hp hc (mem_held.mp is)
    · cases row <;> simp only [HomeRow.held, List.not_mem_nil, mem_held] at is
      exact .landing hs hr is
    · exact .sending hs sends
    · exact .settled hb hc (mem_held.mp is)
  · intro holds
    cases holds with
    | row hr is => exact .inl (.inl (.inl ⟨_, hr, mem_held.mpr is⟩))
    | record hp hc is => exact .inl (.inl (.inr ⟨_, hp, _, hc, mem_held.mpr is⟩))
    | landing hs hr is => exact .inl (.inr ⟨_, hs, .inl ⟨_, hr, mem_held.mpr is⟩⟩)
    | sending hs sends => exact .inl (.inr ⟨_, hs, .inr sends⟩)
    | settled hb hc is => exact .inr ⟨_, hb, _, hc, mem_held.mpr is⟩

/-! ## The claims -/

/-- Whatever a home can still show is in its live set. -/
theorem the_live_set_covers_every_version {h : Home} {fuel : Nat} {live : List Nat}
    (traced : trace fuel h = some live) {blob : Nat} (needs : Needs h blob) : blob ∈ live := by
  simp only [trace, Option.map_eq_some_iff] at traced
  obtain ⟨out, ran, rfl⟩ := traced
  obtain ⟨closed, visited, _, kept⟩ := walk_closes h.graph fuel _ _ out ran (by simp [Closed])
  cases needs with
  | held holds => exact kept _ (mem_direct.mpr holds)
  | shown named past version mem =>
    exact closed_holds_every_version closed version
      (closed_holds_the_past closed past (visited _ (mem_tips.mpr named))) _ mem
  | produced named past found mem carries =>
    exact closed_holds_every_settled_output closed found
      (closed_holds_the_past closed past (visited _ (mem_tips.mpr named))) mem carries

/-- A blob in the live set is held from outside the graph, or written by a
commit something still names. -/
theorem the_live_set_names_only_what_is_held {h : Home} {fuel : Nat} {live : List Nat}
    (traced : trace fuel h = some live) {blob : Nat} (mem : blob ∈ live) : Needs h blob := by
  simp only [trace, Option.map_eq_some_iff] at traced
  obtain ⟨out, ran, rfl⟩ := traced
  rcases walk_adds_only_the_past h.graph fuel _ _ out ran blob mem with
    holds | ⟨tip, named, old, past, node, found, wrote⟩
  · exact .held (mem_direct.mp holds)
  · rcases mem_commitHeld.mp wrote with ⟨key, cell, wrote, is⟩ | ⟨cell, mem, is⟩
    · exact .shown (mem_tips.mp named) past (.wrote found wrote) is
    · exact .produced (mem_tips.mp named) past found mem is

open ReclamationSafety in
/-- What ReclamationSafety.lean asks of its caller, discharged: a pass given
the traced live set deletes no blob the home can still show. -/
theorem a_needed_blob_is_never_collected {h : Home} {fuel : Nat} (scene : Scene)
    (traced : trace fuel h = some scene.live) (b : Blob) (needs : Needs h b.id) :
    b.id ∉ (collect scene).objects :=
  live_objects_survive scene b (the_live_set_covers_every_version traced needs)

open ReclamationSafety in
/-- Nor any of its bytes. -/
theorem a_needed_chunk_is_never_collected {h : Home} {fuel : Nat} (scene : Scene)
    (traced : trace fuel h = some scene.live) (b : Blob) (stored : b ∈ scene.blobs)
    (needs : Needs h b.id) : ∀ c ∈ b.chunks, c ∉ (collect scene).chunks :=
  chunks_of_kept_objects_survive scene b stored (a_needed_blob_is_never_collected scene traced b needs)

/-! ## Long fields, and outputs no row holds -/

/-- Every place a home keeps a cell: a row of a version it can still show,
what a producer settled in a commit of that history or at a branch head, a
home row, a held record, and a row a publication is landing. -/
inductive Keeps (h : Home) : StoredCell → Prop
  | version {named old key cell} :
      Names h named → Past h.graph old named → Version h.graph old key cell → Keeps h cell
  | delta {named old node cell} :
      Names h named → Past h.graph old named → h.graph old = some node →
      cell ∈ node.derivedDelta → Keeps h cell
  | settled {b cell} : b ∈ h.branches → cell ∈ b.coldParts → Keeps h cell
  | row {cell} : .row cell ∈ h.home → Keeps h cell
  | record {p cell} : p ∈ h.pins → cell ∈ p.records → Keeps h cell
  | landing {s cell} : s ∈ h.unfinished → .row cell ∈ s.home → Keeps h cell

theorem a_kept_cell_needs_its_blobs {h : Home} {cell : StoredCell} {blob : Nat}
    (kept : Keeps h cell) (carries : Carries cell blob) : Needs h blob := by
  cases kept with
  | version named past version => exact .shown named past version carries
  | delta named past found mem => exact .produced named past found mem carries
  | settled hb hc => exact .held (.settled hb hc carries)
  | row hr => exact .held (.row hr carries)
  | record hp hc => exact .held (.record hp hc carries)
  | landing hs hr => exact .held (.landing hs hr carries)

open ReclamationSafety in
/-- The trace and the store's pass, composed over long fields: the blob of a
spilled `Bytes` or `Text` field in any cell the home keeps, a settled output
no row holds among them, outlives the pass, and so does every chunk of it. -/
theorem spilled_column_gc_composition {h : Home} {fuel : Nat} (scene : Scene)
    (traced : trace fuel h = some scene.live) (b : Blob) (stored : b ∈ scene.blobs)
    {cell : StoredCell} (kept : Keeps h cell) (spilled : Spills cell b.id) :
    b.id ∉ (collect scene).objects ∧ ∀ c ∈ b.chunks, c ∉ (collect scene).chunks :=
  have needs := a_kept_cell_needs_its_blobs kept (spills_carry spilled)
  ⟨a_needed_blob_is_never_collected scene traced b needs,
    a_needed_chunk_is_never_collected scene traced b stored needs⟩

open ReclamationSafety in
/-- And the pass takes what the home let go, within its own guards. A stored
blob nothing needs, no longer young, is deleted by a pass with room for every
stored artifact; so is each chunk of it that no lease holds and that no
needed or young blob shares. -/
theorem unreachable_spilled_blob_reclaimed_within_budget {h : Home} {fuel : Nat} (scene : Scene)
    (traced : trace fuel h = some scene.live)
    (room : scene.blobs.length + scene.chunks.length ≤ scene.maxArtifacts)
    (b : Blob) (stored : b ∈ scene.blobs) (dead : ¬ Needs h b.id) (old : b.young = false) :
    b.id ∈ (collect scene).objects ∧
      ∀ c ∈ b.chunks, c ∈ scene.chunks →
        (∀ other ∈ scene.blobs, c ∈ other.chunks → ¬ Needs h other.id ∧ other.young = false) →
        (∀ lease ∈ scene.leases, c ∉ lease) → c ∈ (collect scene).chunks := by
  have gone : ∀ id, ¬ Needs h id → id ∉ scene.live :=
    fun id dead live => dead (the_live_set_names_only_what_is_held traced live)
  refine ⟨unreferenced_objects_go_within_budget scene room b stored (gone _ dead) old, ?_⟩
  intro c _ present unshared free
  exact unowned_chunks_go_within_budget scene room c present
    (fun other mem has => ⟨gone _ (unshared other mem has).1, (unshared other mem has).2⟩) free

/-! ## Conformance -/

/-- One value of each kind, and whether it holds a blob. -/
def kindVector : List Nat := [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0]

theorem kind_vector :
    [Value.bool, .int, .uint, .float, .decimal, .bigInt, .text, .bytes, .date, .timestamp,
      .entity, .name, .blob 1, .secret, .stamp].map
        (fun v => if (heldBlob v).isSome then 1 else 0) = kindVector := by decide

/-- A commit that set row `key` to blob `blob`. -/
def set (parent key blob : Nat) : Commit :=
  ⟨[parent], [⟨key, some [.inline .text, .inline (.blob blob)]⟩], []⟩

/-- The suite's home. Commit 0 is empty. `MAIN` is 1, 2, then 3 undone; 4 is a
branch still open; 5, 6 and 7 were branches deleted since. -/
def history : Graph
  | 0 => some ⟨[], [], []⟩
  | 1 => some (set 0 1 1)
  | 2 => some (set 1 1 2)
  | 3 => some (set 2 1 3)
  | 4 => some (set 2 2 9)
  | 5 => some (set 2 3 4)
  | 6 => some (set 2 4 5)
  | 7 => some (set 2 5 10)
  | 8 => some ⟨[2], [⟨1, none⟩], []⟩
  | _ => none

/-- Record 6, then effect 8's row in the ledger. -/
def rows : List HomeRow := [.row [.inline (.blob 6)], .row [.inline .int, .inline (.blob 8)]]

/-- A tag on 5, a view of 6 and the records as they were, all held. -/
def holding : Home :=
  { graph := history, branches := [⟨2, some 3, []⟩, ⟨4, none, []⟩], home := .tag 5 :: rows,
    pins := [⟨some 6, []⟩, ⟨none, [[.inline (.blob 6)], [.inline (.blob 7)]]⟩], unfinished := [] }

/-- The tag moved, the readers gone, and a commit that deleted row 1 taking
the place of what was undone. -/
def released : Home :=
  { graph := history, branches := [⟨8, none, []⟩, ⟨4, none, []⟩], home := .tag 2 :: rows,
    pins := [], unfinished := [] }

def flags (h : Home) : Option (List Nat) :=
  (trace 32 h).map fun live =>
    (List.range 12).map fun blob => if blob + 1 ∈ live then 1 else 0

/-- Which of the twelve blobs collection leaves, while held and once
released. 11 was a record deleted with nobody reading; nothing ever named
12. -/
def keptVector : List Nat :=
  [ 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0,
    1, 1, 0, 0, 0, 1, 0, 1, 1, 0, 0, 0 ]

/-- Both traces finish, so the claims above are not about nothing. -/
theorem kept_vector :
    [holding, released].mapM flags = some [keptVector.take 12, keptVector.drop 12] := by decide

/-! ## Why each root is there -/

/-- Blob 1 was overwritten on every branch. The version that held it is one
undo away, and the heads' own rows do not name it. -/
theorem an_overwritten_blob_is_still_shown :
    Needs released 1 ∧ ¬ (∃ key cell, Version history 2 key cell ∧ Carries cell 1) := by
  have undo : Past history 1 8 :=
    .back (parent := 2) (node := ⟨[2], [⟨1, none⟩], []⟩) rfl (by decide)
      (.back (parent := 1) (node := set 1 1 2) rfl (by decide) (.here 1))
  have wrote : Version history 1 1 [.inline .text, .inline (.blob 1)] :=
    .wrote (node := set 0 1 1) rfl (by decide)
  refine ⟨.shown (.head (b := ⟨8, none, []⟩) (by decide)) undo wrote
    ⟨_, List.mem_cons_of_mem _ List.mem_cons_self, .blob 1⟩, ?_⟩
  rintro ⟨key, cell, version, carries⟩
  have named := mem_held.mpr carries
  cases version with
  | wrote found wrote =>
    cases found
    simp [set] at wrote
    obtain ⟨_, rfl⟩ := wrote
    exact absurd named (by decide)
  | kept found parents alone below =>
    cases found
    cases parents
    cases below with
    | wrote found wrote =>
      cases found
      simp only [set, List.mem_singleton, Write.mk.injEq] at wrote
      exact alone _ (List.mem_singleton.mpr rfl) wrote.1.symm
    | kept found parents _ below =>
      cases found
      cases parents
      cases below with
      | wrote found wrote => cases found; simp at wrote
      | kept found parents => cases found; simp at parents

/-- Each holder alone keeps a blob nothing else does. -/
theorem every_root_is_needed :
    flags { holding with branches := [⟨2, none, []⟩, ⟨4, none, []⟩] } =
        some [1, 1, 0, 1, 1, 1, 1, 1, 1, 0, 0, 0] ∧
      flags { holding with home := rows } = some [1, 1, 1, 0, 1, 1, 1, 1, 1, 0, 0, 0] ∧
      flags { holding with pins := [⟨none, [[.inline (.blob 7)]]⟩] } =
        some [1, 1, 1, 1, 0, 1, 1, 1, 1, 0, 0, 0] ∧
      flags { holding with pins := [⟨some 6, []⟩] } = some [1, 1, 1, 1, 1, 1, 0, 1, 1, 0, 0, 0] := by
  decide

/-- A publication replaced before it became visible is still replayed. -/
theorem an_unfinished_publication_is_a_root :
    flags { released with unfinished := [⟨some 7, [.row [.inline (.blob 11)]], [12]⟩] } =
      some [1, 1, 0, 0, 0, 1, 0, 1, 1, 1, 1, 1] := by decide

/-- A history with a hole refuses the pass. It never reads as a short one. -/
theorem a_missing_commit_refuses_the_pass :
    trace 32 { released with branches := [⟨99, none, []⟩] } = none := by decide

/-! ## Long fields -/

/-- One stored field of each kind, a long `Bytes` and a long `Text` after the
fifteen that stay in the row, and whether it holds a blob. Then which of five
blobs collection leaves while a branch of long fields is open, and once that
branch is deleted. -/
def storedValueVector : List Nat :=
  [ 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 1, 1,
    1, 1, 1, 1, 0,
    0, 0, 0, 0, 0 ]

/-- A branch of long fields. Commit 1 writes row 1 with long bytes, blob 1,
and its producer settles a long output, blob 3, that no row takes. Commit 2
overwrites the row with long text, blob 2, and settles blob 4 in place of 3.
Nothing ever names blob 5. -/
def spills : Graph
  | 0 => some ⟨[], [], []⟩
  | 1 => some ⟨[0], [⟨1, some [.inline .text, .spilledBytes 1]⟩], [[.spilledText 3]]⟩
  | 2 => some ⟨[1], [⟨1, some [.inline .text, .spilledText 2]⟩],
      [[.spilledText 3], [.spilledText 4]]⟩
  | _ => none

def spilling : Home :=
  { graph := spills, branches := [⟨0, none, []⟩, ⟨2, none, [[.spilledText 4]]⟩], home := [],
    pins := [], unfinished := [] }

/-- The branch deleted. -/
def unspilled : Home := { spilling with branches := [⟨0, none, []⟩] }

def spillFlags (h : Home) : Option (List Nat) :=
  (trace 32 h).map fun live =>
    (List.range 5).map fun blob => if blob + 1 ∈ live then 1 else 0

theorem stored_value_vector :
    (([Value.bool, .int, .uint, .float, .decimal, .bigInt, .text, .bytes, .date, .timestamp,
      .entity, .name, .blob 1, .secret, .stamp].map StoredValue.inline ++
        [StoredValue.spilledBytes 1, StoredValue.spilledText 1]).map
          (fun v => if (StoredValue.heldBlob v).isSome then 1 else 0) =
        storedValueVector.take 17) ∧
      [spilling, unspilled].mapM spillFlags =
        some [(storedValueVector.drop 17).take 5, storedValueVector.drop 22] := by decide

/-- An output no row holds has two holders, and each alone keeps it: the
derived state of a head whose history never settled it, and the delta of a
commit whose head has since settled another. -/
theorem a_settled_output_is_a_root :
    spillFlags { spilling with branches := [⟨0, none, [[.spilledText 4]]⟩] } =
        some [0, 0, 0, 1, 0] ∧
      spillFlags { spilling with branches := [⟨2, none, []⟩] } = some [1, 1, 1, 1, 0] ∧
      spillFlags { spilling with branches := [⟨1, none, []⟩] } = some [1, 0, 1, 0, 0] := by
  decide

end BlobLiveSet
