/-!
# A replay carries only what its actor reads, and moves only what it writes

A cherry-pick, a revert and a reapplied merge take one commit's change out of
a *source* branch and land it on a target. An undo and a redo move a branch
past commits it already holds. This model fixes what each asks of its actor.

`twins_replay_alike`: two source branches that differ only in commits the
actor is not shown give the same answer and leave the same rows on the target.
`a_replay_carries_only_what_its_actor_reads` and
`a_replay_writes_only_what_its_actor_may_write` say the same of one landing:
every row it changed was readable on the source, as its head decides, and
writable on the target, where it stood and where it went.
`a_rewind_moves_only_what_its_actor_may_write` holds an undo or a redo to
every placement of every commit it passes.
-/

/- Assumptions & Code-Path Map
System guarantee: `twins_replay_alike`,
`a_replay_carries_only_what_its_actor_reads`,
`a_replay_writes_only_what_its_actor_may_write`,
`a_sent_effect_is_never_replayed_backward`,
`a_rewind_moves_only_what_its_actor_may_write` and
`a_rewind_is_held_to_every_placement_it_passes`.

Assumptions:
  A1 A replay bound to a principal clears its source read before it looks the
     commit up, and takes the commit from the named branch's history:
     `Home::replay` (crates/worth-home/src/replay.rs). Asked in the other order
     an actor who may not enter learns which commits the branch holds;
     `a_lookup_before_entry_tells_the_history`.
  A2 The rows it carries are read as the source's head decides, not as the
     replayed commit did: `read_source`
     (crates/worth-home/src/source_read.rs). `access_withdrawn_since_is_gone`
     is the difference.
  A3 Every placement on both sides of the change is judged, so a row that moved
     between partitions is read in each: `touched_rows`
     (crates/worth-home/src/merge_touches.rs).
     `reading_only_where_a_row_lands_leaks` is the cost of one side.
  A4 A landing is admitted as the actor's own direct write of each row it
     changes: `authorize_write` (crates/worth-authz/src/governance/branch.rs).
     That the target's protection and gates also answer is Governance.lean's.
  A5 An undo or a redo is judged commit by commit, each against its own parent:
     `rewind_touches` (crates/worth-home/src/rewind.rs). Judged on the net
     difference it misses what a row passed through;
     `a_net_difference_hides_a_passage`.
  A6 A row a merge only gave a new clock has the same value on both sides of
     the commit (`Follows`): `restamped` in `LoggedWrite`
     (crates/worth-relational/src/rows/codec/wire.rs). It carries nothing, so it
     is neither read nor admitted.
  A7 A row is one value. A merge of fields or counters takes each from the base,
     the target or the source, all of them judged.

Declassified on purpose, so outside the guarantee:
  D1 To a holder of Enter on the source: which commits its history holds and
     which of them are merges.
  D2 To a writer of every row it passes, read or not: that an undo is refused
     because an effect was sent; `a_writer_learns_an_effect_was_sent`.
  D3 The home acting as no principal is asked for no rights:
     `the_home_itself_is_asked_for_no_rights`.

Modeled Rust paths:
  - crates/worth-home/src/replay.rs
  - crates/worth-home/src/source_read.rs
  - crates/worth-home/src/merge_touches.rs
  - crates/worth-home/src/rewind.rs
  - crates/worth-home/src/git.rs
  - crates/worth-relational/src/commit/root.rs

Unmodeled Rust paths:
  - Group floors (`read_protected`, crates/worth-home/src/source_read.rs) ask a
    further read on each side and excuse nothing.
  - Links, names and emitted rows: the right a relation asks at its far end, and
    cleanup that follows a deletion. The suites
    crates/worth-home/tests/suite/named_edge_authority.rs and
    crates/worth-home/tests/suite/relation_target_abilities.rs hold them.
  - What a conflict tells of a target row the actor may not read: it is an
    oracle, which a transport withholds (RefusalNonInterference.lean).
  - The second custody check, on the root a replay lands on:
    crates/worth-home/tests/suite/replay_fencing.rs.
  - Adopting a gesture (`Home::adopt_gesture`, crates/worth-home/src/replay.rs)
    is the actor's direct write on the parent: Governance.lean.

Conformance: crates/worth-home/tests/suite/replay_vectors.rs replays
`authorityVector`, `inheritedVector`, `lookupVector` and `passageVector` through
production homes, running each cell of the first that withholds something from
the actor in two homes that differ there.

Rust witnesses:
  crates/worth-home/tests/suite/named_edge_authority.rs::named_edges_preserve_link_and_detach_authority
  crates/worth-home/tests/suite/named_edge_authority.rs::continuation_after_source_deletion_needs_only_the_declared_target_ability
  crates/worth-home/tests/suite/relation_target_abilities.rs::cherry_pick_detaches_hidden_endpoints
  crates/worth-home/tests/suite/relation_target_abilities.rs::reverting_a_delete_cannot_reattach_hidden_links
  crates/worth-home/tests/suite/replay_fencing.rs::a_commit_racing_a_cherry_pick_on_a_row_it_left_alone_refuses_it
  crates/worth-home/tests/suite/replay_fencing.rs::a_commit_racing_a_revert_on_a_row_it_left_alone_refuses_it
  crates/worth-home/tests/suite/replay_vectors.rs::only_a_commit_its_source_holds_is_replayed_and_only_after_entry
  crates/worth-home/tests/suite/replay_vectors.rs::every_movement_asks_of_its_actor_what_the_lean_model_says
  crates/worth-home/tests/suite/replay_vectors.rs::a_replay_reads_by_what_its_source_relates_now
  crates/worth-home/tests/suite/replay_vectors/passages.rs::a_rewind_is_held_to_every_commit_it_passes
-/

namespace ReplayAuthority

/-! ## Branches and actors -/

structure Cell where
  scope : Nat
  value : Nat
  deriving DecidableEq

abbrev Rows := Nat → Option Cell

/-- What a commit did to one row, between its first parent and itself. -/
structure Change where
  row : Nat
  before : Option Cell
  after : Option Cell
  /-- The landing only gave the row a new clock. -/
  stamped : Bool := false
  deriving DecidableEq

structure Commit where
  changes : List Change
  merge : Bool := false
  /-- An external effect it emitted may already have been sent. -/
  sent : Bool := false
  /-- The rows a relation opened to the actor when it was made. -/
  opened : Nat → Bool := fun _ => false

/-- The changes a movement must answer for. -/
def Commit.judged (k : Commit) : List Change := k.changes.filter fun c => !c.stamped

structure Source where
  /-- The commits its head or its redo tip reaches. -/
  history : List Nat
  commit : Nat → Option Commit
  /-- The rows a relation opens to the actor at its head. -/
  opens : Nat → Bool := fun _ => false

structure Actor where
  /-- Enter on the source branch. -/
  enters : Bool
  reads : Nat → Bool
  writes : Nat → Bool

def Change.places (c : Change) : List Cell := c.before.toList ++ c.after.toList

/-- The actor reads the row everywhere the change places it. -/
def readsChange (a : Actor) (opens : Nat → Bool) (c : Change) : Bool :=
  c.places.all fun x => a.reads x.scope || opens c.row

def writesAll (a : Actor) (cells : List Cell) : Bool := cells.all fun x => a.writes x.scope

/-! ## Replaying a commit -/

inductive Kind where
  | pick
  | revert
  | reapply
  deriving DecidableEq

inductive Refusal where
  | mayNotEnter
  | unknownCommit
  | notAMerge
  | mayNotRead
  | effectSent
  | conflict
  | mayNotWrite
  deriving DecidableEq

/-- What a replay takes out of the source. -/
structure Carried where
  changes : List Change
  sent : Bool
  deriving DecidableEq

def Commit.carried (k : Commit) : Carried := ⟨k.judged, k.sent⟩

/-- The source's half of a replay: who asks, then which commit, then what it
changed. -/
def take (a : Actor) (kind : Kind) (id : Nat) (s : Source) : Except Refusal Carried :=
  if a.enters = false then .error .mayNotEnter
  else if id ∉ s.history then .error .unknownCommit
  else match s.commit id with
    | none => .error .unknownCommit
    | some k =>
      if kind = .reapply ∧ k.merge = false then .error .notAMerge
      else if k.judged.all (readsChange a s.opens) = false then .error .mayNotRead
      else .ok k.carried

/-- The same commit, taken by the home itself. -/
def takeAsHome (kind : Kind) (id : Nat) (s : Source) : Except Refusal Carried :=
  match s.commit id with
  | none => .error .unknownCommit
  | some k => if kind = .reapply ∧ k.merge = false then .error .notAMerge else .ok k.carried

def Change.base (kind : Kind) (c : Change) : Option Cell :=
  if kind = .revert then c.after else c.before

def Change.incoming (kind : Kind) (c : Change) : Option Cell :=
  if kind = .revert then c.before else c.after

/-- The three-way merge of one row; `none` is a conflict. -/
def settled (kind : Kind) (t : Rows) (c : Change) : Option (Option Cell) :=
  if c.incoming kind = c.base kind then some (t c.row)
  else if t c.row = c.base kind ∨ t c.row = c.incoming kind then some (c.incoming kind)
  else none

def landed (kind : Kind) (k : Carried) (t : Rows) : Rows := fun r =>
  match k.changes.find? (fun c => c.row = r) with
  | some c => (settled kind t c).getD (t r)
  | none => t r

/-- The target's half: custody, then conflicts, then the actor's own writes. -/
def land (who : Option Actor) (kind : Kind) (k : Carried) (t : Rows) : Except Refusal Rows :=
  if kind = .revert ∧ k.sent = true then .error .effectSent
  else if k.changes.any (fun c => (settled kind t c).isNone) = true then .error .conflict
  else match who with
    | none => .ok (landed kind k t)
    | some a =>
      if k.changes.all (fun c =>
          decide (landed kind k t c.row = t c.row) ||
            writesAll a ((t c.row).toList ++ (landed kind k t c.row).toList)) = false
      then .error .mayNotWrite
      else .ok (landed kind k t)

def replay (who : Option Actor) (kind : Kind) (id : Nat) (s : Source) (t : Rows) :
    Except Refusal Rows :=
  match (match who with | some a => take a kind id s | none => takeAsHome kind id s) with
  | .error refused => .error refused
  | .ok k => land who kind k t

/-! ## What the actor is shown of the source -/

/-- The actor may read every row commit `id` gave a value, where it stood and
where it went, as the branch's head decides. -/
def Shown (a : Actor) (s : Source) (id : Nat) : Prop :=
  ∃ k, s.commit id = some k ∧ ∀ c ∈ k.changes, c.stamped = false → ∀ x,
    (c.before = some x ∨ c.after = some x) → a.reads x.scope = true ∨ s.opens c.row = true

/-- Branches that differ only in what the actor is not shown: everything, when
it may not enter them. -/
structure Twin (a : Actor) (s s' : Source) : Prop where
  history : a.enters = true → s.history = s'.history
  kinds : a.enters = true → ∀ id ∈ s.history,
    (s.commit id).map Commit.merge = (s'.commit id).map Commit.merge
  visible : a.enters = true → ∀ id ∈ s.history, (Shown a s id ↔ Shown a s' id)
  contents : a.enters = true → ∀ id ∈ s.history, Shown a s id →
    (s.commit id).map Commit.carried = (s'.commit id).map Commit.carried

theorem reads_are_what_is_shown {a : Actor} {s : Source} {id : Nat} {k : Commit}
    (held : s.commit id = some k) :
    k.judged.all (readsChange a s.opens) = true ↔ Shown a s id := by
  simp only [Shown, held, Option.some.injEq, exists_eq_left', Commit.judged, readsChange,
    Change.places, List.all_eq_true, List.mem_filter, List.mem_append, Option.mem_toList,
    Bool.not_eq_true', Bool.or_eq_true, and_imp]

theorem twins_are_taken_alike {a : Actor} {s s' : Source} (twin : Twin a s s') (kind : Kind)
    (id : Nat) : take a kind id s = take a kind id s' := by
  unfold take
  by_cases enters : a.enters = false
  · simp [enters]
  have enters : a.enters = true := by simpa using enters
  by_cases held : id ∈ s.history
  · have kinds := twin.kinds enters id held
    have visible := twin.visible enters id held
    have contents := twin.contents enters id held
    have held' : id ∈ s'.history := twin.history enters ▸ held
    cases hk : s.commit id with
    | none =>
      have none' : s'.commit id = none := by simpa [hk] using kinds.symm
      simp [enters, held, held', none']
    | some k =>
      obtain ⟨k', hk', merges⟩ : ∃ k', s'.commit id = some k' ∧ k'.merge = k.merge := by
        simpa [hk] using kinds.symm
      have same := (reads_are_what_is_shown (a := a) hk).trans
        (visible.trans (reads_are_what_is_shown (a := a) hk').symm)
      by_cases read : k.judged.all (readsChange a s.opens) = true
      · have carried : k.carried = k'.carried := by
          simpa [hk, hk'] using contents ((reads_are_what_is_shown hk).mp read)
        simp only [enters, held, held', hk', merges, read, same.mp read, carried]
      · have read' : k'.judged.all (readsChange a s'.opens) = false := by
          simpa using fun h => read (same.mpr h)
        simp only [enters, held, held', hk', merges, Bool.eq_false_iff.mpr read, read', ite_true]
  · have held' : id ∉ s'.history := twin.history enters ▸ held
    simp [enters, held, held']

/-- Nothing the actor is not shown of the source changes the answer, nor one
row of what lands. -/
theorem twins_replay_alike {a : Actor} {s s' : Source} (twin : Twin a s s') (kind : Kind)
    (id : Nat) (t : Rows) :
    replay (some a) kind id s t = replay (some a) kind id s' t := by
  simp only [replay, twins_are_taken_alike twin kind id]

/-! ## What lands -/

theorem taken_is_shown {a : Actor} {kind : Kind} {id : Nat} {s : Source} {k : Carried}
    (ok : take a kind id s = .ok k) :
    a.enters = true ∧ id ∈ s.history ∧ Shown a s id ∧
      (s.commit id).map Commit.carried = some k := by
  unfold take at ok
  split at ok
  · cases ok
  split at ok
  · cases ok
  split at ok
  · cases ok
  rename_i enters held _ c hc
  split at ok
  · cases ok
  split at ok
  · cases ok
  rename_i read
  refine ⟨by simpa using enters, by simpa using held, ?_, ?_⟩
  · exact (reads_are_what_is_shown hc).mp (by simpa using read)
  · simpa [hc] using ok

theorem landed_is_the_merge {who : Option Actor} {kind : Kind} {k : Carried} {t t' : Rows}
    (ok : land who kind k t = .ok t') : t' = landed kind k t := by
  unfold land at ok
  split at ok
  · cases ok
  split at ok
  · cases ok
  split at ok
  · cases ok; rfl
  split at ok
  · cases ok
  · cases ok; rfl

/-- A row the landing changed is one the commit changed, and holds what the
commit's source side holds. -/
theorem a_landed_row_was_carried {kind : Kind} {k : Carried} {t : Rows} {r : Nat}
    (moved : landed kind k t r ≠ t r) :
    ∃ c ∈ k.changes, c.row = r ∧ landed kind k t r = c.incoming kind := by
  unfold landed at moved ⊢
  cases found : k.changes.find? (fun c => c.row = r) with
  | none => simp [found] at moved
  | some c =>
    have here : c.row = r := by simpa using List.find?_some found
    subst here
    refine ⟨c, List.mem_of_find?_eq_some found, rfl, ?_⟩
    simp only [found, settled] at moved ⊢
    split at moved
    · simp at moved
    split at moved
    · rename_i same agrees
      simp [same, agrees]
    · simp at moved

/-- Every row a principal's replay changed on the target holds what the source
gave it, and the actor may read that on the source. -/
theorem a_replay_carries_only_what_its_actor_reads {a : Actor} {kind : Kind} {id : Nat}
    {s : Source} {t t' : Rows} (ok : replay (some a) kind id s t = .ok t') {r : Nat}
    (moved : t' r ≠ t r) :
    a.enters = true ∧ id ∈ s.history ∧ Shown a s id ∧
      ∀ x, t' r = some x → a.reads x.scope = true ∨ s.opens r = true := by
  unfold replay at ok
  split at ok
  · cases ok
  rename_i k taken
  obtain ⟨enters, held, shown, carried⟩ := taken_is_shown taken
  refine ⟨enters, held, shown, fun x here => ?_⟩
  obtain rfl := landed_is_the_merge ok
  obtain ⟨c, member, same, gives⟩ := a_landed_row_was_carried moved
  obtain ⟨node, hn, reads⟩ := shown
  obtain rfl : node.carried = k := by simpa [hn] using carried
  have kept := List.mem_filter.mp member
  subst same
  refine reads c kept.1 (by simpa using kept.2) x ?_
  rw [here] at gives
  unfold Change.incoming at gives
  split at gives
  · exact .inl gives.symm
  · exact .inr gives.symm

/-- Every row a principal's replay changed, it may write where the row stood and
where it went. -/
theorem a_replay_writes_only_what_its_actor_may_write {a : Actor} {kind : Kind} {id : Nat}
    {s : Source} {t t' : Rows} (ok : replay (some a) kind id s t = .ok t') {r : Nat}
    (moved : t' r ≠ t r) (x : Cell) (stands : t r = some x ∨ t' r = some x) :
    a.writes x.scope = true := by
  unfold replay at ok
  split at ok
  · cases ok
  rename_i k _
  obtain rfl := landed_is_the_merge ok
  obtain ⟨c, member, rfl, _⟩ := a_landed_row_was_carried moved
  unfold land at ok
  split at ok
  · cases ok
  split at ok
  · cases ok
  simp only at ok
  split at ok
  · cases ok
  rename_i admitted
  have judged := List.all_eq_true.mp (by simpa only [Bool.not_eq_false] using admitted) c member
  simp only [Bool.or_eq_true, decide_eq_true_eq, moved, false_or, writesAll,
    List.all_eq_true, List.mem_append, Option.mem_toList] at judged
  exact judged x stands

/-- A replay never takes back what was sent, whoever asks. -/
theorem a_sent_effect_is_never_replayed_backward {who : Option Actor} {id : Nat} {s : Source}
    {t t' : Rows} (ok : replay who .revert id s t = .ok t') :
    ∃ k, s.commit id = some k ∧ k.sent = false := by
  unfold replay at ok
  split at ok
  · cases ok
  rename_i k taken
  have unsent : k.sent = false := by
    unfold land at ok
    split at ok
    · cases ok
    · rename_i unsent
      simpa using unsent
  have carried : (s.commit id).map Commit.carried = some k := by
    cases who with
    | some a => exact (taken_is_shown taken).2.2.2
    | none =>
      simp only [takeAsHome] at taken
      split at taken
      · cases taken
      rename_i node hn
      simpa [hn] using taken
  obtain ⟨node, hn, rfl⟩ := Option.map_eq_some_iff.mp carried
  exact ⟨node, hn, unsent⟩

/-! ## Undo and redo -/

inductive Direction where
  | undo
  | redo
  deriving DecidableEq

def Change.leaves (d : Direction) (c : Change) : Option Cell :=
  if d = .undo then c.after else c.before

def Change.reaches (d : Direction) (c : Change) : Option Cell :=
  if d = .undo then c.before else c.after

/-- Moving past `k` takes `here` to `next`: each row it changed goes from one
side to the other, and no other row moves. -/
def Follows (d : Direction) (here next : Rows) (k : Commit) : Prop :=
  (∀ c ∈ k.changes, c.stamped = true → c.before = c.after) ∧
    ∀ r, next r = here r ∨
      ∃ c ∈ k.changes, c.row = r ∧ here r = c.leaves d ∧ next r = c.reaches d

/-- The branch from its head, past each commit in the order it is met. -/
inductive Chain (d : Direction) : Rows → List Commit → Rows → Prop where
  | done (rows : Rows) : Chain d rows [] rows
  | past {here next rows : Rows} {k : Commit} {rest : List Commit} :
      Follows d here next k → Chain d next rest rows → Chain d here (k :: rest) rows

/-- A principal writes every placement of every commit passed, each judged
against its parent. -/
def mayPass : Option Actor → List Commit → Bool
  | none, _ => true
  | some a, passed => passed.all fun k => k.judged.all fun c => writesAll a c.places

/-- Moves a branch to `to`, the rows the commits passed leave. -/
def rewind (who : Option Actor) (d : Direction) (passed : List Commit) (to : Rows) :
    Except Refusal Rows :=
  if mayPass who passed = false then .error .mayNotWrite
  else if d = .undo ∧ passed.any Commit.sent = true then .error .effectSent
  else .ok to

theorem a_rewind_is_held_to_every_placement_it_passes {a : Actor} {d : Direction}
    {passed : List Commit} {to rows : Rows} (ok : rewind (some a) d passed to = .ok rows) :
    rows = to ∧ ∀ k ∈ passed, ∀ c ∈ k.changes, c.stamped = false → ∀ x,
      (c.before = some x ∨ c.after = some x) → a.writes x.scope = true := by
  unfold rewind at ok
  split at ok
  · cases ok
  rename_i admitted
  split at ok
  · cases ok
  refine ⟨by cases ok; rfl, ?_⟩
  simp only [Bool.not_eq_false] at admitted
  simpa only [mayPass, writesAll, Change.places, Commit.judged, List.all_eq_true, List.mem_filter,
    List.mem_append, Option.mem_toList, Bool.not_eq_true', and_imp] using admitted

theorem a_chain_moves_only_what_it_judged {a : Actor} {d : Direction} {here rows : Rows}
    {passed : List Commit} (chain : Chain d here passed rows)
    (judged : ∀ k ∈ passed, ∀ c ∈ k.changes, c.stamped = false → ∀ x,
      (c.before = some x ∨ c.after = some x) → a.writes x.scope = true)
    (r : Nat) (moved : rows r ≠ here r) (x : Cell) (stands : here r = some x ∨ rows r = some x) :
    a.writes x.scope = true := by
  induction chain with
  | done => exact absurd rfl moved
  | @past here next rows k rest follows _ ih =>
    have later := ih fun k' member => judged k' (List.mem_cons_of_mem _ member)
    by_cases still : next r = here r
    · exact later (still ▸ moved) (still ▸ stands)
    obtain ⟨c, member, _, left, reached⟩ := (follows.2 r).resolve_left still
    have fresh : c.stamped = false := by
      cases stamped : c.stamped with
      | false => rfl
      | true =>
        have same := follows.1 c member stamped
        exact absurd (by simp [left, reached, Change.leaves, Change.reaches, same]) still
    have placed := judged k List.mem_cons_self c member fresh
    have from_ : ∀ y, here r = some y → a.writes y.scope = true := fun y h => by
      rw [left] at h
      unfold Change.leaves at h
      split at h
      · exact placed y (.inr h)
      · exact placed y (.inl h)
    have to_ : ∀ y, next r = some y → a.writes y.scope = true := fun y h => by
      rw [reached] at h
      unfold Change.reaches at h
      split at h
      · exact placed y (.inl h)
      · exact placed y (.inr h)
    rcases stands with h | h
    · exact from_ x h
    · by_cases ends : rows r = next r
      · exact to_ x (ends ▸ h)
      · exact later ends (.inr h)

/-- Every row a principal's undo or redo moved, it may write where the row stood
and where it went. -/
theorem a_rewind_moves_only_what_its_actor_may_write {a : Actor} {d : Direction}
    {here to rows : Rows} {passed : List Commit} (chain : Chain d here passed to)
    (ok : rewind (some a) d passed to = .ok rows) (r : Nat) (moved : rows r ≠ here r) (x : Cell)
    (stands : here r = some x ∨ rows r = some x) : a.writes x.scope = true := by
  obtain ⟨rfl, judged⟩ := a_rewind_is_held_to_every_placement_it_passes ok
  exact a_chain_moves_only_what_it_judged chain judged r moved x stands

/-! ## One row, in an open partition or a sealed one -/

def openScope : Nat := 1
def sealedScope : Nat := 2

/-- Reads and writes the open partition; the sealed one as given. -/
def clerk (enters reads writes : Bool) : Actor :=
  ⟨enters, fun s => s = openScope || (reads && s = sealedScope),
    fun s => s = openScope || (writes && s = sealedScope)⟩

/-- The row on one side of the commit; a sealed one's value is `hidden`'s. -/
def cellAt (scope hidden base : Nat) : Cell :=
  ⟨scope, if scope = sealedScope then hidden + base else base⟩

def change (hidden before after : Nat) : Change :=
  { row := 0, before := some (cellAt before hidden 10), after := some (cellAt after hidden 11) }

def committed (hidden before after : Nat) (merge sent : Bool := false) : Commit :=
  { changes := [change hidden before after], merge, sent }

def branch (k : Commit) (opens : Bool := false) : Source :=
  { history := [0, 7], commit := fun id => if id = 7 then some k else none, opens := fun _ => opens }

def holding (x : Option Cell) : Rows := fun r => if r = 0 then x else none

inductive Movement where
  | replayed (kind : Kind)
  | rewound (direction : Direction)
  deriving DecidableEq

/-- The target stands where the movement starts. -/
def moved (m : Movement) (a : Actor) (before after : Nat) : Except Refusal Rows :=
  let k := committed 0 before after (merge := m = .replayed .reapply)
  let c := change 0 before after
  match m with
  | .replayed kind => replay (some a) kind 7 (branch k) (holding (c.base kind))
  | .rewound d => rewind (some a) d [k] (holding (c.reaches d))

def code : Except Refusal Rows → Nat
  | .ok _ => 0
  | .error .mayNotEnter => 1
  | .error .unknownCommit => 2
  | .error .notAMerge => 3
  | .error .mayNotRead => 4
  | .error .effectSent => 5
  | .error .conflict => 6
  | .error .mayNotWrite => 7

def movements : List Movement :=
  [.replayed .pick, .replayed .revert, .replayed .reapply, .rewound .undo, .rewound .redo]

def placements : List (Nat × Nat) :=
  [(openScope, openScope), (openScope, sealedScope), (sealedScope, openScope),
    (sealedScope, sealedScope)]

/-- Every right but entry, then each standing on the sealed partition of one who
enters: none, read, write, both. -/
def actors : List Actor :=
  [clerk false true true, clerk true false false, clerk true true false, clerk true false true,
    clerk true true true]

def authorityVector : List Nat := [
  1, 0, 0, 0, 0,
  1, 4, 7, 4, 0,
  1, 4, 7, 4, 0,
  1, 4, 7, 4, 0,
  1, 0, 0, 0, 0,
  1, 4, 7, 4, 0,
  1, 4, 7, 4, 0,
  1, 4, 7, 4, 0,
  1, 0, 0, 0, 0,
  1, 4, 7, 4, 0,
  1, 4, 7, 4, 0,
  1, 4, 7, 4, 0,
  0, 0, 0, 0, 0,
  0, 7, 7, 0, 0,
  0, 7, 7, 0, 0,
  0, 7, 7, 0, 0,
  0, 0, 0, 0, 0,
  0, 7, 7, 0, 0,
  0, 7, 7, 0, 0,
  0, 7, 7, 0, 0]

theorem authority_vector :
    (movements.flatMap fun m => placements.flatMap fun p => actors.map fun a =>
      code (moved m a p.1 p.2)) = authorityVector := by decide

/-- Picks a sealed row that a relation opened to the reader, or not, when the
commit was made, and opens to it, or not, at the head. -/
def inherited (opened opens : Bool) : Except Refusal Rows :=
  replay (some (clerk true false true)) .pick 7
    (branch { committed 0 sealedScope sealedScope with opened := fun _ => opened } opens)
    (holding (some (cellAt sealedScope 0 10)))

def inheritedVector : List Nat := [4, 0, 4, 0]

theorem inherited_vector :
    ([false, true].flatMap fun opened => [false, true].map fun opens =>
      code (inherited opened opens)) = inheritedVector := by decide

/-- Picks the source's own commit, one another branch holds, or one nobody made. -/
def lookedUp (enters : Bool) (id : Nat) : Except Refusal Rows :=
  replay (some (clerk enters true true)) .pick id
    { branch (committed 0 openScope openScope) with
      commit := fun id => if id = 9 then none else some (committed 0 openScope openScope) }
    (holding (some (cellAt openScope 0 10)))

def lookupVector : List Nat := [1, 1, 1, 0, 2, 2]

theorem lookup_vector :
    ([false, true].flatMap fun enters => [7, 8, 9].map fun id => code (lookedUp enters id)) =
      lookupVector := by decide

/-- Passes two commits at once: the row goes from the first partition through the
second to the third, for an actor who may write only the open one. -/
def passing (d : Direction) (path : Nat × Nat × Nat) : Except Refusal Rows :=
  let older := committed 0 path.1 path.2.1
  let newer := committed 0 path.2.1 path.2.2
  rewind (some (clerk true true false)) d
    (if d = .undo then [newer, older] else [older, newer]) (holding none)

def passages : List (Nat × Nat × Nat) :=
  [(openScope, openScope, openScope), (sealedScope, openScope, openScope),
    (openScope, sealedScope, openScope), (openScope, openScope, sealedScope)]

def passageVector : List Nat := [0, 7, 7, 7, 0, 7, 7, 7]

theorem passage_vector :
    ([Direction.undo, .redo].flatMap fun d => passages.map fun p => code (passing d p)) =
      passageVector := by decide

/-! ## Each rule is needed -/

/-- Homes whose sealed row differs are twins to one who may not read it. -/
theorem sealed_twins (scope : Nat) (a b : Nat) :
    Twin (clerk true false true) (branch (committed a sealedScope scope))
      (branch (committed b sealedScope scope)) := by
  have hidden : ∀ v, ∀ id,
      ¬ Shown (clerk true false true) (branch (committed v sealedScope scope)) id := by
    intro v id ⟨k, hk, reads⟩
    simp only [branch] at hk
    split at hk
    · cases hk
      have := reads (change v sealedScope scope) (by simp [committed]) rfl
        (cellAt sealedScope v 10) (.inl rfl)
      simp [clerk, branch, cellAt, sealedScope, openScope] at this
    · cases hk
  refine ⟨fun _ => rfl, fun _ id _ => ?_, fun _ id _ => ?_, fun _ id _ shown => ?_⟩
  · simp only [branch]
    split <;> rfl
  · exact iff_of_false (hidden a id) (hidden b id)
  · exact absurd shown (hidden a id)

/-- A replay that reads each row only where it lands. -/
def replayLanding (a : Actor) (kind : Kind) (k : Commit) (t : Rows) : Except Refusal Rows :=
  if k.judged.all (fun c => (c.incoming kind).toList.all fun x => a.reads x.scope) = false
  then .error .mayNotRead else land (some a) kind k.carried t

/-- It says whether the sealed value a row left is the one the target holds. -/
theorem reading_only_where_a_row_lands_leaks :
    Twin (clerk true false true) (branch (committed 0 sealedScope openScope))
        (branch (committed 5 sealedScope openScope)) ∧
      code (replayLanding (clerk true false true) .pick (committed 0 sealedScope openScope)
        (holding (some (cellAt sealedScope 0 10)))) = 0 ∧
      code (replayLanding (clerk true false true) .pick (committed 5 sealedScope openScope)
        (holding (some (cellAt sealedScope 0 10)))) = 6 :=
  ⟨sealed_twins openScope 0 5, by decide, by decide⟩

/-- A relation that opened the row when it was written opens nothing once the
branch's head has dropped it. -/
theorem access_withdrawn_since_is_gone :
    readsChange (clerk true false true) (fun _ => true) (change 0 sealedScope sealedScope) = true ∧
      code (inherited true false) = 4 := by decide

/-- A replay that looks the commit up before it asks for entry. -/
def lookedUpFirst (a : Actor) (kind : Kind) (id : Nat) (s : Source) : Except Refusal Carried :=
  if id ∉ s.history then .error .unknownCommit else take a kind id s

/-- It tells one who may not enter which commits the branch holds. -/
theorem a_lookup_before_entry_tells_the_history :
    Twin (clerk false true true) (branch (committed 0 openScope openScope))
        ⟨[], fun _ => none, fun _ => false⟩ ∧
      lookedUpFirst (clerk false true true) .pick 7 (branch (committed 0 openScope openScope)) =
        .error .mayNotEnter ∧
      lookedUpFirst (clerk false true true) .pick 7 ⟨[], fun _ => none, fun _ => false⟩ =
        .error .unknownCommit :=
  ⟨⟨by simp [clerk], by simp [clerk], by simp [clerk], by simp [clerk]⟩, rfl, rfl⟩

/-- Two commits: the row goes into the sealed partition and comes back. -/
def wandered : List Commit :=
  [{ changes := [{ row := 0, before := some ⟨sealedScope, 2⟩, after := some ⟨openScope, 3⟩ }] },
    { changes := [{ row := 0, before := some ⟨openScope, 1⟩, after := some ⟨sealedScope, 2⟩ }] }]

/-- The row's two ends are the clerk's to write, and what it passed is not. -/
theorem a_net_difference_hides_a_passage :
    writesAll (clerk true true false) [⟨openScope, 3⟩, ⟨openScope, 1⟩] = true ∧
      code (rewind (some (clerk true true false)) .undo wandered
        (holding (some ⟨openScope, 1⟩))) = 7 ∧
      code (rewind (some (clerk true true true)) .undo wandered
        (holding (some ⟨openScope, 1⟩))) = 0 := by decide

theorem a_chain_of_two_exists :
    Chain .undo (holding (some ⟨openScope, 3⟩)) wandered (holding (some ⟨openScope, 1⟩)) := by
  have step : ∀ (x y : Cell), Follows .undo (holding (some y)) (holding (some x))
      { changes := [{ row := 0, before := some x, after := some y }] } := fun x y => by
    refine ⟨by simp, fun r => ?_⟩
    by_cases h : r = 0
    · subst h
      exact .inr ⟨_, List.mem_cons_self, rfl, rfl, rfl⟩
    · exact .inl (by simp [holding, h])
  exact .past (step _ _) (.past (step _ _) (.done _))

/-- One who writes a row without reading it is told its undo came too late, and
told nothing by a revert. -/
theorem a_writer_learns_an_effect_was_sent :
    code (rewind (some (clerk true false true)) .undo
        [committed 0 sealedScope sealedScope (sent := true)] (holding none)) = 5 ∧
      code (replay (some (clerk true false true)) .revert 7
        (branch (committed 0 sealedScope sealedScope (sent := true))) (holding none)) = 4 := by
  decide

/-- As no principal, the home carries what an actor would be refused. -/
theorem the_home_itself_is_asked_for_no_rights :
    code (replay none .pick 7 (branch (committed 0 sealedScope sealedScope))
        (holding (some (cellAt sealedScope 0 10)))) = 0 ∧
      code (rewind none .undo [committed 0 sealedScope sealedScope] (holding none)) = 0 := by decide

/-- The answers the vectors leave out are reached. -/
theorem every_other_answer_is_reached :
    code (replay (some (clerk true true true)) .pick 9
        (branch (committed 0 openScope openScope)) (holding none)) = 2 ∧
      code (replay (some (clerk true true true)) .reapply 7
        (branch (committed 0 openScope openScope)) (holding none)) = 3 ∧
      code (replay (some (clerk true true true)) .revert 7
        (branch (committed 0 openScope openScope (sent := true))) (holding none)) = 5 ∧
      code (replay (some (clerk true true true)) .pick 7
        (branch (committed 0 openScope openScope)) (holding none)) = 6 := by decide

end ReplayAuthority
