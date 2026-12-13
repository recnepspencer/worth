import ReclamationSafety

/-!
# The live set names every blob a home can still show

Collection deletes what the live set does not name, so
`ReclamationSafety.live_objects_survive` is worth what the live set covers.
This models how a home traces it: what its home rows, held snapshots and
unfinished publications hold directly, and what every commit wrote that can
be walked to from a branch, a redo tip, a tag, a held snapshot or an
unfinished publication.

`a_needed_blob_is_never_collected` is the claim, over every version a commit
in that history shows. `the_live_set_names_only_what_is_held` is the other
half: a blob nothing holds is not kept by the trace.
-/

/- Assumptions & Code-Path Map
System guarantee: `the_live_set_covers_every_version`,
`a_needed_blob_is_never_collected`, `a_needed_chunk_is_never_collected` and
`the_live_set_names_only_what_is_held`.

Assumptions:
  A1 A commit logs every row its snapshot changes against its first parent,
     producer outputs included, and the first commit is empty. So a version is
     its first parent's rows under its own writes: `Version`.
  A2 A logged commit never changes, so the walks over the root, the cut and
     the latest graph are one walk: `walk` in
     crates/worth-home/src/blob_gc.rs shares one `seen` set across them.
  A3 The publications not yet in the traced root are the pending ones and the
     suffix the checkpoint respliced: `reclaim_blobs`
     (crates/worth-home/src/blob_gc.rs) reads the first under the writer lock
     and the second as the checkpoint lands. `unfinished` is both.
  A4 A held snapshot reads branch rows at its commit, and of the home rows
     only the records: `Records` in
     crates/worth-relational/src/rows/key.rs.
  A5 A blob written to the store and referenced by no publication yet is
     young, or held by a lease, and the store keeps it:
     ReclamationSafety.lean.
  A6 A value holds a blob only when it is one: `held_blob`
     (crates/worth-value/src/value.rs), whose match names every kind.
     `kindVector`.

Modeled Rust paths:
  - crates/worth-home/src/blob_gc.rs (`trace`, `collect`, `home_row`, `staged`,
    `walk`, `mark`, `reclaim_blobs`)
  - crates/worth-value/src/value.rs (`held_blob`)

Unmodeled Rust paths:
  - A commit the graph does not hold, or a row that does not decode, refuses
    the pass before anything is deleted. Here `trace` answers none, as it
    does when `fuel`, which production has no need of, runs out.
  - Backups and archives trace the same roots and count uploads apart:
    crates/worth-home/src/inventory.rs.

Conformance: crates/worth-home/tests/suite/blob_live_set.rs replays
  `keptVector`. crates/worth-home/tests/suite/blob_live_set/readable_versions.rs
  compares what collection leaves with every version random work can still
  show. crates/worth-value/tests/suite/shared_values.rs replays `kindVector`.
  crates/worth-home/tests/suite/blob_retention.rs holds a publication open
  across the cut.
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

abbrev Cell := List Value

def held (cell : Cell) : List Nat := cell.filterMap heldBlob

/-- One logged row: its key and what it holds after, or a deletion. -/
structure Write where
  key : Nat
  after : Option Cell
deriving Repr, DecidableEq

def writesHeld (writes : List Write) : List Nat :=
  writes.flatMap fun w => (w.after.map held).getD []

structure Commit where
  parents : List Nat
  writes : List Write
deriving Repr, DecidableEq

abbrev Graph := Nat → Option Commit

/-- A home row. A tag holds a commit; any other row holds its cell. -/
inductive HomeRow
  | tag (commit : Nat)
  | row (cell : Cell)
deriving Repr, DecidableEq

def HomeRow.held : HomeRow → List Nat
  | .tag _ => []
  | .row cell => BlobLiveSet.held cell

def HomeRow.tagged : HomeRow → Option Nat
  | .tag commit => some commit
  | .row _ => none

structure Branch where
  head : Nat
  redo : Option Nat
deriving Repr, DecidableEq

/-- A snapshot a reader holds: the commit it reads, and the records. -/
structure Pin where
  commit : Option Nat
  records : List Cell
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
      walk g fuel (node.parents ++ tips) ⟨commit :: reach.seen, writesHeld node.writes ++ reach.live⟩

def branchTips (branches : List Branch) : List Nat :=
  branches.flatMap fun b => b.head :: b.redo.toList

def tips (h : Home) : List Nat :=
  branchTips h.branches ++ h.home.filterMap HomeRow.tagged ++ h.pins.filterMap (·.commit) ++
    h.unfinished.flatMap fun s => s.commit.toList ++ s.home.filterMap HomeRow.tagged

def direct (h : Home) : List Nat :=
  h.home.flatMap HomeRow.held ++ h.pins.flatMap (·.records.flatMap held) ++
    h.unfinished.flatMap fun s => s.home.flatMap HomeRow.held ++ s.effects

def trace (fuel : Nat) (h : Home) : Option (List Nat) :=
  (walk h.graph fuel (tips h) ⟨[], direct h⟩).map (·.live)

/-! ## What a home can still show -/

/-- `key` holds `cell` in the version `commit` shows: the commit wrote it, or
its first parent shows it and the commit left it alone. -/
inductive Version (g : Graph) : Nat → Nat → Cell → Prop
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
  | row {cell blob} : .row cell ∈ h.home → .blob blob ∈ cell → Holds h blob
  | record {p cell blob} : p ∈ h.pins → cell ∈ p.records → .blob blob ∈ cell → Holds h blob
  | landing {s cell blob} : s ∈ h.unfinished → .row cell ∈ s.home → .blob blob ∈ cell → Holds h blob
  | sending {s blob} : s ∈ h.unfinished → blob ∈ s.effects → Holds h blob

/-- A blob some reader, undo, redo, replay or recovery could still ask for. -/
inductive Needs (h : Home) (blob : Nat) : Prop
  | held : Holds h blob → Needs h blob
  | shown {named old key cell} :
      Names h named → Past h.graph old named → Version h.graph old key cell →
      .blob blob ∈ cell → Needs h blob

theorem mem_held {blob : Nat} {cell : Cell} : blob ∈ held cell ↔ .blob blob ∈ cell := by
  simp only [held, List.mem_filterMap]
  constructor
  · rintro ⟨v, mem, is⟩
    cases v <;> simp_all [heldBlob]
  · exact fun mem => ⟨_, mem, rfl⟩

theorem mem_writesHeld {blob : Nat} {writes : List Write} :
    blob ∈ writesHeld writes ↔ ∃ key cell, ⟨key, some cell⟩ ∈ writes ∧ .blob blob ∈ cell := by
  simp only [writesHeld, List.mem_flatMap]
  constructor
  · rintro ⟨⟨key, after⟩, mem, is⟩
    cases after with
    | none => simp at is
    | some cell => exact ⟨key, cell, mem, mem_held.mp is⟩
  · rintro ⟨key, cell, mem, is⟩
    exact ⟨_, mem, mem_held.mpr is⟩

/-! ## The walk reaches all of a history and nothing else -/

/-- Every commit seen was read, its blobs are live and its parents are seen
or still to visit. -/
def Closed (g : Graph) (tips : List Nat) (reach : Reach) : Prop :=
  ∀ commit ∈ reach.seen, ∃ node, g commit = some node ∧
    (∀ p ∈ node.parents, p ∈ reach.seen ∨ p ∈ tips) ∧
    ∀ blob ∈ writesHeld node.writes, blob ∈ reach.live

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
              ⟨commit :: reach.seen, writesHeld node.writes ++ reach.live⟩ := by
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
    {commit key : Nat} {cell : Cell} (version : Version g commit key cell) :
    commit ∈ reach.seen → ∀ blob, .blob blob ∈ cell → blob ∈ reach.live := by
  induction version with
  | wrote at_ wrote =>
    intro seen blob mem
    obtain ⟨node, found, _, blobs⟩ := closed _ seen
    rw [at_, Option.some.injEq] at found
    subst found
    exact blobs blob (mem_writesHeld.mpr ⟨_, _, wrote, mem⟩)
  | kept at_ parents _ _ ih =>
    intro seen
    obtain ⟨node, found, up, _⟩ := closed _ seen
    rw [at_, Option.some.injEq] at found
    subst found
    exact ih ((up _ (by simp [parents])).resolve_right (by simp))

theorem walk_adds_only_the_past (g : Graph) : ∀ (fuel : Nat) (tips : List Nat) (reach out : Reach),
    walk g fuel tips reach = some out → ∀ b ∈ out.live, b ∈ reach.live ∨
      ∃ tip ∈ tips, ∃ old, Past g old tip ∧ ∃ node, g old = some node ∧ b ∈ writesHeld node.writes := by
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
  · rintro ((⟨row, hr, is⟩ | ⟨p, hp, cell, hc, is⟩) | ⟨s, hs, ⟨row, hr, is⟩ | sends⟩)
    · cases row <;> simp only [HomeRow.held, List.not_mem_nil, mem_held] at is; exact .row hr is
    · exact .record hp hc (mem_held.mp is)
    · cases row <;> simp only [HomeRow.held, List.not_mem_nil, mem_held] at is
      exact .landing hs hr is
    · exact .sending hs sends
  · intro holds
    cases holds with
    | row hr is => exact .inl (.inl ⟨_, hr, mem_held.mpr is⟩)
    | record hp hc is => exact .inl (.inr ⟨_, hp, _, hc, mem_held.mpr is⟩)
    | landing hs hr is => exact .inr ⟨_, hs, .inl ⟨_, hr, mem_held.mpr is⟩⟩
    | sending hs sends => exact .inr ⟨_, hs, .inr sends⟩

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

/-- A blob in the live set is held from outside the graph, or written by a
commit something still names. -/
theorem the_live_set_names_only_what_is_held {h : Home} {fuel : Nat} {live : List Nat}
    (traced : trace fuel h = some live) {blob : Nat} (mem : blob ∈ live) : Needs h blob := by
  simp only [trace, Option.map_eq_some_iff] at traced
  obtain ⟨out, ran, rfl⟩ := traced
  rcases walk_adds_only_the_past h.graph fuel _ _ out ran blob mem with
    holds | ⟨tip, named, old, past, node, found, wrote⟩
  · exact .held (mem_direct.mp holds)
  · obtain ⟨key, cell, wrote, is⟩ := mem_writesHeld.mp wrote
    exact .shown (mem_tips.mp named) past (.wrote found wrote) is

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

/-! ## Conformance -/

/-- One value of each kind, and whether it holds a blob. -/
def kindVector : List Nat := [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0]

theorem kind_vector :
    [Value.bool, .int, .uint, .float, .decimal, .bigInt, .text, .bytes, .date, .timestamp,
      .entity, .name, .blob 1, .secret, .stamp].map
        (fun v => if (heldBlob v).isSome then 1 else 0) = kindVector := by decide

/-- A commit that set row `key` to blob `blob`. -/
def set (parent key blob : Nat) : Commit := ⟨[parent], [⟨key, some [.text, .blob blob]⟩]⟩

/-- The suite's home. Commit 0 is empty. `MAIN` is 1, 2, then 3 undone; 4 is a
branch still open; 5, 6 and 7 were branches deleted since. -/
def history : Graph
  | 0 => some ⟨[], []⟩
  | 1 => some (set 0 1 1)
  | 2 => some (set 1 1 2)
  | 3 => some (set 2 1 3)
  | 4 => some (set 2 2 9)
  | 5 => some (set 2 3 4)
  | 6 => some (set 2 4 5)
  | 7 => some (set 2 5 10)
  | 8 => some ⟨[2], [⟨1, none⟩]⟩
  | _ => none

/-- Record 6, then effect 8's row in the ledger. -/
def rows : List HomeRow := [.row [.blob 6], .row [.int, .blob 8]]

/-- A tag on 5, a view of 6 and the records as they were, all held. -/
def holding : Home :=
  { graph := history, branches := [⟨2, some 3⟩, ⟨4, none⟩], home := .tag 5 :: rows,
    pins := [⟨some 6, []⟩, ⟨none, [[.blob 6], [.blob 7]]⟩], unfinished := [] }

/-- The tag moved, the readers gone, and a commit that deleted row 1 taking
the place of what was undone. -/
def released : Home :=
  { graph := history, branches := [⟨8, none⟩, ⟨4, none⟩], home := .tag 2 :: rows,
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
    Needs released 1 ∧ ¬ (∃ key cell, Version history 2 key cell ∧ .blob 1 ∈ cell) := by
  have undo : Past history 1 8 :=
    .back (parent := 2) (node := ⟨[2], [⟨1, none⟩]⟩) rfl (by decide)
      (.back (parent := 1) (node := set 1 1 2) rfl (by decide) (.here 1))
  have wrote : Version history 1 1 [.text, .blob 1] := .wrote (node := set 0 1 1) rfl (by decide)
  refine ⟨.shown (.head (b := ⟨8, none⟩) (by decide)) undo wrote (by decide), ?_⟩
  rintro ⟨key, cell, version, mem⟩
  cases version with
  | wrote found wrote =>
    cases found
    simp [set] at wrote
    simp [wrote.2] at mem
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
    flags { holding with branches := [⟨2, none⟩, ⟨4, none⟩] } =
        some [1, 1, 0, 1, 1, 1, 1, 1, 1, 0, 0, 0] ∧
      flags { holding with home := rows } = some [1, 1, 1, 0, 1, 1, 1, 1, 1, 0, 0, 0] ∧
      flags { holding with pins := [⟨none, [[.blob 7]]⟩] } =
        some [1, 1, 1, 1, 0, 1, 1, 1, 1, 0, 0, 0] ∧
      flags { holding with pins := [⟨some 6, []⟩] } = some [1, 1, 1, 1, 1, 1, 0, 1, 1, 0, 0, 0] := by
  decide

/-- A publication replaced before it became visible is still replayed. -/
theorem an_unfinished_publication_is_a_root :
    flags { released with unfinished := [⟨some 7, [.row [.blob 11]], [12]⟩] } =
      some [1, 1, 0, 0, 0, 1, 0, 1, 1, 1, 1, 1] := by decide

/-- A history with a hole refuses the pass. It never reads as a short one. -/
theorem a_missing_commit_refuses_the_pass :
    trace 32 { released with branches := [⟨99, none⟩] } = none := by decide

end BlobLiveSet
