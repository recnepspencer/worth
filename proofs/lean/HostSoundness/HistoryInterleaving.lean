/- Assumptions & Code-Path Map
System guarantee: the host history tree loses no undone future and records
every undo's landing exactly, however the moves of any number of sessions
interleave, provided retention passes do not overlap and no session steps
onto a line while one deletes it. Production does not enforce that proviso
(A5). For every state reachable from a fresh home:
* `undo_preserves_future`: every commit an undo rewound past is still held by
  a live line, or lies on a line that retention evicted while the home held
  more lines than it retains; with no eviction, nothing is lost.
  `overlapping_retain_deletes_below_retention` is the loss when two
  retention passes overlap, as production lets them.
* `forked_at_exact`: the keeper line an undo forked records, as its fork
  point, exactly the commit that undo landed on.
* `receipt_settles_forked_at`: the same holds when fork, undo publication and
  keeper settlement are three separate publications with any events between
  them, provided settlement uses the undo's own receipt.
  `reread_head_breaks_forked_at` refutes settlement from a later re-read of
  the branch head, and `late_undo_loses_raced_commit` shows why the undo must
  be atomic with the fork that keeps its future: without that, a commit
  racing in between is lost even when settlement uses the receipt.
* `issued_receipt_matches_publication` and `published_move_stays_moved`:
  each movement of an existing line issues its post-publication head. At
  handoff after any suffix, Session still reports that cut even if
  settle_from fails (crates/worth-query-host/src/session/undo.rs).
  `movement_invalidates_observation` covers returning to the same commit.
  Generations are relative to line creation. Only head changes are modeled,
  not changes in sharing or overflow. The expected undo checks one branch.
  Quint checks paired redo fences. Switches model successful competing
  selections, with other selection failures supplied at handoff.
* `selection_returns_offered_head` and `moved_target_refuses_selection`:
  a switch checks both offered heads on one root, including generations.
  `RedoOffer::selection` in crates/worth-query-host/src/history/redo.rs
  enforces this before settlement. Mutants omit the target check or compare
  only its commit. `history_move_vector` reaches success and undo/redo ABA.
* `truncation_spares_kept`: retention deletes no line it is told to spare,
  never main, and nothing while the home is within its retention. It speaks
  of one whole pass as one event, which production does not make it (A5).
* `bookmark_survives_origin_truncation`: a bookmark outlives its origin line;
  its pin then governs it, and a principal who may move the pin can go to the
  bookmark and remove it. `origin_only_authority_strands_bookmark` refutes a
  check against the origin alone.
* `readonly_goto_preserves_history`: a principal who may move no branch is
  refused by go-to and by remove, and nothing changes.
  `fork_before_authority_leaks_line` refutes authorizing after the fork.

Assumptions:
  A1 One undo, with the fork of the keeper that holds the undone head, is one
     atomic publication (`undoOn`). Enforced by `Home::undo_keeping` in
     crates/worth-home/src/keeping.rs: one transaction with
     `MoveRef` (undo) and `OpenRef` moves the branch and opens the keeper, under the branch's
     lane; `undo` in crates/worth-query-host/src/history/mod.rs calls it.
     The split machine below (`Flight`) models an undo that forks, rewinds
     and settles in three publications, and `late_undo_loses_raced_commit`
     is the loss that order permits. Killed by the mutant that forks no
     keeper.
  A2 A keeper's fork point is the undo's own landing. Enforced by the same
     delta: `undo_keeping` records the landing it moves to in the keeper's
     `ForkNote::HistoryLine`, written by `history_rows` in
     crates/worth-home/src/noted.rs. Killed by the mutant that settles from
     the re-read head and the one that records the undone head.
  A3 An undo forks no keeper only when the branch already has a redo tip or a
     recorded child line forked at the landing stands at its head (`kept` in
     crates/worth-home/src/keeping.rs). Killed by the mutants that accept
     any recorded child line and a child forked elsewhere.
  A4 A commit ends in-place redo and an undo keeps the furthest tip
     (crates/worth-relational/src/git/transition.rs). Killed by the mutants
     that keep the tip on commit and that replace it on a second undo.
  A5 One retention pass is one atomic step: it deletes a line only while more
     lines are recorded than `recent_steps`, oldest first, never a line in
     `keep`, one a session stands on or one a gesture is open over.
     Enforced: the order and `keep` by `retain` in
     crates/worth-query-host/src/history/mod.rs, run after an undo that
     answers a keeper and after `fork_line`; main and a line under a gesture
     by `deletable`, inside the deletion's delta, in
     crates/worth-home/src/noted.rs.
     Production publishes each deletion on its own, so passes may overlap and
     sessions may move between two deletions of one pass:
     (a) overlapping passes. `Home::retire_history_line` in
     crates/worth-home/src/retention.rs counts the recorded lines again
     inside the deletion's delta, under the writer lock, and deletes nothing
     within the limit. `overlapping_retain_deletes_below_retention`, over the
     split pass below (`Pass`), shows two passes deleting each other's keeper
     without that recount, and the recount saving the line in the same
     schedule. No theorem covers every schedule.
     (b) a session stepping onto a line as it is deleted. `Occupancy::retire`
     in crates/worth-query-runtime/src/core/standing.rs reserves a line only
     while no session stands on it, and `Standing::claim` there refuses a
     line so reserved until its deletion has ended. No theorem models this
     race; the spared lines of a pass are fixed here when it begins.
     crates/worth-query-open/tests/suite/retention_races.rs tests it.
     The model takes the spared lines as an arbitrary list per truncation, so
     every such choice is covered. Killed by the mutants that ignore the
     limit, the spared list, and main, and the one whose recount is skipped.
  A6 Branch and commit ids are allocated once and never reused, and a commit
     keeps its first parent for ever. Environment assumption on the home's id
     allocation; garbage collection of commits that no branch holds is
     outside the model.
  A7 A bookmark's pin branch lives exactly as long as its record: both are
     written and deleted in one delta (the fork and delete notes in
     crates/worth-home/src/noted.rs; `remove_bookmark` in
     crates/worth-query-host/src/history/lines.rs). Killed by the mutant
     that drops bookmarks with their truncated origin.
  A8 A pin never moves. Not enforced structurally: the pin is an ordinary
     branch, so a writer who checks it out could commit on it. Environment
     assumption.
  A9 A move needs authority over the branch it names, and a branch that does
     not exist refuses as unknown (`may_move`, `governs`, `visible_bookmark`
     in crates/worth-query-host/src/session/undo.rs). Who holds authority
     is an arbitrary function of the principal. Killed by the mutants whose
     go-to asks the origin alone, that govern by the origin only, and that
     skip the check.
  Reachability: `history_interleaving_vector` evaluates the machine by
  `decide` on one concrete interleaving of a writer, a viewer and a
  stranger over several lines that reaches every rule above, truncated
  origin included; every counterexample is a concrete run from the initial home.

Modeled Rust paths: crates/worth-home/src/keeping.rs (`undo_keeping`,
  `kept`), crates/worth-home/src/git.rs (`undo_span`, `undone`, `redo`),
  crates/worth-query-host/src/history/mod.rs (`undo`, `fork_line`, `retain`),
  crates/worth-home/src/retention.rs (`Home::retire_history_line`),
  crates/worth-query-host/src/history/lines.rs (`bookmark`,
  `remove_bookmark`), crates/worth-query-host/src/session/undo.rs
  (`SessionHistory::undo`, `SessionHistory::redo`, `SessionHistory::redo_to`,
  `SessionHistory::bookmark`, `may_move`, `governs`, `visible_bookmark`),
  crates/worth-relational/src/git/transition.rs
  (head and redo tip after commit, undo, redo).

The strict ancestry test in HomeRecords.redo_futures is modeled by redoFuture.
Unmodeled Rust paths: visibility and deduplication of choices, truncation
  boundaries told to readers (`reachable`; the model calls a truncated line
  unknown), the rewind policy (`rewind_admits` in
  crates/worth-home/src/rewind.rs) and effect cancellation inside undo,
  undo-group selection (an undo rewinds any span here), merge and gesture
  commits (one commit each here, with the first parent only), a sharing
  change, which clears the redo tip (`Movement::SetSharing` in
  crates/worth-relational/src/git/transition.rs), a fast-forward, which moves
  the head without a commit of the branch (`Move::FastForward` in
  crates/worth-relational/src/commit/stage.rs), a named branch deleted by a
  principal (`delete` in crates/worth-query-host/src/session/branches.rs),
  memory-only lines discarded by a close (`discard_speculative` in
  crates/worth-home/src/close.rs), crash recovery of an unknown outcome,
  commit garbage collection, branch grants and how a pin inherits them.

Conformance: `historyVector` lists events with the refusal, main's head and
  redo tip, the number of recorded lines and three recorded lines after each.
  crates/worth-query-open/tests/suite/history_vectors.rs::every_step_leaves_the_history_tree_the_lean_model_computes
  takes every step in
  sessions of a live home and compares the tree. Each undo there spans exactly
  one undo group. Production truncates within the step that opened a line, so
  a step the model follows with a truncation is compared after both; its one
  thread never overlaps two passes. A redo
  tip is compared by its presence, and by its commit where a redo reaches it.
  The Rust witness for `moveVector` is
  crates/worth-query-open/tests/suite/history_tree/retention.rs::a_landed_redo_survives_a_competing_switch_and_a_later_writer

Rust witnesses:
  crates/worth-query-open/tests/suite/retention_races.rs::a_prune_during_a_step_onto_a_line_either_finds_it_claimed_or_refuses_the_step
  crates/worth-query-open/tests/suite/retention_races.rs::a_session_racing_retention_for_a_line_always_stands_on_a_live_branch
  crates/worth-query-open/tests/suite/history_vectors.rs::every_step_leaves_the_history_tree_the_lean_model_computes
-/

/-!
Why no interleaving of commits, undos, redos, go-tos and truncations loses
an undone future, and why a keeper line's fork point must come from the
undo's receipt.

Every line of history, main included, is one `HistoryLine`; events name the
line they act on, so any number of sessions on any lines are the arbitrary
event lists below, and a branch's head and redo tip are `branchHead` and
`redoTip`. `Good` is the inductive invariant: the redo tip of every line and
every head an undo rewound are held by some live line or by an evicted one.
-/

namespace HistoryInterleaving

/-- Main, the one line that is not a recorded history line. -/
abbrev MAIN : Nat := 0

/-- A line of history: its branch id, the line it forked from, its head, the
tip its in-place redo leads to, and the commit it last shares with `parent`. -/
structure HistoryLine where
  id : Nat
  parent : Nat
  head : Nat
  redoTip : Option Nat
  forkedAt : Nat
  deriving DecidableEq, Repr

/-- A named commit: `pin` is the branch holding `commit` for the bookmark. -/
structure Bookmark where
  name : Nat
  origin : Nat
  pin : Nat
  commit : Nat
  deriving DecidableEq, Repr

/-- Ghost: one undo, the head it rewound, the commit it landed on and the
keeper it forked, if it needed one. -/
structure Undone where
  head : Nat
  landing : Nat
  keeper : Option Nat
  deriving DecidableEq, Repr

/-- Ghost: a line retention deleted, its head and how many lines were
recorded when it went. -/
structure Evicted where
  line : Nat
  head : Nat
  live : Nat
  deriving DecidableEq, Repr

structure State where
  /-- Each commit's first parent; commit `0` is the root. -/
  parentOf : Nat → Nat
  nextCommit : Nat
  /-- Every live line, oldest first, main among them. -/
  lines : List HistoryLine
  nextBranch : Nat
  bookmarks : List Bookmark
  retention : Nat
  undone : List Undone
  evicted : List Evicted

/-- A fresh home that retains `retention` recorded lines. -/
def init (retention : Nat) : State where
  parentOf := fun _ => 0
  nextCommit := 1
  lines := [⟨MAIN, MAIN, 0, none, 0⟩]
  nextBranch := 1
  bookmarks := []
  retention := retention
  undone := []
  evicted := []

def lineOf (s : State) (b : Nat) : Option HistoryLine := s.lines.find? (·.id == b)

def branchHead (s : State) (b : Nat) : Option Nat := (lineOf s b).map (·.head)

def redoTip (s : State) (b : Nat) : Option Nat := (lineOf s b).bind (·.redoTip)

def bookmarkOf (s : State) (name : Nat) : Option Bookmark := s.bookmarks.find? (·.name == name)

/-- The lines retention counts: every one but main. -/
def recorded (s : State) : List HistoryLine := s.lines.filter (·.id != MAIN)

/-! Ancestry along first parents. -/

def climb (p : Nat → Nat) : Nat → Nat → Nat
  | 0, c => c
  | n + 1, c => climb p n (p c)

/-- `x` is `c` or one of its first-parent ancestors. -/
def Anc (p : Nat → Nat) (x c : Nat) : Prop := ∃ n, climb p n c = x

def isAnc (p : Nat → Nat) (x c : Nat) : Bool := (List.range (c + 1)).any (fun n => climb p n c == x)

def upd {α : Type} (f : Nat → α) (i : Nat) (v : α) : Nat → α := fun j => if j = i then v else f j

/-! The moves. -/

def setLine (s : State) (b : Nat) (f : HistoryLine → HistoryLine) : List HistoryLine :=
  s.lines.map (fun l => if l.id = b then f l else l)

/-- A commit advances the line's head and ends its in-place redo. -/
def commitOn (s : State) (l : HistoryLine) : State :=
  { s with
    parentOf := upd s.parentOf s.nextCommit l.head
    nextCommit := s.nextCommit + 1
    lines := setLine s l.id (fun m => { m with head := s.nextCommit, redoTip := none }) }

/-- Whether a recorded line forked from `l` at `to` already holds its head. -/
def keeps (s : State) (l : HistoryLine) (to : Nat) : Bool :=
  (recorded s).any (fun m => m.parent == l.id && m.forkedAt == to && m.head == l.head)

/-- The head moves back to `to`; the redo tip stays the furthest head. -/
def rewind (s : State) (l : HistoryLine) (to : Nat) : List HistoryLine :=
  setLine s l.id (fun m => { m with head := to, redoTip := some (l.redoTip.getD l.head) })

/-- One atomic undo to `to`: unless the undone head is already kept, a new
keeper line holds it, forked at the landing. -/
def undoOn (s : State) (l : HistoryLine) (to : Nat) : State :=
  if l.redoTip.isSome || keeps s l to then
    { s with
      lines := rewind s l to
      undone := ⟨l.head, to, none⟩ :: s.undone }
  else
    { s with
      lines := rewind s l to ++ [⟨s.nextBranch, l.id, l.head, none, to⟩]
      nextBranch := s.nextBranch + 1
      undone := ⟨l.head, to, some s.nextBranch⟩ :: s.undone }

/-- A redo moves the head towards the tip and clears the tip on reaching it. -/
def redoOn (s : State) (l : HistoryLine) (tip to : Nat) : State :=
  { s with lines := setLine s l.id (fun m =>
      { m with head := to, redoTip := if to = tip then none else some tip }) }

/-- Forks a line at `commit` under `parent`. -/
def forkLine (s : State) (parent commit : Nat) : State :=
  { s with
    lines := s.lines ++ [⟨s.nextBranch, parent, commit, none, commit⟩]
    nextBranch := s.nextBranch + 1 }

def addBookmark (s : State) (name : Nat) (l : HistoryLine) : State :=
  { s with
    bookmarks := s.bookmarks ++ [⟨name, l.id, s.nextBranch, l.head⟩]
    nextBranch := s.nextBranch + 1 }

def dropBookmark (s : State) (name : Nat) : State :=
  { s with bookmarks := s.bookmarks.filter (·.name != name) }

/-- Deletes up to `excess` lines, oldest first, sparing main and `spared`;
returns the lines left and the lines deleted. -/
def evict (spared : List Nat) : Nat → List HistoryLine → List HistoryLine × List HistoryLine
  | 0, ls => (ls, [])
  | _ + 1, [] => ([], [])
  | excess + 1, l :: ls =>
    if l.id == MAIN || spared.contains l.id then
      ((l :: (evict spared (excess + 1) ls).1), (evict spared (excess + 1) ls).2)
    else
      ((evict spared excess ls).1, l :: (evict spared excess ls).2)

/-- Retention: deletes the oldest recorded lines past `retention`. -/
def truncate (s : State) (spared : List Nat) : State :=
  let count := (recorded s).length
  let split := evict spared (count - s.retention) s.lines
  { s with
    lines := split.1
    evicted := split.2.map (fun l => ⟨l.id, l.head, count⟩) ++ s.evicted }

/-! Authority and events. -/

/-- What a principal may do to each branch. -/
structure Principal where
  mayMove : Nat → Bool
  mayRead : Nat → Bool

/-- A principal who may move no branch. -/
def Principal.ReadOnly (who : Principal) : Prop := ∀ b, who.mayMove b = false

inductive Refusal where
  | denied
  | unknownBranch
  | unknownBookmark
  | nothingToUndo
  | nothingToRedo
  | nameTaken
  deriving DecidableEq, Repr

abbrev Step := State × Option Refusal

def isBranch (s : State) (b : Nat) : Bool :=
  (lineOf s b).isSome || s.bookmarks.any (·.pin == b)

/-- Authority to move `b`: unknown where there is no such branch. -/
def refusesMove (s : State) (who : Principal) (b : Nat) : Option Refusal :=
  if !isBranch s b then some .unknownBranch
  else if who.mayMove b then none
  else some .denied

/-- The branch whose authority decides for a bookmark. -/
abbrev Governs := State → Bookmark → Nat

/-- The origin while it lives, and the pin once it is gone. -/
def governs : Governs := fun s m => if (lineOf s m.origin).isSome then m.origin else m.pin

/-- Acts on the line `b`, if the principal may move it. -/
def onLine (s : State) (who : Principal) (b : Nat) (act : HistoryLine → Step) : Step :=
  match refusesMove s who b with
  | some refusal => (s, some refusal)
  | none =>
    match lineOf s b with
    | some l => act l
    | none => (s, some .unknownBranch)

/-- Acts on the bookmark `name`, if the principal may see its pin and may
move the branch that governs it. -/
def onBookmark (gov : Governs) (s : State) (who : Principal) (name : Nat)
    (act : Bookmark → State) : Step :=
  match bookmarkOf s name with
  | none => (s, some .unknownBookmark)
  | some m =>
    if who.mayRead m.pin then
      match refusesMove s who (gov s m) with
      | some refusal => (s, some refusal)
      | none => (act m, none)
    else (s, some .unknownBookmark)

/-- Goes to a bookmark: a new line forks from the pin under the origin. -/
def gotoBookmark (gov : Governs) (s : State) (who : Principal) (name : Nat) : Step :=
  onBookmark gov s who name (fun m => forkLine s m.origin m.commit)

def removeBookmark (gov : Governs) (s : State) (who : Principal) (name : Nat) : Step :=
  onBookmark gov s who name (fun m => dropBookmark s m.name)

def redoLine (s : State) (back : Nat) (l : HistoryLine) : Step :=
  match l.redoTip with
  | none => (s, some .nothingToRedo)
  | some tip =>
    if isAnc s.parentOf l.head (climb s.parentOf back tip) && climb s.parentOf back tip != l.head then
      (redoOn s l tip (climb s.parentOf back tip), none)
    else (s, some .nothingToRedo)

/-- One event. `undo b span` rewinds `span + 1` commits; `redo b back` redoes
to the commit `back` short of the tip; `redoTo b other back` continues along
`other`: in place when it waits at `b`'s head, and otherwise by standing on
it, which moves no head. `truncate spared` is the retention pass. -/
inductive Op where
  | commit (b : Nat)
  | undo (b span : Nat)
  | redo (b back : Nat)
  | redoTo (b other back : Nat)
  | truncate (spared : List Nat)
  | createBookmark (b name : Nat)
  | gotoBookmark (name : Nat)
  | removeBookmark (name : Nat)
  deriving DecidableEq, Repr

structure Event where
  who : Principal
  op : Op

def attempt (s : State) (e : Event) : Step :=
  match e.op with
  | .commit b => onLine s e.who b (fun l => (commitOn s l, none))
  | .undo b span => onLine s e.who b (fun l =>
      if l.head = 0 then (s, some .nothingToUndo)
      else (undoOn s l (climb s.parentOf (span + 1) l.head), none))
  | .redo b back => onLine s e.who b (redoLine s back)
  | .redoTo b other back =>
    match lineOf s other with
    | none => (s, some .unknownBranch)
    | some l =>
      if branchHead s b = some l.head && l.redoTip.isSome then
        onLine s e.who other (redoLine s back)
      else if e.who.mayRead other then (s, none)
      else (s, some .denied)
  | .truncate spared => (truncate s spared, none)
  | .createBookmark b name => onLine s e.who b (fun l =>
      if (bookmarkOf s name).isSome then (s, some .nameTaken) else (addBookmark s name l, none))
  | .gotoBookmark name => gotoBookmark governs s e.who name
  | .removeBookmark name => removeBookmark governs s e.who name

def step (s : State) (e : Event) : State := (attempt s e).1

def runFrom (s : State) (events : List Event) : State := events.foldl step s

/-- Any interleaving of any principals' events, from a fresh home. -/
def run (retention : Nat) (events : List Event) : State := runFrom (init retention) events

/-! Ancestry lemmas. -/

theorem climb_add (p : Nat → Nat) : ∀ m n c, climb p (m + n) c = climb p n (climb p m c)
  | 0, n, c => by rw [Nat.zero_add]; rfl
  | m + 1, n, c => by
    rw [Nat.succ_add]
    exact climb_add p m n (p c)

theorem Anc.refl (p : Nat → Nat) (c : Nat) : Anc p c c := ⟨0, rfl⟩

theorem Anc.trans {p : Nat → Nat} {x y c : Nat} : Anc p x y → Anc p y c → Anc p x c
  | ⟨m, hm⟩, ⟨n, hn⟩ => ⟨n + m, by rw [climb_add, hn, hm]⟩

theorem anc_of_isAnc {p : Nat → Nat} {x c : Nat} (h : isAnc p x c = true) : Anc p x c := by
  obtain ⟨n, _, hn⟩ := List.any_eq_true.mp h
  exact ⟨n, by simpa using hn⟩

/-- Parents come before their children; the root is its own parent. -/
structure Ordered (p : Nat → Nat) : Prop where
  root : p 0 = 0
  below : ∀ c, c ≠ 0 → p c < c

theorem Ordered.le {p : Nat → Nat} (o : Ordered p) (c : Nat) : p c ≤ c := by
  by_cases h : c = 0
  · subst h; exact Nat.le_of_eq o.root
  · exact Nat.le_of_lt (o.below c h)

theorem climb_le {p : Nat → Nat} (o : Ordered p) : ∀ n c, climb p n c ≤ c
  | 0, _ => Nat.le_refl _
  | n + 1, c => Nat.le_trans (climb_le o n (p c)) (o.le c)

theorem climb_lt {p : Nat → Nat} (o : Ordered p) (n : Nat) {c : Nat} (h : c ≠ 0) :
    climb p (n + 1) c < c :=
  Nat.lt_of_le_of_lt (climb_le o n (p c)) (o.below c h)

theorem Anc.le {p : Nat → Nat} (o : Ordered p) {x c : Nat} : Anc p x c → x ≤ c
  | ⟨n, hn⟩ => hn ▸ climb_le o n c

theorem climb_upd {p : Nat → Nat} (o : Ordered p) (i v : Nat) :
    ∀ n c, c < i → climb (upd p i v) n c = climb p n c
  | 0, _, _ => rfl
  | n + 1, c, h => by
    have e : upd p i v c = p c := by simp [upd, Nat.ne_of_lt h]
    simp only [climb, e]
    exact climb_upd o i v n (p c) (Nat.lt_of_le_of_lt (o.le c) h)

theorem anc_upd {p : Nat → Nat} (o : Ordered p) {i v x c : Nat} (h : c < i) :
    Anc (upd p i v) x c ↔ Anc p x c := by
  simp only [Anc, climb_upd o i v _ c h]

theorem ordered_upd {p : Nat → Nat} (o : Ordered p) {i v : Nat} (h : v < i) :
    Ordered (upd p i v) := by
  refine ⟨?_, fun c hc => ?_⟩
  · have : (0 : Nat) ≠ i := by omega
    simp [upd, this, o.root]
  · simp only [upd]
    split
    · omega
    · exact o.below c hc

/-! The invariant. -/

/-- A live line holds `c`: checking it out, or redoing along it, reaches `c`. -/
def Recoverable (s : State) (c : Nat) : Prop := ∃ l ∈ s.lines, Anc s.parentOf c l.head

/-- `c` went with a line retention deleted while more lines were recorded
than the home retains. -/
def PastRetention (s : State) (c : Nat) : Prop :=
  ∃ e ∈ s.evicted, Anc s.parentOf c e.head ∧ s.retention < e.live

def Held (s : State) (c : Nat) : Prop := Recoverable s c ∨ PastRetention s c

structure Good (s : State) : Prop where
  ordered : Ordered s.parentOf
  commits : 0 < s.nextCommit
  unique : ∀ l ∈ s.lines, ∀ m ∈ s.lines, l.id = m.id → l = m
  ids : ∀ l ∈ s.lines, l.id < s.nextBranch
  forks : ∀ l ∈ s.lines, l.id ≠ MAIN → l.parent < l.id
  heads : ∀ l ∈ s.lines, l.head < s.nextCommit
  marks : ∀ m ∈ s.bookmarks, m.origin < s.nextBranch ∧ m.commit < s.nextCommit
  gone : ∀ e ∈ s.evicted, e.head < s.nextCommit ∧ s.retention < e.live
  tips : ∀ l ∈ s.lines, ∀ t, l.redoTip = some t →
    Anc s.parentOf l.head t ∧ l.head < t ∧ Held s t
  undone : ∀ u ∈ s.undone, Held s u.head
  keepers : ∀ u ∈ s.undone, ∀ k, u.keeper = some k →
    k < s.nextBranch ∧ ∀ l ∈ s.lines, l.id = k → l.forkedAt = u.landing

theorem held_below {s : State} {x c : Nat} (a : Anc s.parentOf x c) : Held s c → Held s x
  | .inl ⟨l, hl, h⟩ => .inl ⟨l, hl, a.trans h⟩
  | .inr ⟨e, he, h, hr⟩ => .inr ⟨e, he, a.trans h, hr⟩

theorem held_known {s : State} (g : Good s) {c : Nat} : Held s c → c < s.nextCommit
  | .inl ⟨l, hl, h⟩ => Nat.lt_of_le_of_lt (h.le g.ordered) (g.heads l hl)
  | .inr ⟨e, he, h, _⟩ => Nat.lt_of_le_of_lt (h.le g.ordered) (g.gone e he).1

theorem mem_of_lineOf {s : State} {b : Nat} {l : HistoryLine} (h : lineOf s b = some l) :
    l ∈ s.lines ∧ l.id = b :=
  ⟨List.mem_of_find?_eq_some h, by simpa using List.find?_some h⟩

/-- Membership after one line changed: the changed line, or another. -/
theorem mem_setLine {s : State} (g : Good s) {l : HistoryLine} (hl : l ∈ s.lines)
    {f : HistoryLine → HistoryLine} {m : HistoryLine} :
    m ∈ setLine s l.id f ↔ m = f l ∨ (m ∈ s.lines ∧ m.id ≠ l.id) := by
  simp only [setLine, List.mem_map]
  constructor
  · rintro ⟨x, hx, rfl⟩
    split
    · rename_i e
      exact Or.inl (by rw [g.unique x hx l hl e])
    · rename_i ne
      exact Or.inr ⟨hx, ne⟩
  · rintro (rfl | ⟨hm, ne⟩)
    · exact ⟨l, hl, by simp⟩
    · exact ⟨m, hm, by simp [ne]⟩

theorem good_init (retention : Nat) : Good (init retention) := by
  refine ⟨⟨rfl, fun c hc => Nat.pos_of_ne_zero hc⟩, Nat.one_pos, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;>
    simp [init]

theorem good_commit {s : State} (g : Good s) {l : HistoryLine} (hl : l ∈ s.lines) :
    Good (commitOn s l) := by
  have hh := g.heads l hl
  have mem : ∀ {m}, m ∈ (commitOn s l).lines ↔
      m = { l with head := s.nextCommit, redoTip := none } ∨ (m ∈ s.lines ∧ m.id ≠ l.id) :=
    fun {m} => mem_setLine g hl
  have top : Anc (upd s.parentOf s.nextCommit l.head) l.head s.nextCommit := ⟨1, by simp [climb, upd]⟩
  have held : ∀ c, Held s c → Held (commitOn s l) c := by
    rintro c (⟨m, hm, h⟩ | ⟨e, he, h, hr⟩)
    · have h' := (anc_upd g.ordered (v := l.head) (g.heads m hm)).mpr h
      by_cases e : m.id = l.id
      · have := g.unique m hm l hl e
        subst this
        exact .inl ⟨_, mem.mpr (.inl rfl), h'.trans top⟩
      · exact .inl ⟨m, mem.mpr (.inr ⟨hm, e⟩), h'⟩
    · exact .inr ⟨e, he, (anc_upd g.ordered (g.gone e he).1).mpr h, hr⟩
  refine ⟨ordered_upd g.ordered hh, Nat.succ_pos _, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · intro x hx y hy e
    rcases mem.mp hx with rfl | ⟨hx, nx⟩ <;> rcases mem.mp hy with rfl | ⟨hy, ny⟩
    · rfl
    · exact absurd e.symm ny
    · exact absurd e nx
    · exact g.unique x hx y hy e
  · intro x hx
    rcases mem.mp hx with rfl | ⟨hx, _⟩
    · exact g.ids l hl
    · exact g.ids x hx
  · intro x hx ne
    rcases mem.mp hx with rfl | ⟨hx, _⟩
    · exact g.forks l hl ne
    · exact g.forks x hx ne
  · intro x hx
    rcases mem.mp hx with rfl | ⟨hx, _⟩
    · exact Nat.lt_succ_self _
    · exact Nat.lt_succ_of_lt (g.heads x hx)
  · exact fun m hm => ⟨(g.marks m hm).1, Nat.lt_succ_of_lt (g.marks m hm).2⟩
  · exact fun e he => ⟨Nat.lt_succ_of_lt (g.gone e he).1, (g.gone e he).2⟩
  · intro x hx t ht
    rcases mem.mp hx with rfl | ⟨hx, _⟩
    · cases ht
    · obtain ⟨ha, hlt, hd⟩ := g.tips x hx t ht
      exact ⟨(anc_upd g.ordered (held_known g hd)).mpr ha, hlt, held t hd⟩
  · exact fun u hu => held _ (g.undone u hu)
  · intro u hu k hk
    refine ⟨(g.keepers u hu k hk).1, fun x hx e => ?_⟩
    rcases mem.mp hx with rfl | ⟨hx, _⟩
    · exact (g.keepers u hu k hk).2 l hl e
    · exact (g.keepers u hu k hk).2 x hx e

/-- Another live line, or an evicted one, holds a line's redo tip: the line
itself cannot, for its head is strictly below the tip. -/
theorem tip_held_elsewhere {s : State} (g : Good s) {l : HistoryLine} (hl : l ∈ s.lines) {t : Nat}
    (ht : l.redoTip = some t) :
    (∃ m ∈ s.lines, m.id ≠ l.id ∧ Anc s.parentOf t m.head) ∨ PastRetention s t := by
  obtain ⟨_, hlt, hd⟩ := g.tips l hl t ht
  rcases hd with ⟨m, hm, h⟩ | h
  · refine .inl ⟨m, hm, fun e => ?_, h⟩
    rw [g.unique m hm l hl e] at h
    have := h.le g.ordered
    omega
  · exact .inr h

/-- Moving `l` keeps every held commit held, once its old head stays held. -/
theorem held_rewind {s s' : State} (g : Good s) {l : HistoryLine} (hl : l ∈ s.lines)
    (hp : s'.parentOf = s.parentOf) (hr : s'.retention = s.retention) (he : s'.evicted = s.evicted)
    (others : ∀ m ∈ s.lines, m.id ≠ l.id → m ∈ s'.lines)
    (kept : Held s' l.head) : ∀ c, Held s c → Held s' c := by
  rintro c (⟨m, hm, h⟩ | ⟨e, hm, h, hlt⟩)
  · by_cases e : m.id = l.id
    · rw [g.unique m hm l hl e] at h
      exact held_below (by rw [hp]; exact h) kept
    · exact .inl ⟨m, others m hm e, by rw [hp]; exact h⟩
  · exact .inr ⟨e, by rw [he]; exact hm, by rw [hp]; exact h, by rw [hr]; exact hlt⟩

/-- Replacing `l` by a line with the same identity and fork point, and
appending at most one fresh line, keeps the invariant when every held
commit stays held. -/
theorem good_moved {s s' : State} (g : Good s) {l l' : HistoryLine} (hl : l ∈ s.lines)
    (hid : l'.id = l.id) (hpar : l'.parent = l.parent) (hfork : l'.forkedAt = l.forkedAt)
    (hhead : l'.head < s.nextCommit) (fresh : Option HistoryLine)
    (mem : ∀ m, m ∈ s'.lines ↔ (m = l' ∨ (m ∈ s.lines ∧ m.id ≠ l.id)) ∨ fresh = some m)
    (hfresh : ∀ m, fresh = some m → m.id = s.nextBranch ∧ m.parent < s.nextBranch ∧
      m.head < s.nextCommit ∧ m.redoTip = none ∧ s'.nextBranch = s.nextBranch + 1)
    (hp : s'.parentOf = s.parentOf) (hn : s'.nextCommit = s.nextCommit)
    (hb : s.nextBranch ≤ s'.nextBranch) (hm : s'.bookmarks = s.bookmarks)
    (hr : s'.retention = s.retention) (he : s'.evicted = s.evicted)
    (held : ∀ c, Held s c → Held s' c)
    (htip : ∀ t, l'.redoTip = some t → Anc s.parentOf l'.head t ∧ l'.head < t ∧ Held s' t)
    (hundone : ∀ u ∈ s'.undone, u ∈ s.undone ∨
      (Held s' u.head ∧ ∀ k, u.keeper = some k →
        ∃ m, fresh = some m ∧ m.id = k ∧ m.forkedAt = u.landing)) : Good s' := by
  refine ⟨by rw [hp]; exact g.ordered, by rw [hn]; exact g.commits, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · intro x hx y hy e
    have old : ∀ z, (z = l' ∨ (z ∈ s.lines ∧ z.id ≠ l.id)) → z.id < s.nextBranch := by
      rintro z (rfl | ⟨hz, _⟩)
      · rw [hid]; exact g.ids l hl
      · exact g.ids z hz
    rcases (mem x).mp hx with ox | fx <;> rcases (mem y).mp hy with oy | fy
    · rcases ox with rfl | ⟨hx, nx⟩ <;> rcases oy with rfl | ⟨hy, ny⟩
      · rfl
      · exact absurd (e.symm.trans hid) ny
      · exact absurd (e.trans hid) nx
      · exact g.unique x hx y hy e
    · have := old x ox; have := (hfresh y fy).1; omega
    · have := old y oy; have := (hfresh x fx).1; omega
    · rw [fx] at fy; injection fy
  · intro x hx
    rcases (mem x).mp hx with (rfl | ⟨hx, _⟩) | fx
    · rw [hid]; exact Nat.lt_of_lt_of_le (g.ids l hl) hb
    · exact Nat.lt_of_lt_of_le (g.ids x hx) hb
    · obtain ⟨h1, _, _, _, h2⟩ := hfresh x fx; omega
  · intro x hx ne
    rcases (mem x).mp hx with (rfl | ⟨hx, _⟩) | fx
    · rw [hid, hpar]; exact g.forks l hl (hid ▸ ne)
    · exact g.forks x hx ne
    · obtain ⟨h1, h2, _⟩ := hfresh x fx; omega
  · intro x hx
    rw [hn]
    rcases (mem x).mp hx with (rfl | ⟨hx, _⟩) | fx
    · exact hhead
    · exact g.heads x hx
    · exact (hfresh x fx).2.2.1
  · intro m h
    rw [hm] at h
    exact ⟨Nat.lt_of_lt_of_le (g.marks m h).1 hb, by rw [hn]; exact (g.marks m h).2⟩
  · intro e h
    rw [he] at h
    rw [hn, hr]
    exact g.gone e h
  · intro x hx t ht
    rw [hp]
    rcases (mem x).mp hx with (rfl | ⟨hx, _⟩) | fx
    · exact htip t ht
    · obtain ⟨h1, h2, h3⟩ := g.tips x hx t ht
      exact ⟨h1, h2, held t h3⟩
    · rw [(hfresh x fx).2.2.2.1] at ht; cases ht
  · intro u hu
    rcases hundone u hu with h | h
    · exact held _ (g.undone u h)
    · exact h.1
  · intro u hu k hk
    rcases hundone u hu with h | h
    · obtain ⟨hlt, hl'⟩ := g.keepers u h k hk
      refine ⟨Nat.lt_of_lt_of_le hlt hb, fun x hx e => ?_⟩
      rcases (mem x).mp hx with (rfl | ⟨hx, _⟩) | fx
      · rw [hfork]; exact hl' l hl (hid ▸ e)
      · exact hl' x hx e
      · have := (hfresh x fx).1; omega
    · obtain ⟨m, fm, hmk, hland⟩ := h.2 k hk
      obtain ⟨hmid, _, _, _, hnb⟩ := hfresh m fm
      refine ⟨by omega, fun x hx e => ?_⟩
      rcases (mem x).mp hx with (rfl | ⟨hx, _⟩) | fx
      · have := g.ids l hl; omega
      · have := g.ids x hx; omega
      · rw [fm] at fx; injection fx with fx; rw [← fx]; exact hland

theorem good_undo {s : State} (g : Good s) {l : HistoryLine} (hl : l ∈ s.lines)
    (h0 : l.head ≠ 0) (span : Nat) : Good (undoOn s l (climb s.parentOf (span + 1) l.head)) := by
  have hlt := climb_lt g.ordered span h0
  have hanc : Anc s.parentOf (climb s.parentOf (span + 1) l.head) l.head := ⟨span + 1, rfl⟩
  generalize climb s.parentOf (span + 1) l.head = to at hlt hanc
  have hh := g.heads l hl
  have tipAbove : ∀ t, l.redoTip = some t → Anc s.parentOf to t ∧ to < t := fun t ht =>
    ⟨hanc.trans (g.tips l hl t ht).1, Nat.lt_trans hlt (g.tips l hl t ht).2.1⟩
  unfold undoOn
  split
  · rename_i hk
    let s' : State := { s with lines := rewind s l to, undone := ⟨l.head, to, none⟩ :: s.undone }
    have mem : ∀ m, m ∈ s'.lines ↔ m = { l with head := to, redoTip := some (l.redoTip.getD l.head) } ∨
        (m ∈ s.lines ∧ m.id ≠ l.id) := fun m => mem_setLine g hl
    have kept : Held s' l.head := by
      cases ht : l.redoTip with
      | some t =>
        have below := (g.tips l hl t ht).1
        rcases tip_held_elsewhere g hl ht with ⟨m, hm, ne, h⟩ | ⟨e, he, h, hr⟩
        · exact .inl ⟨m, (mem m).mpr (.inr ⟨hm, ne⟩), below.trans h⟩
        · exact .inr ⟨e, he, below.trans h, hr⟩
      | none =>
        simp only [ht, Option.isSome_none, Bool.false_or, keeps, recorded, List.any_eq_true,
          List.mem_filter, bne_iff_ne, Bool.and_eq_true, beq_iff_eq] at hk
        obtain ⟨m, ⟨hm, nm⟩, ⟨hpar, _⟩, hhead⟩ := hk
        have : m.id ≠ l.id := by have := g.forks m hm nm; omega
        exact .inl ⟨m, (mem m).mpr (.inr ⟨hm, this⟩), hhead ▸ Anc.refl _ _⟩
    have held := held_rewind g hl (s' := s') rfl rfl rfl
      (fun m hm ne => (mem m).mpr (.inr ⟨hm, ne⟩)) kept
    refine good_moved (s' := s') g hl (l' := { l with head := to, redoTip := some (l.redoTip.getD l.head) })
      rfl rfl rfl (Nat.lt_trans hlt hh) none (by intro m; rw [mem m]; simp) (by simp) rfl rfl
      (Nat.le_refl _) rfl rfl rfl held ?_ ?_
    · intro t ht
      injection ht with ht
      cases hr : l.redoTip with
      | none => simp only [hr, Option.getD_none] at ht; subst ht; exact ⟨hanc, hlt, kept⟩
      | some u =>
        simp only [hr, Option.getD_some] at ht; subst ht
        exact ⟨(tipAbove _ hr).1, (tipAbove _ hr).2, held _ (g.tips l hl _ hr).2.2⟩
    · intro u hu
      rcases List.mem_cons.mp hu with rfl | hu
      · exact .inr ⟨kept, by simp⟩
      · exact .inl hu
  · rename_i hk
    have ht : l.redoTip = none := by
      cases h : l.redoTip with
      | none => rfl
      | some t => simp [h] at hk
    let keeper : HistoryLine := ⟨s.nextBranch, l.id, l.head, none, to⟩
    let s' : State := { s with
      lines := rewind s l to ++ [keeper]
      nextBranch := s.nextBranch + 1
      undone := ⟨l.head, to, some s.nextBranch⟩ :: s.undone }
    have mem : ∀ m, m ∈ s'.lines ↔ (m = { l with head := to, redoTip := some (l.redoTip.getD l.head) } ∨
        (m ∈ s.lines ∧ m.id ≠ l.id)) ∨ some keeper = some m := by
      intro m
      show m ∈ rewind s l to ++ [keeper] ↔ _
      rw [List.mem_append, rewind, mem_setLine g hl]
      simp [eq_comm]
    have kept : Held s' l.head := .inl ⟨keeper, (mem _).mpr (.inr rfl), Anc.refl _ _⟩
    have held := held_rewind g hl (s' := s') rfl rfl rfl
      (fun m hm ne => (mem m).mpr (.inl (.inr ⟨hm, ne⟩))) kept
    refine good_moved (s' := s') g hl (l' := { l with head := to, redoTip := some (l.redoTip.getD l.head) })
      rfl rfl rfl (Nat.lt_trans hlt hh) (some keeper) mem ?_ rfl rfl (Nat.le_succ _) rfl rfl rfl held ?_ ?_
    · intro m hm
      injection hm with hm
      subst hm
      exact ⟨rfl, g.ids l hl, hh, rfl, rfl⟩
    · intro t h
      simp only [ht, Option.getD_none, Option.some.injEq] at h
      subst h
      exact ⟨hanc, hlt, kept⟩
    · intro u hu
      rcases List.mem_cons.mp hu with rfl | hu
      · refine .inr ⟨kept, fun k hk => ?_⟩
        injection hk with hk
        exact ⟨keeper, rfl, hk, rfl⟩
      · exact .inl hu

theorem good_redo {s : State} (g : Good s) {l : HistoryLine} (hl : l ∈ s.lines) {tip to : Nat}
    (ht : l.redoTip = some tip) (hup : Anc s.parentOf l.head to) (hto : Anc s.parentOf to tip) :
    Good (redoOn s l tip to) := by
  obtain ⟨_, _, hd⟩ := g.tips l hl tip ht
  let l' : HistoryLine := { l with head := to, redoTip := if to = tip then none else some tip }
  have mem : ∀ m, m ∈ (redoOn s l tip to).lines ↔ m = l' ∨ (m ∈ s.lines ∧ m.id ≠ l.id) :=
    fun m => mem_setLine g hl
  have kept : Held (redoOn s l tip to) l.head := .inl ⟨l', (mem _).mpr (.inl rfl), hup⟩
  have held := held_rewind g hl (s' := redoOn s l tip to) rfl rfl rfl
    (fun m hm ne => (mem m).mpr (.inr ⟨hm, ne⟩)) kept
  have below : to < s.nextCommit := Nat.lt_of_le_of_lt (hto.le g.ordered) (held_known g hd)
  refine good_moved g hl (l' := l') rfl rfl rfl below none (by intro m; rw [mem m]; simp) (by simp)
    rfl rfl (Nat.le_refl _) rfl rfl rfl held ?_ (fun u hu => .inl hu)
  intro t h
  simp only [l'] at h
  split at h
  · cases h
  · rename_i ne
    injection h with h
    subst h
    exact ⟨hto, Nat.lt_of_le_of_ne (hto.le g.ordered) ne, held _ hd⟩

/-- Appending a fresh line at a known commit, under a known branch. -/
theorem good_fork {s : State} (g : Good s) {parent commit : Nat} (hp : parent < s.nextBranch)
    (hc : commit < s.nextCommit) : Good (forkLine s parent commit) := by
  have mem : ∀ m, m ∈ (forkLine s parent commit).lines ↔
      m ∈ s.lines ∨ m = ⟨s.nextBranch, parent, commit, none, commit⟩ := by
    intro m; simp [forkLine]
  have held : ∀ c, Held s c → Held (forkLine s parent commit) c := by
    rintro c (⟨m, hm, h⟩ | h)
    · exact .inl ⟨m, (mem m).mpr (.inl hm), h⟩
    · exact .inr h
  refine ⟨g.ordered, g.commits, ?_, ?_, ?_, ?_, ?_, g.gone, ?_, fun u hu => held _ (g.undone u hu), ?_⟩
  · intro x hx y hy e
    rcases (mem x).mp hx with hx | rfl <;> rcases (mem y).mp hy with hy | rfl
    · exact g.unique x hx y hy e
    · exact absurd e (Nat.ne_of_lt (g.ids x hx))
    · exact absurd e.symm (Nat.ne_of_lt (g.ids y hy))
    · rfl
  · intro x hx
    rcases (mem x).mp hx with hx | rfl
    · exact Nat.lt_succ_of_lt (g.ids x hx)
    · exact Nat.lt_succ_self _
  · intro x hx ne
    rcases (mem x).mp hx with hx | rfl
    · exact g.forks x hx ne
    · exact hp
  · intro x hx
    rcases (mem x).mp hx with hx | rfl
    · exact g.heads x hx
    · exact hc
  · exact fun m hm => ⟨Nat.lt_succ_of_lt (g.marks m hm).1, (g.marks m hm).2⟩
  · intro x hx t ht
    rcases (mem x).mp hx with hx | rfl
    · obtain ⟨h1, h2, h3⟩ := g.tips x hx t ht
      exact ⟨h1, h2, held t h3⟩
    · cases ht
  · intro u hu k hk
    obtain ⟨hlt, h⟩ := g.keepers u hu k hk
    refine ⟨Nat.lt_succ_of_lt hlt, fun x hx e => ?_⟩
    rcases (mem x).mp hx with hx | rfl
    · exact h x hx e
    · exact absurd e (Nat.ne_of_gt hlt)

theorem good_bookmark {s : State} (g : Good s) (name : Nat) {l : HistoryLine} (hl : l ∈ s.lines) :
    Good (addBookmark s name l) := by
  refine ⟨g.ordered, g.commits, g.unique, fun x hx => Nat.lt_succ_of_lt (g.ids x hx), g.forks,
    g.heads, ?_, g.gone, g.tips, g.undone, fun u hu k hk =>
      ⟨Nat.lt_succ_of_lt (g.keepers u hu k hk).1, (g.keepers u hu k hk).2⟩⟩
  intro m hm
  rcases List.mem_append.mp hm with hm | hm
  · exact ⟨Nat.lt_succ_of_lt (g.marks m hm).1, (g.marks m hm).2⟩
  · rw [List.mem_singleton.mp hm]
    exact ⟨Nat.lt_succ_of_lt (g.ids l hl), g.heads l hl⟩

theorem good_dropBookmark {s : State} (g : Good s) (name : Nat) : Good (dropBookmark s name) :=
  ⟨g.ordered, g.commits, g.unique, g.ids, g.forks, g.heads,
    fun m hm => g.marks m (List.mem_filter.mp hm).1, g.gone, g.tips, g.undone, g.keepers⟩

/-! Retention. -/

theorem evict_mem (spared : List Nat) : ∀ n ls l,
    l ∈ ls ↔ l ∈ (evict spared n ls).1 ∨ l ∈ (evict spared n ls).2
  | 0, ls, l => by simp [evict]
  | _ + 1, [], l => by simp [evict]
  | n + 1, x :: ls, l => by
    unfold evict
    split
    · simp only [List.mem_cons, evict_mem spared (n + 1) ls l, or_assoc]
    · simp only [List.mem_cons, evict_mem spared n ls l]
      constructor
      · rintro (h | h | h)
        · exact .inr (.inl h)
        · exact .inl h
        · exact .inr (.inr h)
      · rintro (h | h | h)
        · exact .inr (.inl h)
        · exact .inl h
        · exact .inr (.inr h)

theorem evict_spares (spared : List Nat) : ∀ n ls, ∀ l ∈ (evict spared n ls).2,
    0 < n ∧ l.id ≠ MAIN ∧ l.id ∉ spared
  | 0, ls, l, h => by simp [evict] at h
  | _ + 1, [], l, h => by simp [evict] at h
  | n + 1, x :: ls, l, h => by
    unfold evict at h
    split at h
    · exact evict_spares spared (n + 1) ls l h
    · rename_i hk
      rcases List.mem_cons.mp h with rfl | h
      · simp only [Bool.or_eq_true, beq_iff_eq, List.contains_iff_mem, not_or] at hk
        exact ⟨Nat.succ_pos _, hk⟩
      · exact ⟨Nat.succ_pos _, (evict_spares spared n ls l h).2⟩

theorem good_truncate {s : State} (g : Good s) (spared : List Nat) : Good (truncate s spared) := by
  have sub : ∀ l ∈ (truncate s spared).lines, l ∈ s.lines := fun l h =>
    (evict_mem spared _ s.lines l).mpr (.inl h)
  have held : ∀ c, Held s c → Held (truncate s spared) c := by
    rintro c (⟨m, hm, h⟩ | ⟨e, he, h, hr⟩)
    · rcases (evict_mem spared ((recorded s).length - s.retention) s.lines m).mp hm with hk | hk
      · exact .inl ⟨m, hk, h⟩
      · have := (evict_spares spared _ _ m hk).1
        exact .inr ⟨⟨m.id, m.head, (recorded s).length⟩,
          List.mem_append.mpr (.inl (List.mem_map.mpr ⟨m, hk, rfl⟩)), h,
          show s.retention < (recorded s).length by omega⟩
    · exact .inr ⟨e, List.mem_append.mpr (.inr he), h, hr⟩
  refine ⟨g.ordered, g.commits, fun x hx y hy => g.unique x (sub x hx) y (sub y hy),
    fun x hx => g.ids x (sub x hx), fun x hx => g.forks x (sub x hx),
    fun x hx => g.heads x (sub x hx), g.marks, ?_, ?_, fun u hu => held _ (g.undone u hu), ?_⟩
  · intro e he
    rcases List.mem_append.mp he with he | he
    · obtain ⟨m, hm, rfl⟩ := List.mem_map.mp he
      have := (evict_spares spared _ _ m hm).1
      exact ⟨g.heads m ((evict_mem spared _ s.lines m).mpr (.inr hm)),
        show s.retention < (recorded s).length by omega⟩
    · exact g.gone e he
  · intro x hx t ht
    obtain ⟨h1, h2, h3⟩ := g.tips x (sub x hx) t ht
    exact ⟨h1, h2, held t h3⟩
  · exact fun u hu k hk => ⟨(g.keepers u hu k hk).1, fun x hx => (g.keepers u hu k hk).2 x (sub x hx)⟩

/-! Every event keeps the invariant. -/

/-- What every act on a live line keeps, the authorized move keeps. -/
theorem onLine_preserves {P : State → Prop} {s : State} (h : P s) {who : Principal} {b : Nat}
    {act : HistoryLine → Step} (ha : ∀ l, l ∈ s.lines → P (act l).1) : P (onLine s who b act).1 := by
  unfold onLine
  split
  · exact h
  · split
    · rename_i l hl
      exact ha l (mem_of_lineOf hl).1
    · exact h

theorem onBookmark_preserves {P : State → Prop} {gov : Governs} {s : State} (h : P s)
    {who : Principal} {name : Nat} {act : Bookmark → State}
    (ha : ∀ m, m ∈ s.bookmarks → P (act m)) : P (onBookmark gov s who name act).1 := by
  unfold onBookmark
  split
  · exact h
  · rename_i m hm
    split
    · split
      · exact h
      · exact ha m (List.mem_of_find?_eq_some hm)
    · exact h

theorem good_redoLine {s : State} (g : Good s) (back : Nat) (l : HistoryLine) (hl : l ∈ s.lines) :
    Good (redoLine s back l).1 := by
  unfold redoLine
  split
  · exact g
  · rename_i tip ht
    split
    · rename_i hk
      rw [Bool.and_eq_true] at hk
      exact good_redo g hl ht (anc_of_isAnc hk.1) ⟨back, rfl⟩
    · exact g

theorem good_step {s : State} (g : Good s) (e : Event) : Good (step s e) := by
  unfold step attempt
  split
  · exact onLine_preserves g (fun l hl => good_commit g hl)
  · refine onLine_preserves g (fun l hl => ?_)
    split
    · exact g
    · rename_i h0
      exact good_undo g hl h0 _
  · exact onLine_preserves g (good_redoLine g _)
  · split
    · exact g
    · split
      · exact onLine_preserves g (good_redoLine g _)
      · split <;> exact g
  · exact good_truncate g _
  · refine onLine_preserves g (fun l hl => ?_)
    split
    · exact g
    · exact good_bookmark g _ hl
  · exact onBookmark_preserves g (fun m hm => good_fork g (g.marks m hm).1 (g.marks m hm).2)
  · exact onBookmark_preserves g (fun m _ => good_dropBookmark g _)

theorem good_runFrom : ∀ (events : List Event) {s : State}, Good s → Good (runFrom s events)
  | [], _, g => g
  | e :: events, _, g => good_runFrom events (good_step g e)

/-- The invariant holds after any interleaving, from a fresh home. -/
theorem reachable_good (retention : Nat) (events : List Event) : Good (run retention events) :=
  good_runFrom events (good_init retention)

/-! The guarantees. -/

/-- **No lost future.** After any interleaving, every commit an undo rewound
past, down to its landing and below, is held by a live line, or went with a
line retention deleted while the home recorded more lines than it retains.
With no line deleted, every one is recoverable. -/
theorem undo_preserves_future (retention : Nat) (events : List Event) :
    ∀ u ∈ (run retention events).undone, ∀ c, Anc (run retention events).parentOf c u.head →
      (Recoverable (run retention events) c ∨ PastRetention (run retention events) c) ∧
      ((run retention events).evicted = [] → Recoverable (run retention events) c) := by
  intro u hu c hc
  have h := held_below hc ((reachable_good retention events).undone u hu)
  refine ⟨h, fun none => ?_⟩
  rcases h with h | ⟨e, he, _⟩
  · exact h
  · rw [none] at he; cases he

/-- **Exact fork points.** After any interleaving, the keeper line an undo
forked records exactly the commit that undo landed on. -/
theorem forked_at_exact (retention : Nat) (events : List Event) :
    ∀ u ∈ (run retention events).undone, ∀ k, u.keeper = some k →
      ∀ l ∈ (run retention events).lines, l.id = k → l.forkedAt = u.landing :=
  fun u hu k hk => ((reachable_good retention events).keepers u hu k hk).2

/-- **Retention spares.** A truncation deletes no line it was told to spare,
never main, and nothing at all while the home is within its retention. -/
theorem truncation_spares_kept (s : State) (spared : List Nat) :
    (∀ l ∈ s.lines, l.id = MAIN ∨ l.id ∈ spared → l ∈ (truncate s spared).lines) ∧
    ((recorded s).length ≤ s.retention → (truncate s spared).lines = s.lines) := by
  refine ⟨fun l hl hk => ?_, fun hle => ?_⟩
  · rcases (evict_mem spared ((recorded s).length - s.retention) s.lines l).mp hl with h | h
    · exact h
    · obtain ⟨_, h1, h2⟩ := evict_spares spared _ _ l h
      exact (hk.elim h1 h2).elim
  · simp only [truncate, Nat.sub_eq_zero_of_le hle, evict]

/-! Bookmarks. -/

theorem bookmark_pin_is_branch {s : State} {name : Nat} {m : Bookmark}
    (h : bookmarkOf s name = some m) : isBranch s m.pin = true := by
  simp only [isBranch, Bool.or_eq_true, List.any_eq_true]
  exact .inr ⟨m, List.mem_of_find?_eq_some h, by simp⟩

theorem find_append {l m : List Bookmark} {f : Bookmark → Bool} {x : Bookmark}
    (h : l.find? f = some x) : (l ++ m).find? f = some x := by
  rw [List.find?_append, h]; rfl

theorem find_filter {name other : Nat} (ne : other ≠ name) (marks : List Bookmark) :
    (marks.filter (·.name != other)).find? (·.name == name) = marks.find? (·.name == name) := by
  induction marks with
  | nil => rfl
  | cons x xs ih =>
    by_cases hx : x.name = other
    · have : ¬x.name = name := fun e => ne (hx.symm.trans e)
      simp [hx, ih, show ¬other = name from ne]
    · simp [hx, List.find?_cons, ih]

/-- Every event but the bookmark's own removal leaves it as it is. -/
theorem bookmark_step {s : State} {name : Nat} {m : Bookmark} (h : bookmarkOf s name = some m)
    (e : Event) (hne : e.op ≠ .removeBookmark name) : bookmarkOf (step s e) name = some m := by
  have redo : ∀ back l, l ∈ s.lines → bookmarkOf (redoLine s back l).1 name = some m := by
    intro back l _
    unfold redoLine
    split
    · exact h
    · split <;> exact h
  unfold step attempt
  split
  · exact onLine_preserves (P := fun s => bookmarkOf s name = some m) h (fun l _ => h)
  · refine onLine_preserves (P := fun s => bookmarkOf s name = some m) h (fun l _ => ?_)
    split
    · exact h
    · unfold undoOn; split <;> exact h
  · exact onLine_preserves (P := fun s => bookmarkOf s name = some m) h (redo _)
  · split
    · exact h
    · split
      · exact onLine_preserves (P := fun s => bookmarkOf s name = some m) h (redo _)
      · split <;> exact h
  · exact h
  · refine onLine_preserves (P := fun s => bookmarkOf s name = some m) h (fun l _ => ?_)
    split
    · exact h
    · exact find_append h
  · exact onBookmark_preserves (P := fun s => bookmarkOf s name = some m) h (fun _ _ => h)
  · rename_i other hop
    have ne : other ≠ name := fun e' => hne (by rw [hop, e'])
    unfold removeBookmark onBookmark
    split
    · exact h
    · rename_i x hx
      have hn : x.name = other := by simpa using List.find?_some hx
      split
      · split
        · exact h
        · show bookmarkOf (dropBookmark s x.name) name = some m
          rw [hn]
          exact (find_filter ne s.bookmarks).trans h
      · exact h

theorem bookmark_runFrom {name : Nat} {m : Bookmark} : ∀ (events : List Event) {s : State},
    bookmarkOf s name = some m → (∀ e ∈ events, e.op ≠ .removeBookmark name) →
    bookmarkOf (runFrom s events) name = some m
  | [], _, h, _ => h
  | e :: events, _, h, hk => bookmark_runFrom events (bookmark_step h e (hk e List.mem_cons_self))
      (fun x hx => hk x (List.mem_cons_of_mem _ hx))

/-- **Bookmarks outlive their origin.** Once made, a bookmark keeps its
origin, pin and commit through any events but its own removal. When its
origin line is gone its pin governs it, and a principal who may see and move
the pin succeeds: go-to opens a new line exactly at the bookmarked commit
with the bookmark still there, and remove deletes exactly the bookmark. -/
theorem bookmark_survives_origin_truncation (retention : Nat) (before after : List Event)
    (name : Nat) (m : Bookmark) (made : bookmarkOf (run retention before) name = some m)
    (kept : ∀ e ∈ after, e.op ≠ .removeBookmark name) :
    let s := runFrom (run retention before) after
    bookmarkOf s name = some m ∧
    (lineOf s m.origin = none → governs s m = m.pin ∧
      ∀ who : Principal, who.mayRead m.pin = true → who.mayMove m.pin = true →
        (∃ s', gotoBookmark governs s who name = (s', none) ∧
          (∃ l ∈ s'.lines, l.head = m.commit ∧ l ∉ s.lines) ∧ bookmarkOf s' name = some m) ∧
        (∃ s', removeBookmark governs s who name = (s', none) ∧
          bookmarkOf s' name = none ∧ s'.lines = s.lines)) := by
  dsimp only
  have g := good_runFrom after (reachable_good retention before)
  have now := bookmark_runFrom after made kept
  generalize runFrom (run retention before) after = s at g now
  refine ⟨now, fun gone => ?_⟩
  have pin : governs s m = m.pin := by simp [governs, gone]
  refine ⟨pin, fun who hr hm => ?_⟩
  have free : refusesMove s who (governs s m) = none := by
    simp [refusesMove, pin, bookmark_pin_is_branch now, hm]
  refine ⟨⟨forkLine s m.origin m.commit, by simp [gotoBookmark, onBookmark, now, hr, free],
    ⟨_, List.mem_append.mpr (.inr (List.mem_singleton.mpr rfl)), rfl, fun h => ?_⟩, now⟩,
    ⟨dropBookmark s m.name, by simp [removeBookmark, onBookmark, now, hr, free], ?_, rfl⟩⟩
  · exact absurd (g.ids _ h) (Nat.lt_irrefl _)
  · have hn : m.name = name := by simpa using List.find?_some now
    show (s.bookmarks.filter (·.name != m.name)).find? (·.name == name) = none
    rw [hn, List.find?_eq_none]
    intro x hx
    simpa using (List.mem_filter.mp hx).2

/-- **Read-only viewers change nothing.** In every reachable state, go-to
and remove by a principal who may move no branch are refused, and every
branch head, redo tip, line and bookmark is as it was. -/
theorem readonly_goto_preserves_history (retention : Nat) (events : List Event) (who : Principal)
    (viewer : who.ReadOnly) (name : Nat) (op : Op)
    (hop : op = .gotoBookmark name ∨ op = .removeBookmark name) :
    let s := run retention events
    let after := attempt s ⟨who, op⟩
    (∃ refusal, after.2 = some refusal) ∧
    (∀ b, branchHead after.1 b = branchHead s b) ∧ (∀ b, redoTip after.1 b = redoTip s b) ∧
    after.1.lines = s.lines ∧ after.1.bookmarks = s.bookmarks := by
  dsimp only
  generalize run retention events = s
  have same : ∀ act : Bookmark → State, ∃ refusal,
      onBookmark governs s who name act = (s, some refusal) := by
    intro act
    unfold onBookmark
    split
    · exact ⟨_, rfl⟩
    · split
      · split
        · exact ⟨_, rfl⟩
        · rename_i h
          simp only [refusesMove, viewer _] at h
          split at h <;> simp at h
      · exact ⟨_, rfl⟩
  rcases hop with rfl | rfl
  · obtain ⟨r, h⟩ := same (fun m => forkLine s m.origin m.commit)
    have e : attempt s ⟨who, .gotoBookmark name⟩ = (s, some r) := h
    rw [e]
    exact ⟨⟨r, rfl⟩, fun _ => rfl, fun _ => rfl, rfl, rfl⟩
  · obtain ⟨r, h⟩ := same (fun m => dropBookmark s m.name)
    have e : attempt s ⟨who, .removeBookmark name⟩ = (s, some r) := h
    rw [e]
    exact ⟨⟨r, rfl⟩, fun _ => rfl, fun _ => rfl, rfl, rfl⟩

/-! Counterexamples for the bookmark rules. Principal `writer` may do
anything, `viewer` may read everything and move nothing, and `stranger` may
do neither. -/

def writer : Principal := ⟨fun _ => true, fun _ => true⟩

def viewer : Principal := ⟨fun _ => false, fun _ => true⟩

def stranger : Principal := ⟨fun _ => false, fun _ => false⟩

def eventsOf (who : Principal) (ops : List Op) : List Event := ops.map (fun op => ⟨who, op⟩)

/-- A bookmark on keeper line 1, whose line a home that retains nothing then
deletes. -/
def truncatedOrigin : State :=
  run 0 (eventsOf writer [.commit 0, .undo 0 0, .createBookmark 1 7, .truncate []])

/-- The check that asks the origin alone. -/
def originOnly : Governs := fun _ m => m.origin

/-- **The pin fallback is load-bearing.** A reachable home holds a bookmark
whose origin was truncated. Asking the origin alone refuses even a principal
who may do anything, so the bookmark can be neither visited nor removed;
falling back to the pin does both. -/
theorem origin_only_authority_strands_bookmark :
    bookmarkOf truncatedOrigin 7 = some ⟨7, 1, 2, 1⟩ ∧ lineOf truncatedOrigin 1 = none ∧
      (gotoBookmark originOnly truncatedOrigin writer 7).2 = some .unknownBranch ∧
      (removeBookmark originOnly truncatedOrigin writer 7).2 = some .unknownBranch ∧
      (gotoBookmark governs truncatedOrigin writer 7).2 = none ∧
      (removeBookmark governs truncatedOrigin writer 7).2 = none := by
  decide

/-- Go-to that forks the line and asks for authority afterwards. -/
def gotoForkFirst (s : State) (who : Principal) (name : Nat) : Step :=
  match bookmarkOf s name with
  | none => (s, some .unknownBookmark)
  | some m => (forkLine s m.origin m.commit, refusesMove s who (governs s m))

/-- **Authority before effects is load-bearing.** Forking first refuses the
viewer all the same, yet leaves a new line in everyone's history. -/
theorem fork_before_authority_leaks_line :
    (gotoForkFirst truncatedOrigin viewer 7).2 = some .denied ∧
      (gotoForkFirst truncatedOrigin viewer 7).1.lines ≠ truncatedOrigin.lines ∧
      (gotoBookmark governs truncatedOrigin viewer 7).2 = some .denied ∧
      (gotoBookmark governs truncatedOrigin viewer 7).1.lines = truncatedOrigin.lines := by
  decide

/-! The undo as three publications: fork the keeper, undo, settle the
keeper's fork point. Any events, other undos included, may fall between. -/

/-- An undo under way on `line`: its keeper, and its receipt's landing once
the undo itself is published. -/
structure Flight where
  line : Nat
  keeper : Nat
  receipt : Option Nat
  deriving DecidableEq, Repr

structure Head where
  commit : Nat
  generation : Nat
  deriving DecidableEq

/-- A slot identifies a publication attempt, including refusals. The indexed
receipts are ghost history of what callers retain across later publications. -/
structure Split where
  state : State
  flights : List Flight
  generation : Nat → Nat := fun _ => 0
  slot : Nat := 0
  issued : Nat → Nat → Option Head := fun _ _ => none
  selected : Nat := MAIN

def currentHead (r : Split) (line : Nat) : Option Head :=
  (branchHead r.state line).map fun c => ⟨c, r.generation line⟩

/-- The fork point settlement records, given the receipt's landing. -/
abbrev Settlement := State → Flight → Nat → Nat

/-- The landing the undo's own receipt names. -/
def fromReceipt : Settlement := fun _ _ landing => landing

/-- The branch's head, read again after the undo. -/
def fromRereadHead : Settlement := fun s f landing => (branchHead s f.line).getD landing

/-- `whole` is any atomic event; the other three are one split undo. -/
inductive SplitOp where
  | whole (e : Event)
  | fork (line span : Nat)
  | publish (keeper span : Nat)
  | settle (keeper : Nat)
  | expectedUndo (line span : Nat) (seen : Head)
  | switch (line : Nat)

def splitFork (r : Split) (line span : Nat) (l : HistoryLine) : Split where
  state := { r.state with
    lines := r.state.lines ++
      [⟨r.state.nextBranch, line, l.head, none, climb r.state.parentOf (span + 1) l.head⟩]
    nextBranch := r.state.nextBranch + 1 }
  flights := ⟨line, r.state.nextBranch, none⟩ :: r.flights

def splitPublish (r : Split) (f : Flight) (l : HistoryLine) (to : Nat) : Split where
  state := { r.state with
    lines := rewind r.state l to
    undone := ⟨l.head, to, some f.keeper⟩ :: r.state.undone }
  flights := r.flights.map (fun g => if g.keeper = f.keeper then { g with receipt := some to } else g)

def splitSettle (r : Split) (keeper forkedAt : Nat) : Split where
  state := { r.state with lines := setLine r.state keeper (fun l => { l with forkedAt := forkedAt }) }
  flights := r.flights.filter (·.keeper != keeper)

def flightOf (r : Split) (keeper : Nat) : Option Flight := r.flights.find? (·.keeper == keeper)

def treeStep (rule : Settlement) (r : Split) : SplitOp → Split
  | .expectedUndo line span seen =>
    if currentHead r line = some seen then
      { r with state := step r.state ⟨writer, .undo line span⟩ }
    else r
  | .switch _ => r
  | .whole e => { r with state := step r.state e }
  | .fork line span =>
    match lineOf r.state line with
    | some l => if l.head = 0 then r else splitFork r line span l
    | none => r
  | .publish keeper span =>
    match flightOf r keeper with
    | some ⟨line, k, none⟩ =>
      match lineOf r.state line with
      | some l =>
        if l.head = 0 then r
        else splitPublish r ⟨line, k, none⟩ l (climb r.state.parentOf (span + 1) l.head)
      | none => r
    | _ => r
  | .settle keeper =>
    match flightOf r keeper with
    | some ⟨line, k, some landing⟩ => splitSettle r k (rule r.state ⟨line, k, some landing⟩ landing)
    | _ => r

/-- Opening and deleting a line are not movements. Compare the two roots
at the publication boundary, including for split undos and whole events. -/
def movement (before after : State) (line : Nat) : Option Nat :=
  match branchHead before line, branchHead after line with
  | some old, some new => if old = new then none else some new
  | _, _ => none

def splitStep (rule : Settlement) (r : Split) (op : SplitOp) : Split :=
  let next := treeStep rule r op
  let moved := movement r.state next.state
  let gen := fun b => if (moved b).isSome then r.generation b + 1 else r.generation b
  { next with
    selected := match op with | .switch line => line | _ => r.selected
    generation := gen
    slot := r.slot + 1
    issued := fun i b => if i = r.slot then (moved b).map fun c => ⟨c, gen b⟩
                         else r.issued i b }

def runSplit (rule : Settlement) (retention : Nat) (ops : List SplitOp) : Split :=
  ops.foldl (splitStep rule) { state := init retention, flights := [] }

/-- What an event may do to identities and fork points: every line it leaves
is an old one with its fork point, or carries a fresh id; every undo it logs
is an old one, or has a fresh keeper forked at its landing. -/
structure Frame (s s' : State) : Prop where
  grows : s.nextBranch ≤ s'.nextBranch
  lines : ∀ l' ∈ s'.lines, (∃ l ∈ s.lines, l.id = l'.id ∧ l.forkedAt = l'.forkedAt) ∨
    (s.nextBranch ≤ l'.id ∧ l'.id < s'.nextBranch)
  undone : ∀ u ∈ s'.undone, u ∈ s.undone ∨ ∀ k, u.keeper = some k →
    s.nextBranch ≤ k ∧ k < s'.nextBranch ∧ ∀ l' ∈ s'.lines, l'.id = k → l'.forkedAt = u.landing

theorem Frame.refl (s : State) : Frame s s :=
  ⟨Nat.le_refl _, fun l' h => .inl ⟨l', h, rfl, rfl⟩, fun _ h => .inl h⟩

theorem setLine_old {s : State} {b : Nat} {f : HistoryLine → HistoryLine}
    (hf : ∀ l, (f l).id = l.id ∧ (f l).forkedAt = l.forkedAt) :
    ∀ l' ∈ setLine s b f, ∃ l ∈ s.lines, l.id = l'.id ∧ l.forkedAt = l'.forkedAt := by
  intro l' h
  obtain ⟨l, hl, rfl⟩ := List.mem_map.mp h
  split
  · exact ⟨l, hl, (hf l).1.symm, (hf l).2.symm⟩
  · exact ⟨l, hl, rfl, rfl⟩

theorem frame_undo {s : State} (ids : ∀ l ∈ s.lines, l.id < s.nextBranch) (l : HistoryLine)
    (to : Nat) : Frame s (undoOn s l to) := by
  have old := setLine_old (s := s) (b := l.id)
    (f := fun m => { m with head := to, redoTip := some (l.redoTip.getD l.head) }) (fun _ => ⟨rfl, rfl⟩)
  unfold undoOn
  split
  · refine ⟨Nat.le_refl _, fun l' h => .inl (old l' h), fun u hu => ?_⟩
    rcases List.mem_cons.mp hu with rfl | hu
    · exact .inr (by simp)
    · exact .inl hu
  · refine ⟨Nat.le_succ _, fun l' h => ?_, fun u hu => ?_⟩
    · rcases List.mem_append.mp h with h | h
      · exact .inl (old l' h)
      · rw [List.mem_singleton.mp h]
        exact .inr ⟨Nat.le_refl _, Nat.lt_succ_self _⟩
    · rcases List.mem_cons.mp hu with rfl | hu
      · refine .inr fun k hk => ?_
        injection hk with hk
        subst hk
        refine ⟨Nat.le_refl _, Nat.lt_succ_self _, fun l' h e => ?_⟩
        rcases List.mem_append.mp h with h | h
        · obtain ⟨m, hm, hid, _⟩ := old l' h
          have := ids m hm
          omega
        · rw [List.mem_singleton.mp h]
      · exact .inl hu

theorem frame_redoLine (s : State) (back : Nat) (l : HistoryLine) : Frame s (redoLine s back l).1 := by
  unfold redoLine
  split
  · exact .refl s
  · split
    · rename_i tip _ _
      exact ⟨Nat.le_refl _, fun l' h => .inl (setLine_old (b := l.id) (f := fun m =>
        { m with head := climb s.parentOf back tip,
                 redoTip := if climb s.parentOf back tip = tip then none else some tip })
        (fun _ => ⟨rfl, rfl⟩) l' h), fun _ h => .inl h⟩
    · exact .refl s

theorem frame_step {s : State} (ids : ∀ l ∈ s.lines, l.id < s.nextBranch) (e : Event) :
    Frame s (step s e) := by
  unfold step attempt
  split
  · exact onLine_preserves (P := Frame s) (.refl s) (fun l _ => ⟨Nat.le_refl _,
      fun l' h => .inl (setLine_old (b := l.id)
        (f := fun m => { m with head := s.nextCommit, redoTip := none })
        (fun _ => ⟨rfl, rfl⟩) l' h), fun _ h => .inl h⟩)
  · refine onLine_preserves (P := Frame s) (.refl s) (fun l _ => ?_)
    split
    · exact .refl s
    · exact frame_undo ids l _
  · exact onLine_preserves (P := Frame s) (.refl s) (fun l _ => frame_redoLine s _ l)
  · split
    · exact .refl s
    · split
      · exact onLine_preserves (P := Frame s) (.refl s) (fun l _ => frame_redoLine s _ l)
      · split <;> exact .refl s
  · exact ⟨Nat.le_refl _, fun l' h => .inl ⟨l', (evict_mem _ _ s.lines l').mpr (.inl h), rfl, rfl⟩,
      fun _ h => .inl h⟩
  · refine onLine_preserves (P := Frame s) (.refl s) (fun l _ => ?_)
    split
    · exact .refl s
    · exact ⟨Nat.le_succ _, fun l' h => .inl ⟨l', h, rfl, rfl⟩, fun _ h => .inl h⟩
  · refine onBookmark_preserves (P := Frame s) (.refl s) (fun m _ => ⟨Nat.le_succ _, fun l' h => ?_,
      fun _ h => .inl h⟩)
    rcases List.mem_append.mp h with h | h
    · exact .inl ⟨l', h, rfl, rfl⟩
    · rw [List.mem_singleton.mp h]
      exact .inr ⟨Nat.le_refl _, Nat.lt_succ_self _⟩
  · exact onBookmark_preserves (P := Frame s) (.refl s) (fun m _ => ⟨Nat.le_refl _,
      fun l' h => .inl ⟨l', h, rfl, rfl⟩, fun _ h => .inl h⟩)

/-- Each logged undo either is in flight with its landing on its receipt, or
its keeper, no longer in flight, records that landing. -/
structure Sound (r : Split) : Prop where
  ids : ∀ l ∈ r.state.lines, l.id < r.state.nextBranch
  keepers : ∀ f ∈ r.flights, f.keeper < r.state.nextBranch
  single : ∀ f ∈ r.flights, ∀ g ∈ r.flights, f.keeper = g.keeper → f = g
  unpublished : ∀ f ∈ r.flights, f.receipt = none → ∀ u ∈ r.state.undone, u.keeper ≠ some f.keeper
  logged : ∀ u ∈ r.state.undone, ∀ k, u.keeper = some k → k < r.state.nextBranch ∧
    ((∃ f ∈ r.flights, f.keeper = k ∧ f.receipt = some u.landing) ∨
      ((∀ f ∈ r.flights, f.keeper ≠ k) ∧ ∀ l ∈ r.state.lines, l.id = k → l.forkedAt = u.landing))

theorem sound_whole {r : Split} (h : Sound r) (e : Event) :
    Sound { r with state := step r.state e } := by
  have fr := frame_step h.ids e
  refine ⟨fun l' hl' => ?_, fun f hf => Nat.lt_of_lt_of_le (h.keepers f hf) fr.grows, h.single, ?_, ?_⟩
  · rcases fr.lines l' hl' with ⟨l, hl, hid, _⟩ | ⟨_, hlt⟩
    · exact hid ▸ Nat.lt_of_lt_of_le (h.ids l hl) fr.grows
    · exact hlt
  · intro f hf hr u hu e
    rcases fr.undone u hu with hu | hu
    · exact h.unpublished f hf hr u hu e
    · have := (hu _ e).1
      have := h.keepers f hf
      omega
  · intro u hu k hk
    rcases fr.undone u hu with hu | hu
    · obtain ⟨hlt, hc⟩ := h.logged u hu k hk
      refine ⟨Nat.lt_of_lt_of_le hlt fr.grows, hc.imp id fun ⟨hn, hl⟩ => ⟨hn, fun l' hl' e' => ?_⟩⟩
      rcases fr.lines l' hl' with ⟨l, hm, hid, hfk⟩ | ⟨hge, _⟩
      · exact hfk ▸ hl l hm (hid.trans e')
      · omega
    · obtain ⟨hge, hlt, hl⟩ := hu k hk
      refine ⟨hlt, .inr ⟨fun f hf e' => ?_, hl⟩⟩
      have := h.keepers f hf
      omega

theorem sound_fork {r : Split} (h : Sound r) (line span : Nat) (l : HistoryLine) :
    Sound (splitFork r line span l) := by
  refine ⟨?_, ?_, ?_, ?_, ?_⟩
  · intro l' hl'
    rcases List.mem_append.mp hl' with hl' | hl'
    · exact Nat.lt_succ_of_lt (h.ids l' hl')
    · rw [List.mem_singleton.mp hl']; exact Nat.lt_succ_self _
  · intro f hf
    rcases List.mem_cons.mp hf with rfl | hf
    · exact Nat.lt_succ_self _
    · exact Nat.lt_succ_of_lt (h.keepers f hf)
  · intro f hf g hg e
    rcases List.mem_cons.mp hf with rfl | hf <;> rcases List.mem_cons.mp hg with rfl | hg
    · rfl
    · exact absurd e.symm (Nat.ne_of_lt (h.keepers g hg))
    · exact absurd e (Nat.ne_of_lt (h.keepers f hf))
    · exact h.single f hf g hg e
  · intro f hf hr u hu e
    rcases List.mem_cons.mp hf with rfl | hf
    · exact absurd (h.logged u hu _ e).1 (Nat.lt_irrefl _)
    · exact h.unpublished f hf hr u hu e
  · intro u hu k hk
    obtain ⟨hlt, hc⟩ := h.logged u hu k hk
    refine ⟨Nat.lt_succ_of_lt hlt, ?_⟩
    rcases hc with ⟨f, hf, h1, h2⟩ | ⟨hn, hl⟩
    · exact .inl ⟨f, List.mem_cons_of_mem _ hf, h1, h2⟩
    · refine .inr ⟨fun f hf => ?_, fun l' hl' e => ?_⟩
      · rcases List.mem_cons.mp hf with rfl | hf
        · exact (Nat.ne_of_lt hlt).symm
        · exact hn f hf
      · rcases List.mem_append.mp hl' with hl' | hl'
        · exact hl l' hl' e
        · rw [List.mem_singleton.mp hl'] at e
          exact absurd e (Nat.ne_of_gt hlt)

theorem sound_publish {r : Split} (h : Sound r) {f : Flight} (hf : f ∈ r.flights)
    (hr : f.receipt = none) (l : HistoryLine) (to : Nat) : Sound (splitPublish r f l to) := by
  have old := setLine_old (s := r.state) (b := l.id)
    (f := fun m => { m with head := to, redoTip := some (l.redoTip.getD l.head) }) (fun _ => ⟨rfl, rfl⟩)
  have mem : ∀ g, g ∈ (splitPublish r f l to).flights →
      g = { f with receipt := some to } ∨ (g ∈ r.flights ∧ g.keeper ≠ f.keeper) := by
    intro g hg
    obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hg
    split
    · rename_i e
      exact .inl (by rw [h.single x hx f hf e])
    · rename_i ne
      exact .inr ⟨hx, ne⟩
  have has : { f with receipt := some to } ∈ (splitPublish r f l to).flights :=
    List.mem_map.mpr ⟨f, hf, by simp⟩
  refine ⟨?_, ?_, ?_, ?_, ?_⟩
  · intro l' hl'
    obtain ⟨m, hm, hid, _⟩ := old l' hl'
    exact hid ▸ h.ids m hm
  · intro g hg
    rcases mem g hg with rfl | ⟨hg, _⟩
    · exact h.keepers f hf
    · exact h.keepers g hg
  · intro g hg g' hg' e
    rcases mem g hg with rfl | ⟨hg, ng⟩ <;> rcases mem g' hg' with rfl | ⟨hg', ng'⟩
    · rfl
    · exact absurd e.symm ng'
    · exact absurd e ng
    · exact h.single g hg g' hg' e
  · intro g hg hn u hu
    rcases mem g hg with rfl | ⟨hg, ng⟩
    · cases hn
    · rcases List.mem_cons.mp hu with rfl | hu
      · exact fun e => ng (by injection e with e; exact e.symm)
      · exact h.unpublished g hg hn u hu
  · intro u hu k hk
    rcases List.mem_cons.mp hu with rfl | hu
    · injection hk with hk
      subst hk
      exact ⟨h.keepers f hf, .inl ⟨_, has, rfl, rfl⟩⟩
    · have ne : k ≠ f.keeper := fun e => h.unpublished f hf hr u hu (e ▸ hk)
      obtain ⟨hlt, hc⟩ := h.logged u hu k hk
      refine ⟨hlt, ?_⟩
      rcases hc with ⟨g, hg, h1, h2⟩ | ⟨hn, hl⟩
      · refine .inl ⟨g, List.mem_map.mpr ⟨g, hg, ?_⟩, h1, h2⟩
        rw [h1, ite_eq_right ne]
      · refine .inr ⟨fun g hg => ?_, fun l' hl' e => ?_⟩
        · rcases mem g hg with rfl | ⟨hg, _⟩
          · exact ne.symm
          · exact hn g hg
        · obtain ⟨m, hm, hid, hfk⟩ := old l' hl'
          exact hfk ▸ hl m hm (hid.trans e)

theorem sound_settle {r : Split} (h : Sound r) {f : Flight} (hf : f ∈ r.flights) {landing : Nat}
    (hr : f.receipt = some landing) : Sound (splitSettle r f.keeper landing) := by
  have sub : ∀ g ∈ (splitSettle r f.keeper landing).flights, g ∈ r.flights ∧ g.keeper ≠ f.keeper :=
    fun g hg => by simpa [splitSettle] using hg
  have mem : ∀ l' ∈ (splitSettle r f.keeper landing).state.lines,
      (l'.id = f.keeper ∧ l'.forkedAt = landing ∧ l'.id < r.state.nextBranch) ∨
        (l' ∈ r.state.lines ∧ l'.id ≠ f.keeper) := by
    intro l' hl'
    obtain ⟨m, hm, rfl⟩ := List.mem_map.mp hl'
    split
    · rename_i e
      exact .inl ⟨e, rfl, h.ids m hm⟩
    · rename_i ne
      exact .inr ⟨hm, ne⟩
  refine ⟨?_, fun g hg => h.keepers g (sub g hg).1,
    fun g hg g' hg' => h.single g (sub g hg).1 g' (sub g' hg').1,
    fun g hg => h.unpublished g (sub g hg).1, ?_⟩
  · intro l' hl'
    rcases mem l' hl' with ⟨_, _, hlt⟩ | ⟨hl', _⟩
    · exact hlt
    · exact h.ids l' hl'
  · intro u hu k hk
    obtain ⟨hlt, hc⟩ := h.logged u hu k hk
    refine ⟨hlt, ?_⟩
    by_cases e : k = f.keeper
    · subst e
      have hland : landing = u.landing := by
        rcases hc with ⟨g, hg, h1, h2⟩ | ⟨hn, _⟩
        · rw [h.single g hg f hf h1, hr] at h2
          injection h2
        · exact absurd rfl (hn f hf)
      refine .inr ⟨fun g hg => (sub g hg).2, fun l' hl' e' => ?_⟩
      rcases mem l' hl' with ⟨_, hfk, _⟩ | ⟨_, ne⟩
      · exact hfk.trans hland
      · exact absurd e' ne
    · rcases hc with ⟨g, hg, h1, h2⟩ | ⟨hn, hl⟩
      · exact .inl ⟨g, List.mem_filter.mpr ⟨hg, by simp [h1, e]⟩, h1, h2⟩
      · refine .inr ⟨fun g hg => hn g (sub g hg).1, fun l' hl' e' => ?_⟩
        rcases mem l' hl' with ⟨hid, _⟩ | ⟨hl', _⟩
        · exact absurd (e'.symm.trans hid) e
        · exact hl l' hl' e'

theorem sound_tree {r : Split} (h : Sound r) (op : SplitOp) : Sound (treeStep fromReceipt r op) := by
  cases op with
  | switch _ => exact h
  | expectedUndo line span seen =>
    simp only [treeStep]
    split
    · exact sound_whole h ⟨writer, .undo line span⟩
    · exact h
  | whole e => exact sound_whole h e
  | fork line span =>
    simp only [treeStep]
    split
    · split
      · exact h
      · exact sound_fork h line span _
    · exact h
  | publish keeper span =>
    simp only [treeStep]
    split
    · rename_i hf
      split
      · split
        · exact h
        · exact sound_publish h (List.mem_of_find?_eq_some hf) rfl _ _
      · exact h
    · exact h
  | settle keeper =>
    simp only [treeStep]
    split
    · rename_i line k landing hf
      exact sound_settle h (f := ⟨line, k, some landing⟩) (List.mem_of_find?_eq_some hf) rfl
    · exact h

theorem sound_step {r : Split} (h : Sound r) (op : SplitOp) : Sound (splitStep fromReceipt r op) := by
  have t := sound_tree h op
  exact ⟨t.ids, t.keepers, t.single, t.unpublished, t.logged⟩

theorem sound_run (retention : Nat) (ops : List SplitOp) : Sound (runSplit fromReceipt retention ops) := by
  have : ∀ (ops : List SplitOp) (r : Split), Sound r → Sound (ops.foldl (splitStep fromReceipt) r) := by
    intro ops
    induction ops with
    | nil => intro r h; exact h
    | cons op ops ih => intro r h; exact ih _ (sound_step h op)
  refine this ops _ ⟨?_, ?_, ?_, ?_, ?_⟩ <;> simp [init]

/-- **The receipt settles the fork point.** Even when keeper fork, undo and
settlement are separate publications with any events between them, a settled
keeper records exactly the commit its undo landed on. -/
theorem receipt_settles_forked_at (retention : Nat) (ops : List SplitOp) :
    ∀ u ∈ (runSplit fromReceipt retention ops).state.undone, ∀ k, u.keeper = some k →
      (∀ f ∈ (runSplit fromReceipt retention ops).flights, f.keeper ≠ k) →
      ∀ l ∈ (runSplit fromReceipt retention ops).state.lines, l.id = k → l.forkedAt = u.landing := by
  intro u hu k hk settled l hl e
  rcases ((sound_run retention ops).logged u hu k hk).2 with ⟨f, hf, h1, _⟩ | ⟨_, h⟩
  · exact absurd h1 (settled f hf)
  · exact h l hl e

def racedCommit : SplitOp := .whole ⟨writer, .commit 0⟩

/-- Two commits, an undo of the second, and commit 3 landing on main between
the undo's publication and the keeper's settlement. -/
def commitAfterUndo : List SplitOp :=
  [racedCommit, racedCommit, .fork 0 0, .publish 1 0, racedCommit, .settle 1]

/-- **Re-reading the head breaks the fork point.** The undo landed on commit
1 and main then moved on to commit 3. Settling keeper line 1 from the re-read
head records commit 3, which is not even in the line's own history, so the
line no longer continues from where the undo left main; settling from the
receipt records commit 1. -/
theorem reread_head_breaks_forked_at :
    let wrong := (runSplit fromRereadHead 9 commitAfterUndo)
    let right := (runSplit fromReceipt 9 commitAfterUndo)
    wrong.flights = [] ∧ wrong.state.undone = [⟨2, 1, some 1⟩] ∧
      lineOf wrong.state 1 = some ⟨1, 0, 2, none, 3⟩ ∧ isAnc wrong.state.parentOf 3 2 = false ∧
      right.state.undone = [⟨2, 1, some 1⟩] ∧ lineOf right.state 1 = some ⟨1, 0, 2, none, 1⟩ := by
  decide

theorem climb_root {p : Nat → Nat} (o : Ordered p) : ∀ n, climb p n 0 = 0
  | 0 => rfl
  | n + 1 => by rw [climb, o.root]; exact climb_root o n

theorem climb_short {p : Nat → Nat} (o : Ordered p) (c : Nat) :
    ∀ n, ∃ m, m ≤ c ∧ climb p m c = climb p n c := by
  induction c using Nat.strongRecOn with
  | ind c ih =>
    intro n
    cases n with
    | zero => exact ⟨0, Nat.zero_le _, rfl⟩
    | succ n =>
      by_cases h : c = 0
      · subst h; exact ⟨0, Nat.le_refl _, (climb_root o (n + 1)).symm⟩
      · obtain ⟨m, hm, e⟩ := ih (p c) (o.below c h) n
        exact ⟨m + 1, by have := o.below c h; omega, e⟩

theorem isAnc_complete {p : Nat → Nat} (o : Ordered p) {x c : Nat} : Anc p x c → isAnc p x c = true
  | ⟨n, hn⟩ => by
    obtain ⟨m, hm, e⟩ := climb_short o c n
    exact List.any_eq_true.mpr ⟨m, List.mem_range.mpr (by omega), by simp [e, hn]⟩

/-- The strict fast-forward condition, specialized to single-parent histories. -/
def redoFuture (p : Nat → Nat) (head candidate : Nat) : Bool :=
  isAnc p head candidate && head != candidate

theorem redo_exact (p : Nat → Nat) (o : Ordered p) (head candidate : Nat) :
    redoFuture p head candidate = true ↔ Anc p head candidate ∧ ¬ Anc p candidate head := by
  simp only [redoFuture, Bool.and_eq_true, bne_iff_ne]
  constructor
  · rintro ⟨h, ne⟩
    have forward := anc_of_isAnc h
    exact ⟨forward, fun back => ne (Nat.le_antisymm (Anc.le o forward) (Anc.le o back))⟩
  · rintro ⟨forward, h⟩
    exact ⟨isAnc_complete o forward, fun e => h (e ▸ Anc.refl p head)⟩

/-- Commit 1, a keeper forked to hold it, commit 2 racing in, then the undo,
its settlement, and one more commit on main. -/
def commitBeforeUndo : List SplitOp :=
  [racedCommit, .fork 0 0, racedCommit, .publish 1 0, .settle 1, racedCommit]

/-- **The undo must be atomic with the fork that keeps its future.** Split,
the keeper holds commit 1 while the undo rewinds the raced commit 2, so only
main's redo tip holds commit 2 and the next commit drops it: nothing was
truncated, yet no line recovers commit 2, even with the receipt's landing. -/
theorem late_undo_loses_raced_commit :
    let r := runSplit fromReceipt 9 commitBeforeUndo
    r.state.undone = [⟨2, 1, some 1⟩] ∧ r.state.evicted = [] ∧ ¬Recoverable r.state 2 := by
  refine ⟨by decide, by decide, fun ⟨l, hl, h⟩ => ?_⟩
  have ordered : Ordered (runSplit fromReceipt 9 commitBeforeUndo).state.parentOf :=
    ordered_upd (i := 3) (v := 1) (ordered_upd (i := 2) (v := 1) (ordered_upd (i := 1) (v := 0)
      (good_init 9).ordered (by decide)) (by decide)) (by decide)
  have none : ∀ l ∈ (runSplit fromReceipt 9 commitBeforeUndo).state.lines,
      isAnc (runSplit fromReceipt 9 commitBeforeUndo).state.parentOf 2 l.head = false := by decide
  exact absurd (isAnc_complete ordered h) (by rw [none l hl]; decide)

/-! Retention line by line, as production publishes it: read the lines, then
delete each in a publication of its own. Any events, other passes included,
may fall between. A pass here also stops at the excess it counted when it
began; production has the recount alone to stop it. -/

/-- A retention pass under way: the lines it spares, how many it still means
to delete, and the lines it read and has not visited yet, oldest first. -/
structure Pass where
  spared : List Nat
  excess : Nat
  queue : List Nat
  deriving DecidableEq, Repr

structure Retaining where
  state : State
  passes : List Pass

/-- `whole` is any atomic event; `read` begins a pass, and `visit` takes the
pass begun at that position to its next line. -/
inductive RetainOp where
  | whole (e : Event)
  | read (spared : List Nat)
  | visit (pass : Nat)

/-- Whether a deletion may still go ahead, asked as it is published. -/
abbrev Recount := State → Bool

/-- No recount: the excess counted when the pass began decides alone. -/
def countedOnce : Recount := fun _ => true

/-- Production: the recorded lines are counted again inside the deletion. -/
def recounted : Recount := fun s => decide (s.retention < (recorded s).length)

/-- Deletes the line `b`, noting how many lines were recorded as it went. -/
def deleteLine (s : State) (b : Nat) : State :=
  match lineOf s b with
  | none => s
  | some l =>
    { s with
      lines := s.lines.filter (·.id != b)
      evicted := ⟨b, l.head, (recorded s).length⟩ :: s.evicted }

/-- A line that is already gone counts against the excess as deleted. -/
def visitLine (rule : Recount) (s : State) (p : Pass) : State × Pass :=
  match p.queue with
  | [] => (s, p)
  | b :: queue =>
    if p.excess = 0 || p.spared.contains b then (s, { p with queue := queue })
    else if (lineOf s b).isNone || rule s then
      (deleteLine s b, { p with queue := queue, excess := p.excess - 1 })
    else (s, { p with queue := queue })

def retainStep (rule : Recount) (r : Retaining) : RetainOp → Retaining
  | .whole e => { r with state := step r.state e }
  | .read spared => { r with passes := r.passes ++
      [⟨spared, (recorded r.state).length - r.state.retention, (recorded r.state).map (·.id)⟩] }
  | .visit pass =>
    match r.passes[pass]? with
    | none => r
    | some p =>
      let (s, p) := visitLine rule r.state p
      ⟨s, r.passes.set pass p⟩

def runRetaining (rule : Recount) (retention : Nat) (ops : List RetainOp) : Retaining :=
  ops.foldl (retainStep rule) ⟨init retention, []⟩

/-- Two undos on main, each of a commit of its own: keeper line 1 holds
commit 1 and keeper line 2 holds commit 2. -/
def twoKeepers : List RetainOp :=
  [.commit 0, .undo 0 0, .commit 0, .undo 0 0].map (fun op => .whole ⟨writer, op⟩)

/-- Each undo then runs its own pass, sparing its own keeper. The second pass
reads the lines before the first one deletes. -/
def overlappingPasses : List RetainOp :=
  twoKeepers ++ [.read [1, 0], .read [2, 0], .visit 0, .visit 0, .visit 1, .visit 1]

/-- The same two passes, the second begun when the first has ended. -/
def passesInTurn : List RetainOp :=
  twoKeepers ++ [.read [1, 0], .visit 0, .visit 0, .read [2, 0], .visit 1]

/-- **Overlapping passes need the recount.** The home retains one line. Without
it both passes read lines 1 and 2 and count one too many; each deletes the
keeper the other spares. No recorded line is left, and line 1 went while it was the only
one, so commit 1, which an undo rewound past, is neither recoverable nor past
retention: `undo_preserves_future` fails, and so does the sparing that
`truncation_spares_kept` promises the first pass. In turn, the two passes
keep line 1 and leave what `truncate` leaves. Counting again inside each
deletion keeps it in this same overlapping schedule. -/
theorem overlapping_retain_deletes_below_retention :
    let r := (runRetaining countedOnce 1 overlappingPasses).state
    let turns := (runRetaining countedOnce 1 passesInTurn).state
    let whole := truncate (truncate (runRetaining countedOnce 1 twoKeepers).state [1, 0]) [2, 0]
    let again := (runRetaining recounted 1 overlappingPasses).state
    r.retention = 1 ∧ r.undone = [⟨2, 0, some 2⟩, ⟨1, 0, some 1⟩] ∧
      recorded r = [] ∧ r.evicted = [⟨1, 1, 1⟩, ⟨2, 2, 2⟩] ∧
      ¬Recoverable r 1 ∧ ¬PastRetention r 1 ∧
      recorded turns = [⟨1, 0, 1, none, 0⟩] ∧
      turns.lines = whole.lines ∧ turns.evicted = whole.evicted ∧
      recorded again = [⟨1, 0, 1, none, 0⟩] ∧ again.evicted = [⟨2, 2, 2⟩] := by
  have ordered : Ordered (runRetaining countedOnce 1 overlappingPasses).state.parentOf :=
    ordered_upd (i := 2) (v := 0) (ordered_upd (i := 1) (v := 0)
      (good_init 1).ordered (by decide)) (by decide)
  have lines : ∀ l ∈ (runRetaining countedOnce 1 overlappingPasses).state.lines,
      isAnc (runRetaining countedOnce 1 overlappingPasses).state.parentOf 1 l.head = false := by
    decide
  have evicted : ∀ e ∈ (runRetaining countedOnce 1 overlappingPasses).state.evicted,
      isAnc (runRetaining countedOnce 1 overlappingPasses).state.parentOf 1 e.head = false ∨
        ¬(runRetaining countedOnce 1 overlappingPasses).state.retention < e.live := by
    decide
  refine ⟨by decide, by decide, by decide, by decide, fun ⟨l, hl, h⟩ => ?_,
    fun ⟨e, he, h, live⟩ => ?_, by decide, by decide, by decide, by decide, by decide⟩
  · exact absurd (isAnc_complete ordered h) (by rw [lines l hl]; decide)
  · rcases evicted e he with none | within
    · exact absurd (isAnc_complete ordered h) (by rw [none]; decide)
    · exact within live

/-! The vector: a writer, a viewer and a stranger over several lines, retaining two. -/

def refusalCode : Option Refusal → Nat
  | none => 0
  | some .denied => 1
  | some .unknownBranch => 2
  | some .unknownBookmark => 3
  | some .nothingToUndo => 4
  | some .nothingToRedo => 5
  | some .nameTaken => 6

def opOf (op a b c : Nat) : Op :=
  match op with
  | 0 => .commit a
  | 1 => .undo a b
  | 2 => .redo a b
  | 3 => .redoTo a b c
  | 4 => .truncate [a, b]
  | 5 => .createBookmark a b
  | 6 => .gotoBookmark a
  | _ => .removeBookmark a

def optionCode : Option Nat → Nat
  | none => 0
  | some c => c + 1

/-- A recorded line: its id, parent, head, redo tip and fork point. -/
def lineRow (l : HistoryLine) : List Nat :=
  [l.id, l.parent, l.head, optionCode l.redoTip, l.forkedAt]

/-- What a row observes: the refusal, main's head and redo tip (`0` for none,
else the commit plus one), how many lines are recorded, and up to three of
them, oldest first, padded with zeros. -/
def observe (r : Step) : List Nat :=
  [refusalCode r.2, (branchHead r.1 MAIN).getD 0, optionCode (redoTip r.1 MAIN),
    (recorded r.1).length] ++
    (((recorded r.1).take 3).flatMap lineRow ++ List.replicate 15 0).take 15

def principalOf : Nat → Principal
  | 0 => writer
  | 1 => viewer
  | _ => stranger

/-- Each row: `[principal (0 writer, 1 viewer, 2 stranger), op, a, b, c]` and
then the observation after it. Commits and branches count from main's root
`0`. A commit's `b` is the undo group production gives it, `0` for a group of
its own; the model ignores it, and each undo and redo row spans one group. -/
def replay : State → List (List Nat) → Bool
  | _, [] => true
  | s, (who :: op :: a :: b :: c :: expected) :: rest =>
    let r := attempt s ⟨principalOf who, opOf op a b c⟩
    observe r == expected && replay r.1 rest
  | _, _ :: _ => false

def rowsWithin (width : Nat) : Nat → List Nat → List (List Nat)
  | 0, _ => []
  | fuel + 1, flat =>
    if flat.isEmpty then [] else flat.take width :: rowsWithin width fuel (flat.drop width)

def rows (width : Nat) (flat : List Nat) : List (List Nat) :=
  rowsWithin width flat.length flat

def historyVector : Array Nat :=
  #[2, 0, 0, 0, 0,  1, 0, 0, 0,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,
    1, 0, 0, 0, 0,  1, 0, 0, 0,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,
    0, 0, 0, 0, 0,  0, 1, 0, 0,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,
    0, 0, 0, 0, 0,  0, 2, 0, 0,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,
    0, 0, 0, 5, 0,  0, 3, 0, 0,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,
    0, 0, 0, 5, 0,  0, 4, 0, 0,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,
    0, 1, 0, 1, 0,  0, 2, 5, 1,  1, 0, 4, 0, 2,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,
    0, 1, 0, 0, 0,  0, 1, 5, 1,  1, 0, 4, 0, 2,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,
    0, 2, 0, 2, 0,  0, 2, 5, 1,  1, 0, 4, 0, 2,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,
    0, 1, 0, 0, 0,  0, 1, 5, 1,  1, 0, 4, 0, 2,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,
    0, 2, 0, 2, 0,  0, 2, 5, 1,  1, 0, 4, 0, 2,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,
    0, 2, 0, 0, 0,  0, 4, 0, 1,  1, 0, 4, 0, 2,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,
    0, 1, 0, 1, 0,  0, 2, 5, 1,  1, 0, 4, 0, 2,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,
    0, 0, 0, 0, 0,  0, 5, 0, 1,  1, 0, 4, 0, 2,  0, 0, 0, 0, 0,  0, 0, 0, 0, 0,
    0, 1, 0, 0, 0,  0, 2, 6, 2,  1, 0, 4, 0, 2,  2, 0, 5, 0, 2,  0, 0, 0, 0, 0,
    1, 2, 0, 0, 0,  1, 2, 6, 2,  1, 0, 4, 0, 2,  2, 0, 5, 0, 2,  0, 0, 0, 0, 0,
    0, 2, 0, 0, 0,  0, 5, 0, 2,  1, 0, 4, 0, 2,  2, 0, 5, 0, 2,  0, 0, 0, 0, 0,
    0, 2, 0, 0, 0,  5, 5, 0, 2,  1, 0, 4, 0, 2,  2, 0, 5, 0, 2,  0, 0, 0, 0, 0,
    0, 5, 0, 7, 0,  0, 5, 0, 2,  1, 0, 4, 0, 2,  2, 0, 5, 0, 2,  0, 0, 0, 0, 0,
    0, 5, 0, 7, 0,  6, 5, 0, 2,  1, 0, 4, 0, 2,  2, 0, 5, 0, 2,  0, 0, 0, 0, 0,
    2, 6, 7, 0, 0,  3, 5, 0, 2,  1, 0, 4, 0, 2,  2, 0, 5, 0, 2,  0, 0, 0, 0, 0,
    1, 6, 7, 0, 0,  1, 5, 0, 2,  1, 0, 4, 0, 2,  2, 0, 5, 0, 2,  0, 0, 0, 0, 0,
    0, 6, 7, 0, 0,  0, 5, 0, 3,  1, 0, 4, 0, 2,  2, 0, 5, 0, 2,  4, 0, 5, 0, 5,
    0, 4, 4, 0, 0,  0, 5, 0, 2,  2, 0, 5, 0, 2,  4, 0, 5, 0, 5,  0, 0, 0, 0, 0,
    0, 0, 0, 0, 0,  0, 6, 0, 2,  2, 0, 5, 0, 2,  4, 0, 5, 0, 5,  0, 0, 0, 0, 0,
    0, 5, 0, 8, 0,  0, 6, 0, 2,  2, 0, 5, 0, 2,  4, 0, 5, 0, 5,  0, 0, 0, 0, 0,
    0, 6, 8, 0, 0,  0, 6, 0, 3,  2, 0, 5, 0, 2,  4, 0, 5, 0, 5,  6, 0, 6, 0, 6,
    0, 4, 6, 0, 0,  0, 6, 0, 2,  4, 0, 5, 0, 5,  6, 0, 6, 0, 6,  0, 0, 0, 0, 0,
    0, 1, 0, 0, 0,  0, 5, 7, 3,  4, 0, 5, 0, 5,  6, 0, 6, 0, 6,  7, 0, 6, 0, 5,
    0, 4, 7, 0, 0,  0, 5, 7, 2,  6, 0, 6, 0, 6,  7, 0, 6, 0, 5,  0, 0, 0, 0, 0,
    0, 5, 6, 9, 0,  0, 5, 7, 2,  6, 0, 6, 0, 6,  7, 0, 6, 0, 5,  0, 0, 0, 0, 0,
    0, 0, 6, 0, 0,  0, 5, 7, 2,  6, 0, 7, 0, 6,  7, 0, 6, 0, 5,  0, 0, 0, 0, 0,
    0, 1, 6, 0, 0,  0, 5, 7, 3,  6, 0, 6, 8, 6,  7, 0, 6, 0, 5,  9, 6, 7, 0, 6,
    0, 4, 9, 6, 0,  0, 5, 7, 2,  6, 0, 6, 8, 6,  9, 6, 7, 0, 6,  0, 0, 0, 0, 0,
    0, 2, 0, 0, 0,  0, 6, 0, 2,  6, 0, 6, 8, 6,  9, 6, 7, 0, 6,  0, 0, 0, 0, 0,
    1, 3, 0, 6, 0,  1, 6, 0, 2,  6, 0, 6, 8, 6,  9, 6, 7, 0, 6,  0, 0, 0, 0, 0,
    0, 3, 0, 6, 0,  0, 6, 0, 2,  6, 0, 7, 0, 6,  9, 6, 7, 0, 6,  0, 0, 0, 0, 0,
    0, 1, 6, 0, 0,  0, 6, 0, 2,  6, 0, 6, 8, 6,  9, 6, 7, 0, 6,  0, 0, 0, 0, 0,
    0, 6, 8, 0, 0,  0, 6, 0, 3,  6, 0, 6, 8, 6,  9, 6, 7, 0, 6,  10, 0, 6, 0, 6,
    0, 4, 10, 0, 0,  0, 6, 0, 2,  9, 6, 7, 0, 6,  10, 0, 6, 0, 6,  0, 0, 0, 0, 0,
    1, 6, 9, 0, 0,  1, 6, 0, 2,  9, 6, 7, 0, 6,  10, 0, 6, 0, 6,  0, 0, 0, 0, 0,
    0, 6, 9, 0, 0,  0, 6, 0, 3,  9, 6, 7, 0, 6,  10, 0, 6, 0, 6,  11, 6, 6, 0, 6,
    0, 4, 11, 6, 0,  0, 6, 0, 2,  10, 0, 6, 0, 6,  11, 6, 6, 0, 6,  0, 0, 0, 0, 0,
    2, 3, 0, 11, 0,  1, 6, 0, 2,  10, 0, 6, 0, 6,  11, 6, 6, 0, 6,  0, 0, 0, 0, 0,
    1, 3, 0, 11, 0,  0, 6, 0, 2,  10, 0, 6, 0, 6,  11, 6, 6, 0, 6,  0, 0, 0, 0, 0,
    1, 7, 9, 0, 0,  1, 6, 0, 2,  10, 0, 6, 0, 6,  11, 6, 6, 0, 6,  0, 0, 0, 0, 0,
    0, 7, 9, 0, 0,  0, 6, 0, 2,  10, 0, 6, 0, 6,  11, 6, 6, 0, 6,  0, 0, 0, 0, 0,
    0, 6, 9, 0, 0,  3, 6, 0, 2,  10, 0, 6, 0, 6,  11, 6, 6, 0, 6,  0, 0, 0, 0, 0,
    0, 1, 6, 0, 0,  2, 6, 0, 2,  10, 0, 6, 0, 6,  11, 6, 6, 0, 6,  0, 0, 0, 0, 0,
    0, 1, 0, 0, 0,  0, 5, 7, 3,  10, 0, 6, 0, 6,  11, 6, 6, 0, 6,  12, 0, 6, 0, 5,
    0, 4, 12, 0, 0,  0, 5, 7, 2,  11, 6, 6, 0, 6,  12, 0, 6, 0, 5,  0, 0, 0, 0, 0,
    0, 1, 0, 0, 0,  0, 2, 7, 2,  11, 6, 6, 0, 6,  12, 0, 6, 0, 5,  0, 0, 0, 0, 0,
    0, 1, 0, 0, 0,  0, 1, 7, 2,  11, 6, 6, 0, 6,  12, 0, 6, 0, 5,  0, 0, 0, 0, 0,
    0, 1, 0, 0, 0,  0, 0, 7, 2,  11, 6, 6, 0, 6,  12, 0, 6, 0, 5,  0, 0, 0, 0, 0,
    0, 1, 0, 0, 0,  4, 0, 7, 2,  11, 6, 6, 0, 6,  12, 0, 6, 0, 5,  0, 0, 0, 0, 0]

/-- **Non-vacuity.** The machine computes every listed observation: undos
that fork a keeper, undos whose keeper already exists, one whose head another
line holds from a different fork point, redos part way and to the tip, a redo
along another line, a truncation that deletes a bookmark's origin, and each
refusal. -/
theorem history_interleaving_vector :
    replay (init 2) (rows 24 historyVector.toList) = true := by
  decide +kernel

/-! Publication and delayed handoff. The prefix chooses any reachable
decision root. The suffix can include other moves of the very same line,
keeper settlement, deletion and competing session switches. -/

theorem suffix_preserves (ops : List SplitOp) (r : Split) (i b : Nat) (past : i < r.slot) :
    let last := ops.foldl (splitStep fromReceipt) r
    last.issued i b = r.issued i b ∧ r.generation b ≤ last.generation b := by
  induction ops generalizing r with
  | nil => exact ⟨rfl, Nat.le_refl _⟩
  | cons op ops ih =>
    have later := ih (splitStep fromReceipt r op) (Nat.lt_succ_of_lt past)
    refine ⟨later.1.trans ?_, Nat.le_trans ?_ later.2⟩
    · simp only [splitStep, ite_eq_right (Nat.ne_of_lt past)]
    · simp only [splitStep]
      split <;> omega

/-- The slot of any step, read at any later time, contains exactly the
post-splice reference of each changed line and nothing for unchanged lines. -/
theorem issued_receipt_matches_publication (n : Nat) (pre post : List SplitOp) (op : SplitOp)
    (b : Nat) :
    let before := runSplit fromReceipt n pre
    let after := runSplit fromReceipt n (pre ++ [op])
    let last := runSplit fromReceipt n (pre ++ op :: post)
    last.issued before.slot b =
      (movement before.state after.state b).map (fun c => ⟨c, before.generation b + 1⟩) := by
  let r := runSplit fromReceipt n pre
  have stable := (suffix_preserves post (splitStep fromReceipt r op) r.slot b
    (Nat.lt_succ_self _)).1
  simp only [runSplit, List.foldl_append, List.foldl_cons, List.foldl_nil]
  refine stable.trans ?_
  change (splitStep fromReceipt r op).issued r.slot b =
    (movement r.state (splitStep fromReceipt r op).state b).map (fun c => ⟨c, r.generation b + 1⟩)
  simp only [splitStep, ite_true]
  cases movement r.state (treeStep fromReceipt r op).state b <;> rfl

inductive Report where
  | moved (head : Head) (selected : Bool)
  | selected (head : Head)
  | refused
  deriving DecidableEq

/-- Read the caller's receipt after notifications. A competing switch away
from the source prevents settle_from, as can an independent selection error. -/
def handoff (r : Split) (slot source line : Nat) (canSelect : Bool) : Report :=
  let switched := canSelect && r.selected == source
  match r.issued slot line with
  | some cut => .moved cut switched
  | none => .refused

/-- Premises concern only the actual tree transition, independent of whether
the implementation saved a receipt or managed to follow the move. -/
theorem published_move_stays_moved (n : Nat) (pre post : List SplitOp) (op : SplitOp)
    (source b old new : Nat) (ok : Bool) :
    let before := runSplit fromReceipt n pre
    let after := runSplit fromReceipt n (pre ++ [op])
    let last := runSplit fromReceipt n (pre ++ op :: post)
    branchHead before.state b = some old → branchHead after.state b = some new → old ≠ new →
    handoff last before.slot source b ok =
      .moved ⟨new, before.generation b + 1⟩ (ok && last.selected == source) := by
  intro before after last h₁ h₂ changed
  have saved := issued_receipt_matches_publication n pre post op b
  unfold handoff
  rw [saved]
  simp [movement, show branchHead (runSplit fromReceipt n pre).state b = some old from h₁,
    show branchHead (runSplit fromReceipt n (pre ++ [op])).state b = some new from h₂,
    changed, before, last]

/-- After even one movement, no suffix can revive the observed token.
In particular an undo/redo ABA cannot authorize a stale grouped undo. -/
theorem movement_invalidates_observation (n : Nat) (pre post : List SplitOp) (op : SplitOp)
    (b span old new : Nat) :
    let before := runSplit fromReceipt n pre
    let after := runSplit fromReceipt n (pre ++ [op])
    let last := runSplit fromReceipt n (pre ++ op :: post)
    branchHead before.state b = some old → branchHead after.state b = some new → old ≠ new →
    (splitStep fromReceipt last (.expectedUndo b span ⟨old, before.generation b⟩)).state =
      last.state := by
  intro before after last h₁ h₂ changed
  have moved : movement before.state after.state b = some new := by simp [movement, h₁, h₂, changed]
  have first : before.generation b + 1 = after.generation b := by
    have e : after = splitStep fromReceipt before op := by
      simp [after, before, runSplit]
    rw [e] at moved ⊢
    simp only [splitStep] at moved ⊢
    simp [moved]
  have more : after.generation b ≤ last.generation b := by
    simp only [last, after, runSplit, List.foldl_append, List.foldl_cons, List.foldl_nil]
    exact (suffix_preserves post (splitStep fromReceipt before op) before.slot b
      (Nat.lt_succ_self _)).2
  have stale : currentHead last b ≠ some ⟨old, before.generation b⟩ := by
    unfold currentHead
    cases branchHead last.state b <;> simp <;> omega
  simp [splitStep, treeStep, stale]

/-- AlreadyAhead follows an existing line without publishing a move. -/
def selectAhead (r : Split) (source line : Nat) (origin seen : Head) : Report :=
  if r.selected = source ∧ currentHead r source = some origin ∧
      currentHead r line = some seen ∧ redoFuture r.state.parentOf origin.commit seen.commit then
    .selected seen
  else .refused

theorem selection_returns_offered_head (r : Split) (source line : Nat) (origin seen result : Head) :
    selectAhead r source line origin seen = .selected result →
    result = seen ∧ currentHead r source = some origin ∧ currentHead r line = some seen := by
  unfold selectAhead
  split
  · next h =>
      intro eq
      cases eq
      exact ⟨rfl, h.2.1, h.2.2.1⟩
  · simp

theorem moved_target_refuses_selection (r : Split) (source line : Nat) (origin seen : Head) :
    currentHead r line ≠ some seen → selectAhead r source line origin seen = .refused := by
  intro moved
  simp [selectAhead, moved]

/-- Open a line at the base via a bookmark. Two grouped writes on main,
undo, then a redo whose notification switches to that line and writes
again on main before the redo caller receives its result. -/
def moveObservations : Array Nat := Id.run do
  let writes : List SplitOp := [.whole ⟨writer, .createBookmark MAIN 7⟩,
    .whole ⟨writer, .gotoBookmark 7⟩, racedCommit, racedCommit]
  let start := runSplit fromReceipt 9 writes
  let some seen := currentHead start MAIN | return #[]
  let undo := writes ++ [.expectedUndo MAIN 1 seen]
  let rewound := runSplit fromReceipt 9 undo
  let .moved rewind _ := handoff rewound start.slot MAIN MAIN true | return #[]
  let race := undo ++ [.whole ⟨writer, .redo MAIN 0⟩, .switch 2, racedCommit]
  let last := runSplit fromReceipt 9 race
  let .moved cut selected := handoff last rewound.slot MAIN MAIN true | return #[]
  let some origin := currentHead last 2 | return #[]
  let some offer := currentHead last MAIN | return #[]
  let .selected advanced := selectAhead last 2 MAIN origin offer | return #[]
  let back := race ++ [.expectedUndo MAIN 0 offer]
  let away := runSplit fromReceipt 9 back
  let returned := runSplit fromReceipt 9 (back ++ [.whole ⟨writer, .redo MAIN 0⟩])
  let stale := runSplit fromReceipt 9 (race ++ [.switch MAIN, .expectedUndo MAIN 1 seen])
  return #[rewind.commit, rewind.generation, cut.commit, cut.generation,
    if currentHead stale MAIN = some advanced then 1 else 0,
    if selected then 0 else 1, if advanced.commit = 3 ∧ advanced = offer then 1 else 0,
    if selectAhead away 2 MAIN origin offer = .refused then 1 else 0,
    if currentHead returned MAIN = some ⟨offer.commit, offer.generation + 2⟩ then 1 else 0,
    if selectAhead returned 2 MAIN origin offer = .refused then 1 else 0]

def moveVector : Array Nat := #[0, 3, 2, 4, 1, 1, 1, 1, 1, 1]

theorem history_move_vector : moveObservations = moveVector := by decide +kernel

end HistoryInterleaving
