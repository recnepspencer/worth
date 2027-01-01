/-
Why a live view narrowed to the fields it reads misses no change it shows,
why its sparse row deltas rebuild exactly the page a fresh evaluation
discloses, and why a grouped fold kept incrementally is exactly a fresh
grouping, touching at most two buckets per changed row; and why none of it
depends on a field withheld from the audience.

A live view (`Session::live`, `LivePage::with_fold`, `LivePage::grouped`) watches the
aspects of the fields its evaluation reads (`query::footprint`), so the
release fence judges only changes to them, and tells only those the
audience observes. An evaluation reads only rows whose read fields'
disclosure changed (`ReadView::changed_rows_within`), sets each in the
fold (`Fold::set`) and the page, and delivers a frame comparing
disclosures (`delta::frame`, `shared::changed_fields`); a moved posture
rebuilds.

The fixed page model is one entity of `width` fields, each stored as an optional
integer and disclosed as absent, withheld or a value; an audience is the
fields withheld from it. A query admits rows whose filter field discloses
a positive value, orders by one field and shows the fields it reads; a
grouped view folds one field's value per disclosed key.
-/

/- Assumptions & Code-Path Map
System guarantees:
  G7 Dynamic.dynamic_footprint_no_missed_change covers arbitrary sequences
     of disclosed writes, placements, links, postings and name transfers across a handoff.
     For Pairs and partitioned Coverage, PageRoutes::watch
     (crates/worth-relational/src/readings/recorded/page.rs) posts the
     aspect and end, even on a miss. Unpartitioned coverage widens to the
     projection. WatchFootprint::covers_posting checks both cell images
     in judged (crates/worth-home/src/live/footprint.rs).
     WatchFootprint::watch_name (crates/worth-relational/src/readings/recorded/names.rs)
     posts each traversed record for Resolution and Lineage, or the holder
     for HeldName. BranchRoutes::replace indexes name_routes.
     crates/worth-home/src/live/range.rs dispatches name_targets for
     the record and both holder images.
     Routes::of (crates/worth-home/src/live/registration.rs) uses selects_only
     before installing a selector. selector_preserves_obligations treats
     selector membership as an input for one table. Point and placement
     routes (including join postings) bypass that filter. Name keys travel
     separately. Traversal completeness and disclosure are assumptions.
     WatchFootprint::relation (crates/worth-relational/src/view/footprint.rs)
     posts both endpoint tables and the identified edge table for moves.
     placement_routes proves these keys match. Home judges directory changes
     through moved and observes (crates/worth-home/src/live/release.rs).
     Rust's && gap checks raw head movement only when the union was missing.
     With LiveCursor::registered (crates/worth-query-host/src/live/cursor.rs)
     the pre-install gap is empty and all overlapping edits are in during.
     DisplayFrames::accept (crates/worth-query-host/src/live/display.rs) drains
     disclosed supersessions. The retry budget is modeled separately in Quint.
     Watch::deliver (crates/worth-query-host/src/live/watch.rs) installs
     WatchFootprint::union via LiveCursor::narrow, checks the full BranchHead,
     then retires old routes. Subscription::narrow serializes route replacement
     with Home::notify_live. Environment assumptions are complete recorded
     reads, a fresh position for each branch movement and disclosure at the
     Home release fence. Each occurrence is classified by the registry lock
     and validation read. The overlap preserves old wake debt even if the
     candidate is abandoned. Mutants drop handoff debt, endpoint, posting,
     name and holder keys, selector bypass or head validation.
     Dynamic.dynamic_vector_conforms is replayed by
     crates/worth-home/tests/suite/formal_vectors.rs::posting_and_name_routes_match_the_dynamic_vector
     crates/worth-home/tests/suite/live_footprints.rs::a_selector_cannot_hide_an_independent_point_or_posting
     crates/worth-query-open/tests/suite/recorded_watch.rs::a_left_pair_watch_tracks_only_its_partners_entering_and_leaving
     crates/worth-query-open/tests/suite/recorded_watch.rs::a_name_transfer_wakes_resolution_and_both_holder_lookups
     crates/worth-query-open/tests/suite/recorded_watch.rs::a_spatial_miss_still_wakes_an_independent_point_on_the_same_table
     crates/worth-query-open/tests/suite/recorded_watch.rs::edge_only_links_and_unlinks_wake_only_the_recorded_endpoint
     crates/worth-query-open/tests/suite/recorded_watch.rs::a_write_to_the_new_target_before_installation_forces_a_fresh_read
     crates/worth-query-open/tests/suite/recorded_watch.rs::moving_an_endpoint_retracts_and_restores_a_surviving_edge_in_either_direction
     Deadline scheduling, authority and value equality are outside this
     handoff theorem.
  G1 Wake necessity and footprint soundness: `unjudged_commit_never_wakes`,
     `unwoken_commit_leaves_page`, `page_change_wakes`,
     `unwoken_commit_leaves_groups`, `posture_move_wakes`.
  G2 Sparse patch equivalence and S8 non-interference: `patch_between`,
     `patch_is_sparse`, `delta_rebuilds_page`, `poll_delta_rebuilds_page`,
     `withheld_edit_never_wakes`, `twin_polls_alike`, `withheld_edit_is_quiet`.
  G3 Grouped fold equivalence and the bucket-touch bound:
     `fold_matches_scratch`, `grouped_advance_matches_scratch`,
     `fold_touches_at_most_two_per_row`, `grouped_advance_touches`,
     `unchanged_row_touches_nothing`, `twin_groups_alike`,
     `undisclosed_joins_no_bucket`.
  G4 Directory-only changes: `directory_visibility` and `directory_twins`
     cover a watched table at a fixed cluster and unchanged posture.
  G5 Moves between scopes the audience reads alike: whatever rows move, the
     page, every limited page and every cursor stay as they were, so a
     `Quiet` poll is exact (`visible_move_is_quiet`,
     `visible_move_keeps_pages`).
  G6 A change stays owed until it is delivered: polls that tell nothing keep
     every commit, lag and switch they drained (`failed_poll_keeps_debt`), the
     next one tells them as the failed one would have and none does after it
     (`debt_repaid_once`), pacing hears each movement once
     (`fresh_reported_once`), and hidden movement leaves no debt and shows
     nothing (`hidden_debt_is_quiet`, `twin_edits_told_alike`).
     A changed page survives a failed poll (`failed_page_change_is_owed`).
     The last delivered answer survives every unsuccessful prefix and changes
     only when the reader settles its debt (`delivery_is_atomic`).

Assumptions (enforcing Rust symbol; production paths that could break it
between two evaluations; the mutant negating it):
  A1 Each field is stored in its own aspect, so a footprint of aspects is a
     footprint of fields: `EntityLayout::aspect_of` / `field_of`
     (crates/worth-query-settle/src/schema/entity.rs), built once at lowering.
     Paths: none at runtime (the layout is fixed per opened program).
  A2 The footprint is exactly what an evaluation reads: a page reads what
     its query filters, compares, orders and selects; a grouped view what
     admits a row, its key and folded field (`Serves::Page`,
     `Serves::Groups`, `query::footprint`, `Matcher::reading` in
     crates/worth-query-host/src/query/matcher.rs). Paths: `Session::live`
     narrows on open; `LivePage::refold` (`with_fold`, `grouped`) re-narrows, and a
     fresh view narrows again at its first poll (`LivePage::watch`, `drive` in
     crates/worth-query-host/src/live/page.rs) through `LiveCursor::narrow` and
     `Subscription::narrow`. Mutants: a page's / a grouped view's footprint omits
     its filter field.
  A3 The fence tells a change only when a watched field of a program row
     changed and the audience observes it change: `WatchFootprint::covers`
     (crates/worth-relational/src/view/footprint.rs),
     `footprint::judged` (crates/worth-home/src/live/footprint.rs), then
     `Home::notify_live` and its disclosed comparison
     (crates/worth-home/src/live.rs). Paths: every commit on the branch
     (`Home::notify_live` per landing).
     A row born or removed on a watched table is judged in every aspect;
     the model wakes on it unconditionally, which only adds wakes.
     Mutant: the fence tells a raw storage change of a withheld field.
  A4 A move of the audience's posture wakes and rebuilds, whatever the
     footprint: the posture path (`live_postures_moved`,
     crates/worth-home/src/live/posture.rs), which no footprint
     narrows, and `Admitted::update` rebuilding when the reopened posture
     differs (crates/worth-query-host/src/live/admitted.rs). An epoch-only
     move is readopted when Home::sees_any finds the same readable scopes
     and rights throughout the affected closure at both heads. An edge
     outside the policy does not move the epoch or seed that closure. The
     subscription takes the new posture without a lag or a wake, a poll
     reports it only when it drains no lag with it, and `Admitted::update`
     keys the rows it holds under it rather than rebuilding, sound because
     every right the audience holds over what it observes stands.
     Paths: grants, revocations, placements, time-bounded authority and
     relation moves. Mutants: a posture move does not wake; a revocation
     is applied incrementally.
  A5 A withheld field discloses `Withheld` whatever it stores
     (`worth_authz::Disclosure::project`, `DisclosedField`); environment
     assumption, proved in proofs/lean/authz/FieldDisclosureNonInterference.
     Mutant: a page row carries a withheld field as stored.
  A6 Every page row has the entity's width of slots and a distinct entity
     id (`disclose_fields` over `EntityLayout`,
     crates/worth-query-host/src/disclose/entity.rs); stated as hypotheses
     of `delta_rebuilds_page` and established for pages by `page_width` and
     `page_unique`.
  A7 A frame compares disclosures field by field and resets on reordered
     rows: `delta::frame`, `RowDelta::apply`
     (crates/worth-query-host/src/live/delta.rs) over `changed_fields`
     (crates/worth-query-host/src/session/shared.rs). Mutants: a patch carries
     unchanged fields; a frame skips the order check.
  A8 A set mirrors `Fold::set` (crates/worth-query-host/src/live/fold.rs): an
     unchanged row returns at once; a row leaving its bucket leaves it; the bucket
     it joins is upserted; each is touched. Mutants: a moved row stays in its old
     bucket; an unchanged row touches its bucket; a set touches a bucket it
     neither left nor joined.
  A9 `Tx::move_scope` (crates/worth-relational/src/commit/tx_scope.rs) replaces the
     directory while leaving a same-cluster bundle intact. `footprint::judged`
     (crates/worth-home/src/live/footprint.rs) retains the directory change and
     `Home::observes` (crates/worth-home/src/live/release.rs) judges the
     departure and arrival at their respective scopes.
     The environment supplies visibility at each scope. The directory
     mutant drops both halves. `directory_vector_conforms` reaches enter,
     leave and silence in the Rust footprint vector suite.
  A10 A row's position is its disclosed key, then its entity, and never the
     scope that discloses it: `SortKey` holds no scope and
     `RowOrder::compare_keys` ends in the entity
     (crates/worth-authz/src/disclosed/order.rs), as do the cursors made of
     it (crates/worth-authz/src/disclosed/page.rs). The model's rows carry the
     scope they stand in so an order reading it is expressible. Mutants: tied rows,
     and so the cursors after them, are placed by scope before entity; a page
     repeats the row its cursor follows; the final page offers another cursor.
  A11 The modelled rows are those the audience reads: a move to or from a
     scope it may not read is a row removed or born (A9), and a move to one
     disclosing other fields changes a disclosure, which the fence tells at
     each head's own scope (A3). Paths: `Tx::move_scope`, and an undo,
     merge or branch switch carrying one.
  A12 A cursor records what it drained before the next step that can fail:
     `LiveCursor::follow` records the switch and the lag of the branch left as
     it drains them, `LiveCursor::poll` reports `fresh` and `owed`, and only
     `LiveCursor::delivered` clears `owed`
     (crates/worth-query-host/src/live/cursor.rs). Paths: the three callers of
     `LiveCursor::poll`, which tools/choke_audit/chokepoints.json confines:
     `Changes::poll` (crates/worth-query-host/src/live/changes.rs),
     `RecordWatch::changed` (crates/worth-query-ops/src/ops_home/mod.rs) and
     `LivePage::drive` (crates/worth-query-host/src/live/page.rs), whose pages call
     `Changes::settle` to keep a held change and a refused evaluation owed.
     Reachability: `stream_vector_conforms` and `held_vector_conforms` refuse a
     poll at each of those steps and are replayed by the Rust suite. Mutants:
     a failed read clears the debt; a held change clears it; merging drops an
     earlier lag; a switch is recorded only once the branch is entered.
     `evaluate_groups` (crates/worth-query-host/src/live/grouped.rs) converts
     changed keys before updating Held::Groups. `band_vector_conforms` reaches
     a post-drain conversion error twice, then delivers from the old bucket.
     Mutant: a failed poll installs its candidate before conversion succeeds.
  A13 Pacing hears `fresh` alone (`LivePage::drive` into `plan_poll`), and a
     posture readopted through nothing the reader observes is neither movement
     nor debt (`Moved::any`, `Moved::disclosed`). Mutants: pacing hears what is
     owed; a readoption counts as movement.
  Reachability: `move_vector_conforms` moves tied rows on and off a limited
  page between edits. `wake_vector_conforms`, `page_vector_conforms` and
  `group_vector_conforms` evaluate the model on concrete edits that reach
  every wake verdict, an update, a leave, an enter, a reordering reset, a
  withheld edit's `Quiet`, a bucket move, a no-op, a removed bucket and its
  return; crates/worth-query-open/tests/suite/live_groups/footprint_vectors.rs
  makes the same edits in a real home and requires production to tell
  exactly these vectors.

Modeled Rust paths: worth-relational `WatchFootprint::covers`,
  `footprint::judged`, `Home::notify_live`,
  `ReadView::changed_rows_within`; worth-query-host `query::footprint`,
  `Matcher::reading`, `Admitted::update` (`apply`, `rebuild`),
  `Fold::set`, `Fold::rebuild`, `delta::frame`,
  `shared::changed_fields`, `RowDelta::apply`, `LivePage::poll`,
  `LiveCursor::poll`, `LiveCursor::follow`, `LiveCursor::delivered`,
  `Changes::poll`, `Changes::settle`, `LivePage::drive`, `evaluate_groups` (the
  delivered baseline, with a single derived i8 key in the replay). The
  disclosure-to-debt proofs classify one commit per poll at fixed posture.
  The general reader takes evaluation outcomes and candidate answers as
  inputs, including failures after drain. It abstracts from internal fold
  caches, codec implementation and scheduling of retries. worth-authz
  `RowOrder::compare_keys`, `RowOrder::page_keyed`.

Unmodeled Rust paths: a cursor's encoding and authentication
  (crates/worth-query-host/src/query/cursor.rs); the order among withheld and
  absent keys (the model ranks both below every value, then by id); pacing
  beyond the one debounced window and first retry of `held_vector_conforms`
  (`Demand::poll`, `plan_poll`, and `admit_page`, whose kernel is verified by Verus);
  `DensityAdaptive`'s choice to rebuild a dense batch (either path equals a fresh
  evaluation here); the arithmetic of bucket totals (`Totals`): an `Aggregate`
  is taken as a function of its bucket's rows; row-level policy evaluation and
  branch moves, undo and redo (all reach the posture or reopen path, which
  rebuilds); incremental handling of born and removed rows (the model
  rebuilds; `fold_matches_scratch` holds for any changed set covering
  them); counters (a `Counter` folds its total like an integer); the
  concurrency of wake delivery.

Rust witnesses:
  crates/worth-query-open/tests/suite/live_groups/buckets.rs::a_refused_bucket_key_keeps_the_last_delivered_groups_until_recovery
  crates/worth-query-open/tests/suite/live_changes/polling.rs::a_stream_repays_what_refused_polls_drained_as_the_delivery_model_proves
  crates/worth-query-open/tests/suite/live_queries/owed.rs::a_debounced_page_waits_and_delivers_as_the_delivery_model_proves
  crates/worth-query-open/tests/suite/live_groups/footprint_vectors.rs::production_keeps_tied_rows_and_cursors_in_place_as_the_move_model_proves
  crates/worth-query-open/tests/suite/live_groups/footprint_vectors.rs::production_page_frames_exactly_as_the_patch_model_proves
  crates/worth-query-open/tests/suite/live_groups/footprint_vectors.rs::production_wakes_exactly_as_the_footprint_model_proves
  crates/worth-query-open/tests/suite/live_groups/footprint_vectors.rs::scope_moves_wake_only_disclosed_footprints_and_deliver_enter_and_leave
  crates/worth-query-open/tests/suite/live_groups/footprint_vectors.rs::production_group_frames_exactly_as_the_fold_model_proves
  crates/worth-query-open/tests/suite/live_footprints/predicates.rs::a_display_edit_and_a_key_move_follow_the_disclosed_routing_vector
  crates/worth-query-open/tests/suite/live_footprints/predicates.rs::births_edits_moves_and_deletes_follow_the_proved_wake_vector
  crates/worth-query-open/tests/suite/live_footprints/placements.rs::a_principal_moving_across_the_read_boundary_leaves_and_reenters_its_page
  crates/worth-home/tests/suite/live_and_naming.rs::a_narrowed_in_range_edit_wakes_for_resync_when_the_clock_fails
  crates/worth-query-open/tests/suite/live_footprints/sharing.rs::overlapping_destinations_follow_the_proved_callback_order
  crates/worth-home/tests/suite/formal_vectors.rs::disclosed_keys_follow_the_same_routing_vector_as_live_pages
-/

namespace LiveFootprint

/-! ## Rows and their disclosure -/

/-- A field as stored: `none` where an optional field holds nothing. -/
abbrev Stored := Option Int

/-- A field as the audience observes it: `DisclosedField`, or nothing. -/
inductive Slot where
  | absent
  | withheld
  | value (v : Int)
  deriving DecidableEq, Repr

structure Row where
  id : Nat
  fields : List Stored
  scope : Nat
  deriving DecidableEq, Repr

/-- Field `f` of `r` as stored; past the row's fields, nothing. -/
def Row.stored (r : Row) (f : Nat) : Stored := (r.fields[f]?).join

/-- Field `f` of `r` as an audience withheld the fields `hidden` observes
it: withheld whatever it stores, else absent or its value. -/
def disclose (hidden : List Nat) (r : Row) (f : Nat) : Slot :=
  if f ∈ hidden then .withheld
  else match r.stored f with
    | none => .absent
    | some v => .value v

theorem disclose_eq_of_stored {h : List Nat} {r r' : Row} {f : Nat}
    (same : r.stored f = r'.stored f) : disclose h r f = disclose h r' f := by
  simp only [disclose, same]

/-! ## Queries, pages and groups, as a fresh evaluation reads them -/

/-- A declared query of one entity, as lowered: it admits a row whose
disclosed field `filter` is a positive value (`filter = "open > 0"`),
orders by field `order`, and selects `selected` (every field when the
declaration selects none). -/
structure Query where
  filter : Nat
  order : Nat
  selected : List Nat
  deriving DecidableEq

/-- How many fields the entity declares: every row's slots are this wide. -/
def width : Nat := 8

/-- The fields a live page of `q` reads of each row: what it filters,
orders and selects by. Their aspects are its footprint. -/
def pageReads (q : Query) : List Nat := q.filter :: q.order :: q.selected

def admits (filter : Nat) (h : List Nat) (r : Row) : Bool :=
  match disclose h r filter with
  | .value v => decide (0 < v)
  | _ => false

/-- A row's position under the order: its disclosed order field. -/
def rank : Slot → Int
  | .value v => v
  | _ => -1

/-- The slots of a row on the page: the fields the query reads, disclosed,
and nothing elsewhere. -/
def slotsOf (q : Query) (h : List Nat) (r : Row) : List Slot :=
  (List.range width).map fun f => if f ∈ pageReads q then disclose h r f else .absent

abbrev PageRow := Nat × List Slot
/-- A row with its position: its rank, then its tie break. -/
abbrev Entry := Int × Nat × PageRow

/-- What orders rows of one rank: the entity (`SortKey::entity`). -/
def tie (r : Row) : Nat := r.id

def entry (q : Query) (h : List Nat) (r : Row) : Option Entry :=
  if admits q.filter h r then some (rank (disclose h r q.order), tie r, r.id, slotsOf q h r)
  else none

def precedes (a b : Entry) : Bool := a.1 < b.1 || (a.1 == b.1 && a.2.1 < b.2.1)

def insertSorted (x : Entry) : List Entry → List Entry
  | [] => [x]
  | y :: ys => if precedes x y then x :: y :: ys else y :: insertSorted x ys

def sortEntries : List Entry → List Entry
  | [] => []
  | x :: xs => insertSorted x (sortEntries xs)

/-- The page a fresh evaluation of `q` discloses over the rows `w`. -/
def page (q : Query) (h : List Nat) (w : List Row) : List PageRow :=
  (sortEntries (w.filterMap (entry q h))).map fun e => e.2.2

/-- A cursor: the position of the last row returned. -/
abbrev Position := Int × Nat

def follows (p : Position) (e : Entry) : Bool := p.1 < e.1 || (p.1 == e.1 && p.2 < e.2.1)

/-- All entries strictly after the cursor, before the page limit. -/
def entriesAfter (q : Query) (h : List Nat) (after : Option Position)
    (w : List Row) : List Entry :=
  (sortEntries (w.filterMap (entry q h))).filter fun e => after.all (follows · e)

/-- The limited page after `after`. -/
def pageAfter (q : Query) (h : List Nat) (limit : Nat) (after : Option Position)
    (w : List Row) : List PageRow := ((entriesAfter q h after w).take limit).map (·.2.2)

/-- Like `RowOrder::page_keyed`, issue a cursor only when more rows follow. -/
def cursorAfter (q : Query) (h : List Nat) (limit : Nat) (after : Option Position)
    (w : List Row) : Option Position :=
  let rows := entriesAfter q h after w
  if rows.length > limit then
    (rows.take limit).getLast?.map fun e => (e.1, e.2.1)
  else none

/-- A grouped view: rows the filter admits, folded by `value` per `key`. -/
structure Grouping where
  filter : Nat
  key : Nat
  value : Nat
  deriving DecidableEq

/-- The fields a grouped view reads: what admits a row, its key and value. -/
def groupReads (g : Grouping) : List Nat := [g.filter, g.key, g.value]

/-- `Fold::placed`: the bucket and value of an admitted row when both
are disclosed values; a withheld or absent key or value joins no bucket. -/
def placement (g : Grouping) (h : List Nat) (r : Row) : Option (Int × Int) :=
  if admits g.filter h r then
    match disclose h r g.key, disclose h r g.value with
    | .value k, .value v => some (k, v)
    | _, _ => none
  else none

/-- Where a fresh grouping over `w` places entity `e`. -/
def scratchRows (g : Grouping) (h : List Nat) (w : List Row) (e : Nat) : Option (Int × Int) :=
  match w.find? (fun r => r.id == e) with
  | some r => placement g h r
  | none => none

/-- Rows `w` and `w'` pair up by id and disclose alike every field `P`
names. -/
def Agree (P : Nat → Prop) (h : List Nat) : List Row → List Row → Prop
  | [], [] => True
  | r :: rs, r' :: rs' =>
    r.id = r'.id ∧ (∀ f, P f → disclose h r f = disclose h r' f) ∧ Agree P h rs rs'
  | _, _ => False

theorem entry_congr {q : Query} {h : List Nat} {r r' : Row} (same : r.id = r'.id)
    (seen : ∀ f, f ∈ pageReads q → disclose h r f = disclose h r' f) :
    entry q h r = entry q h r' := by
  have filter := seen q.filter (by simp [pageReads])
  have order := seen q.order (by simp [pageReads])
  have slots : slotsOf q h r = slotsOf q h r' := by
    unfold slotsOf
    apply List.map_congr_left
    intro f _
    split
    · exact seen f (by assumption)
    · rfl
  have place : tie r = tie r' := same
  unfold entry admits
  rw [filter, order, slots, place, same]

theorem entries_congr (q : Query) (h : List Nat) :
    ∀ (w w' : List Row), Agree (· ∈ pageReads q) h w w' →
      w.filterMap (entry q h) = w'.filterMap (entry q h)
  | [], [], _ => rfl
  | r :: rs, r' :: rs', ⟨same, seen, rest⟩ => by
    rw [List.filterMap_cons, List.filterMap_cons, entry_congr same seen,
      entries_congr q h rs rs' rest]
  | [], _ :: _, a => a.elim
  | _ :: _, [], a => a.elim

theorem page_congr {q : Query} {h : List Nat} {w w' : List Row}
    (agree : Agree (· ∈ pageReads q) h w w') : page q h w = page q h w' := by
  unfold page
  rw [entries_congr q h w w' agree]

theorem placement_congr {g : Grouping} {h : List Nat} {r r' : Row}
    (seen : ∀ f, f ∈ groupReads g → disclose h r f = disclose h r' f) :
    placement g h r = placement g h r' := by
  have filter := seen g.filter (by simp [groupReads])
  have key := seen g.key (by simp [groupReads])
  have value := seen g.value (by simp [groupReads])
  unfold placement admits
  rw [filter, key, value]

theorem scratch_congr (g : Grouping) (h : List Nat) :
    ∀ (w w' : List Row), Agree (· ∈ groupReads g) h w w' →
      ∀ e, scratchRows g h w e = scratchRows g h w' e
  | [], [], _, _ => rfl
  | r :: rs, r' :: rs', ⟨same, seen, rest⟩, e => by
    have ih := scratch_congr g h rs rs' rest e
    unfold scratchRows at ih ⊢
    cases hit : (r'.id == e)
    · simp only [List.find?_cons, same, hit]
      exact ih
    · simp only [List.find?_cons, same, hit]
      exact placement_congr seen
  | [], _ :: _, a, _ => a.elim
  | _ :: _, [], a, _ => a.elim

/-! ## Wakes: the footprint, then the release fence -/

/-- The fields a commit rewrote in row `r`, now `r'`: the keys it changed. -/
def changedFields (r r' : Row) : List Nat :=
  (List.range (max r.fields.length r'.fields.length)).filter fun f => r.stored f != r'.stored f

/-- Every field a commit changed of the rows `w`, now `w'`. -/
def changes : List Row → List Row → List Nat
  | r :: rs, r' :: rs' => changedFields r r' ++ changes rs rs'
  | _, _ => []

/-- `footprint::judged`, then the release fence (`Home::notify_live`):
a changed field of a row is told when the footprint `fp` watches it and
the audience observes it change. -/
def seen (fp h : List Nat) : List Row → List Row → Bool
  | r :: rs, r' :: rs' =>
    (changedFields r r').any (fun f => fp.contains f && disclose h r f != disclose h r' f) ||
      seen fp h rs rs'
  | _, _ => false

/-- Whether a commit from `w` to `w'` wakes a subscription narrowed to `fp`:
a move of the audience's posture always does, as does a row born or
removed; otherwise only a change the fence tells. -/
def wakes (fp h : List Nat) (moved : Bool) (w w' : List Row) : Bool :=
  moved || w.map Row.id != w'.map Row.id || seen fp h w w'

theorem stored_eq_of_unchanged {r r' : Row} {f : Nat} (kept : f ∉ changedFields r r') :
    r.stored f = r'.stored f := by
  by_cases inside : f < max r.fields.length r'.fields.length
  · by_cases same : r.stored f = r'.stored f
    · exact same
    · exact absurd (by simp [changedFields, inside, same]) kept
  · have left : r.fields[f]? = none := List.getElem?_eq_none (by omega)
    have right : r'.fields[f]? = none := List.getElem?_eq_none (by omega)
    simp [Row.stored, left, right]

theorem changed_of_disclosed {h : List Nat} {r r' : Row} {f : Nat}
    (differs : disclose h r f ≠ disclose h r' f) : f ∈ changedFields r r' :=
  Classical.byContradiction fun kept => differs (disclose_eq_of_stored (stored_eq_of_unchanged kept))

/-- The fence tells exactly a watched field whose disclosure changed. -/
theorem told_iff {fp h : List Nat} {r r' : Row} :
    (changedFields r r').any (fun f => fp.contains f && disclose h r f != disclose h r' f) = true ↔
      ∃ f, f ∈ fp ∧ disclose h r f ≠ disclose h r' f := by
  simp only [List.any_eq_true, Bool.and_eq_true, List.contains_iff_mem, bne_iff_ne, ne_eq]
  constructor
  · intro ⟨f, _, watched, differs⟩
    exact ⟨f, watched, differs⟩
  · intro ⟨f, watched, differs⟩
    exact ⟨f, changed_of_disclosed differs, watched, differs⟩

theorem ids_length {w w' : List Row} (ids : w.map Row.id = w'.map Row.id) : w.length = w'.length := by
  simpa using congrArg List.length ids

theorem unseen_agree (fp h : List Nat) :
    ∀ (w w' : List Row), w.map Row.id = w'.map Row.id → seen fp h w w' = false →
      Agree (· ∈ fp) h w w'
  | [], [], _, _ => trivial
  | r :: rs, r' :: rs', ids, quiet => by
    simp only [List.map_cons, List.cons.injEq] at ids
    simp only [seen, Bool.or_eq_false_iff] at quiet
    refine ⟨ids.1, fun f watched => ?_, unseen_agree fp h rs rs' ids.2 quiet.2⟩
    exact Classical.byContradiction fun differs =>
      Bool.false_ne_true (quiet.1 ▸ told_iff.mpr ⟨f, watched, differs⟩)
  | [], _ :: _, ids, _ => absurd (ids_length ids) (by simp)
  | _ :: _, [], ids, _ => absurd (ids_length ids) (by simp)

/-- **Wake necessity.** A commit changing no field the footprint watches,
under an unmoved posture, with no row born or removed, wakes nothing. -/
theorem unjudged_commit_never_wakes (fp h : List Nat) :
    ∀ (w w' : List Row), w.map Row.id = w'.map Row.id → (∀ f, f ∈ changes w w' → f ∉ fp) →
      wakes fp h false w w' = false
  | [], [], _, _ => by simp [wakes, seen]
  | r :: rs, r' :: rs', ids, unwatched => by
    have rest := unjudged_commit_never_wakes fp h rs rs'
      (by simp only [List.map_cons, List.cons.injEq] at ids; exact ids.2)
      (fun f c => unwatched f (by simp [changes, c]))
    simp only [wakes, Bool.false_or, Bool.or_eq_false_iff, bne_eq_false_iff_eq] at rest ⊢
    refine ⟨ids, ?_⟩
    simp only [seen, Bool.or_eq_false_iff, rest.2, and_true]
    rw [Bool.eq_false_iff]
    intro told
    have ⟨f, watched, differs⟩ := told_iff.mp told
    exact unwatched f (by simp [changes, changed_of_disclosed differs]) watched
  | [], _ :: _, ids, _ => absurd (ids_length ids) (by simp)
  | _ :: _, [], ids, _ => absurd (ids_length ids) (by simp)

theorem unwoken_agree {fp h : List Nat} {w w' : List Row}
    (quiet : wakes fp h false w w' = false) : Agree (· ∈ fp) h w w' := by
  simp only [wakes, Bool.false_or, Bool.or_eq_false_iff, bne_eq_false_iff_eq] at quiet
  exact unseen_agree fp h w w' quiet.1 quiet.2

/-- **Footprint soundness (pages).** A commit that wakes no live page of
`q` leaves the page a fresh evaluation discloses as it was, so `Quiet` is
its exact answer. -/
theorem unwoken_commit_leaves_page (q : Query) (h : List Nat) (w w' : List Row)
    (quiet : wakes (pageReads q) h false w w' = false) : page q h w = page q h w' :=
  page_congr (unwoken_agree quiet)

/-- **Footprint soundness (pages), converse.** A commit changing the
disclosed page, its membership, order or any field it shows, wakes it. -/
theorem page_change_wakes (q : Query) (h : List Nat) (w w' : List Row)
    (moved : page q h w ≠ page q h w') : wakes (pageReads q) h false w w' = true := by
  cases quiet : wakes (pageReads q) h false w w'
  · exact absurd (unwoken_commit_leaves_page q h w w' quiet) moved
  · rfl

/-- **Footprint soundness (groups).** A commit that wakes no grouped view
leaves where a fresh grouping places every row as it was. -/
theorem unwoken_commit_leaves_groups (g : Grouping) (h : List Nat) (w w' : List Row)
    (quiet : wakes (groupReads g) h false w w' = false) :
    scratchRows g h w = scratchRows g h w' :=
  funext (scratch_congr g h w w' (unwoken_agree quiet))

/-- A move of the audience's posture always wakes, whatever the footprint. -/
theorem posture_move_wakes (fp h : List Nat) (w w' : List Row) : wakes fp h true w w' = true := by
  simp [wakes]

/-! ## S8: worlds differing only in withheld fields -/

/-- Rows `w` and `w'` pair up by id and store alike every field the
audience is not withheld. -/
def Twins (h : List Nat) : List Row → List Row → Prop
  | [], [] => True
  | r :: rs, r' :: rs' => r.id = r'.id ∧ (∀ f, f ∉ h → r.stored f = r'.stored f) ∧ Twins h rs rs'
  | _, _ => False

theorem twins_agree (P : Nat → Prop) (h : List Nat) :
    ∀ (w w' : List Row), Twins h w w' → Agree P h w w'
  | [], [], _ => trivial
  | r :: rs, r' :: rs', ⟨same, stored, rest⟩ => by
    refine ⟨same, fun f _ => ?_, twins_agree P h rs rs' rest⟩
    by_cases hidden : f ∈ h
    · simp [disclose, hidden]
    · exact disclose_eq_of_stored (stored f hidden)
  | [], _ :: _, t => t.elim
  | _ :: _, [], t => t.elim

theorem twins_ids (h : List Nat) :
    ∀ (w w' : List Row), Twins h w w' → w.map Row.id = w'.map Row.id
  | [], [], _ => rfl
  | _ :: rs, _ :: rs', ⟨same, _, rest⟩ => by simp [same, twins_ids h rs rs' rest]
  | [], _ :: _, t => t.elim
  | _ :: _, [], t => t.elim

/-- **S8.** A commit changing only fields withheld from the audience
wakes nothing, whatever the footprint. -/
theorem withheld_edit_never_wakes (fp h : List Nat) (w w' : List Row) (twins : Twins h w w') :
    wakes fp h false w w' = false := by
  have agree := twins_agree (· ∈ fp) h w w' twins
  have ids := twins_ids h w w' twins
  suffices quiet : seen fp h w w' = false by simp [wakes, ids, quiet]
  clear twins ids
  induction w generalizing w' with
  | nil => cases w' <;> simp [seen]
  | cons r rs ih =>
    cases w' with
    | nil => simp [seen]
    | cons r' rs' =>
      have ⟨_, same, rest⟩ := agree
      simp only [seen, Bool.or_eq_false_iff, ih rs' rest, and_true]
      rw [Bool.eq_false_iff]
      intro told
      have ⟨f, watched, differs⟩ := told_iff.mp told
      exact differs (same f watched)

/-! ## Sparse patches and frames -/

/-- `shared::changed_fields` from field `k` on: each field whose disclosure
differs, as disclosed now. -/
def betweenFrom : Nat → List Slot → List Slot → List (Nat × Slot)
  | k, b :: bs, a :: as => (if b = a then [] else [(k, a)]) ++ betweenFrom (k + 1) bs as
  | _, _, _ => []

def between (before after : List Slot) : List (Nat × Slot) := betweenFrom 0 before after

/-- `FieldPatch::apply`. -/
def patch (fields : List (Nat × Slot)) (slots : List Slot) : List Slot :=
  fields.foldl (fun s p => s.set p.1 p.2) slots

/-- `RowDelta`. -/
inductive Delta where
  | leave (e : Nat)
  | enter (at_ : Nat) (row : PageRow)
  | update (e : Nat) (fields : List (Nat × Slot))
  deriving DecidableEq

/-- `Frame` of a live page. -/
inductive Frame where
  | reset (rows : List PageRow)
  | delta (ds : List Delta)
  | quiet
  deriving DecidableEq

/-- `Vec::insert` at `at.min(len)`. -/
def insertAt : Nat → PageRow → List PageRow → List PageRow
  | 0, x, l => x :: l
  | _ + 1, x, [] => [x]
  | n + 1, x, y :: l => y :: insertAt n x l

/-- Patches the first row of id `e`. -/
def patchRow (e : Nat) (fields : List (Nat × Slot)) : List PageRow → List PageRow
  | [] => []
  | r :: rs => if r.1 = e then (r.1, patch fields r.2) :: rs else r :: patchRow e fields rs

/-- `RowDelta::apply`. -/
def applyDelta (rows : List PageRow) : Delta → List PageRow
  | .leave e => rows.filter fun r => r.1 != e
  | .enter at_ row => insertAt at_ row rows
  | .update e fields => patchRow e fields rows

def holds (rows : List PageRow) (e : Nat) : Bool := rows.any fun r => r.1 == e

/-- The ids of `rows` that `other` also holds, in order. -/
def kept (rows other : List PageRow) : List Nat := (rows.filter fun r => holds other r.1).map (·.1)

/-- Each row of the page now, from position `at_`: entered, or updated by
exactly the fields whose disclosure changed. -/
def entering (last : List PageRow) : Nat → List PageRow → List Delta
  | _, [] => []
  | at_, r :: rs =>
    (match last.find? (fun l => l.1 == r.1) with
      | none => [.enter at_ r]
      | some seen => if between seen.2 r.2 = [] then [] else [.update r.1 (between seen.2 r.2)]) ++
    entering last (at_ + 1) rs

/-- `delta::frame`: `Reset` when rows both hold changed order, else every
row that left, then every row that entered or changed, in order. -/
def frame (last now : List PageRow) : Frame :=
  if kept last now ≠ kept now last then .reset now
  else .delta ((last.filter fun r => !holds now r.1).map (fun r => .leave r.1) ++ entering last 0 now)

/-- One poll of a live page after a commit from `w` to `w'`: nothing
unless woken; when woken, nothing if the page repeats, else its frame. -/
def poll (q : Query) (h : List Nat) (moved : Bool) (w w' : List Row) : Frame :=
  if wakes (pageReads q) h moved w w' then
    if page q h w = page q h w' then .quiet else frame (page q h w) (page q h w')
  else .quiet

theorem patch_append (xs ys : List (Nat × Slot)) (s : List Slot) :
    patch (xs ++ ys) s = patch ys (patch xs s) := by
  simp [patch, List.foldl_append]

theorem patch_between_from :
    ∀ (bs as pre : List Slot), bs.length = as.length →
      patch (betweenFrom pre.length bs as) (pre ++ bs) = pre ++ as
  | [], [], _, _ => by simp [betweenFrom, patch]
  | b :: bs, a :: as, pre, len => by
    have ih := patch_between_from bs as (pre ++ [a]) (by simpa using len)
    simp only [List.length_append, List.length_singleton] at ih
    rw [betweenFrom, patch_append]
    have head : patch (if b = a then [] else [(pre.length, a)]) (pre ++ b :: bs) = pre ++ a :: bs := by
      split
      · subst b; rfl
      · simp [patch]
    rw [head, show pre ++ a :: bs = (pre ++ [a]) ++ bs by simp, ih]
    simp
  | [], _ :: _, _, len => absurd len (by simp)
  | _ :: _, [], _, len => absurd len (by simp)

/-- **Sparse patch exactness.** A patch applied to the row last delivered
gives the row now. -/
theorem patch_between (before after : List Slot) (len : before.length = after.length) :
    patch (between before after) before = after := by
  simpa [between] using patch_between_from before after [] len

theorem between_from_nil :
    ∀ (bs as : List Slot) (k : Nat), bs.length = as.length → betweenFrom k bs as = [] → bs = as
  | [], [], _, _, _ => rfl
  | b :: bs, a :: as, k, len, empty => by
    rw [betweenFrom] at empty
    split at empty
    · subst b
      rw [between_from_nil bs as (k + 1) (by simpa using len) (by simpa using empty)]
    · simp at empty
  | [], _ :: _, _, len, _ => absurd len (by simp)
  | _ :: _, [], _, len, _ => absurd len (by simp)

theorem between_from_sparse :
    ∀ (bs as : List Slot) (k : Nat) (p : Nat × Slot), p ∈ betweenFrom k bs as →
      ∃ i, p.1 = k + i ∧ bs[i]? ≠ some p.2 ∧ as[i]? = some p.2
  | b :: bs, a :: as, k, p, mem => by
    rw [betweenFrom, List.mem_append] at mem
    rcases mem with here | there
    · split at here
      · simp at here
      · rename_i differs
        simp only [List.mem_singleton] at here
        subst here
        exact ⟨0, by simp, by simpa using differs, by simp⟩
    · have ⟨i, at_, old, new⟩ := between_from_sparse bs as (k + 1) p there
      exact ⟨i + 1, by omega, by simpa using old, by simpa using new⟩
  | [], _, _, _, mem => by simp [betweenFrom] at mem
  | _ :: _, [], _, _, mem => by simp [betweenFrom] at mem

/-- **Sparse patch minimality.** A patch carries only fields whose
disclosure changed, each as disclosed now. -/
theorem patch_is_sparse (before after : List Slot) (p : Nat × Slot) (mem : p ∈ between before after) :
    before[p.1]? ≠ some p.2 ∧ after[p.1]? = some p.2 := by
  have ⟨i, at_, old, new⟩ := between_from_sparse before after 0 p mem
  rw [at_, Nat.zero_add]
  exact ⟨old, new⟩

theorem leaves_filter :
    ∀ (gone rows : List PageRow), (gone.map fun r => Delta.leave r.1).foldl applyDelta rows =
      rows.filter fun r => !(gone.map (·.1)).contains r.1
  | [], rows => (List.filter_eq_self.mpr fun _ _ => rfl).symm
  | g :: gs, rows => by
    simp only [List.map_cons, List.foldl_cons, applyDelta]
    rw [leaves_filter gs, List.filter_filter]
    apply List.filter_congr
    intro r _
    simp only [List.contains_cons, bne]
    generalize (gs.map (·.1)).contains r.1 = c
    generalize (r.1 == g.1) = b
    cases b <;> cases c <;> rfl

theorem left_rows (last now : List PageRow) :
    last.filter (fun r => !((last.filter fun l => !holds now l.1).map (·.1)).contains r.1) =
      last.filter fun r => holds now r.1 := by
  apply List.filter_congr
  intro r mem
  cases held : holds now r.1
  · have gone : r.1 ∈ (last.filter fun l => !holds now l.1).map (·.1) :=
      List.mem_map_of_mem (List.mem_filter.mpr ⟨mem, by simp [held]⟩)
    rw [List.contains_iff_mem.mpr gone]
    rfl
  · rw [Bool.not_eq_true']
    rw [Bool.eq_false_iff]
    intro contains
    have ⟨l, kept, same⟩ := List.mem_map.mp (List.contains_iff_mem.mp contains)
    have := (List.mem_filter.mp kept).2
    rw [same, held] at this
    simp at this

theorem find_unique :
    ∀ (l : List PageRow) (k : PageRow), (l.map (·.1)).Nodup → k ∈ l →
      l.find? (fun x => x.1 == k.1) = some k
  | x :: xs, k, nd, mem => by
    rw [List.map_cons, List.nodup_cons] at nd
    by_cases same : x.1 = k.1
    · rcases List.mem_cons.mp mem with here | there
      · subst here
        simp
      · exact absurd (same ▸ List.mem_map_of_mem there) nd.1
    · have there : k ∈ xs := by
        rcases List.mem_cons.mp mem with here | there
        · exact absurd (here ▸ rfl) same
        · exact there
      have miss : (x.1 == k.1) = false := by simpa using same
      simp only [List.find?_cons, miss]
      exact find_unique xs k nd.2 there

theorem insert_at_length (pre l : List PageRow) (x : PageRow) :
    insertAt pre.length x (pre ++ l) = pre ++ x :: l := by
  induction pre with
  | nil => rfl
  | cons y ys ih => simp [insertAt, ih]

theorem patch_row_at (fields : List (Nat × Slot)) (k : PageRow) (rest : List PageRow) :
    ∀ (pre : List PageRow), k.1 ∉ pre.map (·.1) →
      patchRow k.1 fields (pre ++ k :: rest) = pre ++ (k.1, patch fields k.2) :: rest
  | [], _ => by simp [patchRow]
  | y :: ys, fresh => by
    have other : y.1 ≠ k.1 := fun same => fresh (by simp [same])
    simp only [List.cons_append, patchRow, other, ↓reduceIte]
    rw [patch_row_at fields k rest ys (fun mem => fresh (by simp_all))]

theorem fresh_of_nodup {r : PageRow} :
    ∀ {pre rest : List PageRow}, ((pre ++ r :: rest).map (·.1)).Nodup → r.1 ∉ pre.map (·.1)
  | [], _, _ => by simp
  | x :: xs, rest, nd => by
    rw [List.cons_append, List.map_cons, List.nodup_cons] at nd
    intro mem
    rcases List.mem_cons.mp mem with here | there
    · exact nd.1 (by simp [← here])
    · exact fresh_of_nodup nd.2 there

theorem entering_rebuilds (last : List PageRow) (unique : (last.map (·.1)).Nodup) :
    ∀ (rest pre kr : List PageRow),
      ((pre ++ rest).map (·.1)).Nodup →
      kr.map (·.1) = (rest.filter fun r => holds last r.1).map (·.1) →
      (∀ k ∈ kr, k ∈ last) →
      (∀ k ∈ kr, ∀ r ∈ rest, k.1 = r.1 → k.2.length = r.2.length) →
      (entering last pre.length rest).foldl applyDelta (pre ++ kr) = pre ++ rest
  | [], pre, kr, _, ids, _, _ => by
    have : kr = [] := by simpa using ids
    simp [entering, this]
  | r :: rs, pre, kr, nd, ids, sub, widths => by
    have fresh := fresh_of_nodup nd
    have nd' : (((pre ++ [r]) ++ rs).map (·.1)).Nodup := by simpa using nd
    have step := entering_rebuilds last unique rs (pre ++ [r])
    simp only [List.length_append, List.length_singleton] at step
    rw [entering, List.foldl_append]
    cases found : last.find? (fun l => l.1 == r.1) with
    | none =>
      have absent : holds last r.1 = false := by
        rw [List.find?_eq_none] at found
        simpa [holds] using found
      simp only [List.filter_cons, absent] at ids
      simp only [List.foldl_cons, List.foldl_nil, applyDelta, insert_at_length]
      have := step kr nd' ids sub (fun k mem r' mem' => widths k mem r' (by simp [mem']))
      simpa using this
    | some seen =>
      have present : holds last r.1 = true := by
        have := List.find?_some found
        have mem := List.mem_of_find?_eq_some found
        simp only [holds, List.any_eq_true]
        exact ⟨seen, mem, this⟩
      simp only [List.filter_cons, present, ↓reduceIte, List.map_cons] at ids
      cases kr with
      | nil => simp at ids
      | cons k kr' =>
        simp only [List.map_cons, List.cons.injEq] at ids
        have inLast := sub k (by simp)
        have isSeen : seen = k := by
          have := find_unique last k unique inLast
          rw [ids.1] at this
          rw [this] at found
          exact (Option.some.inj found).symm
        subst isSeen
        have len := widths seen (by simp) r (by simp) ids.1
        have sub' : ∀ k ∈ kr', k ∈ last := fun k mem => sub k (by simp [mem])
        have widths' : ∀ k ∈ kr', ∀ r' ∈ rs, k.1 = r'.1 → k.2.length = r'.2.length :=
          fun k mem r' mem' => widths k (by simp [mem]) r' (by simp [mem'])
        by_cases empty : between seen.2 r.2 = []
        · have same : seen = r :=
            Prod.ext ids.1 (between_from_nil _ _ 0 len (by simpa [between] using empty))
          subst same
          simp only [empty, ↓reduceIte, List.foldl_nil]
          have := step kr' nd' ids.2 sub' widths'
          simpa using this
        · simp only [empty, ↓reduceIte, List.foldl_cons, List.foldl_nil, applyDelta]
          rw [← ids.1, patch_row_at _ seen kr' pre (ids.1 ▸ fresh), patch_between _ _ len,
            ids.1, show (r.1, r.2) = r from rfl]
          have := step kr' nd' ids.2 sub' widths'
          simpa using this

/-- **Sparse patch equivalence.** A `Delta` frame's row deltas, applied in
turn to the page last delivered (`RowDelta::apply`), rebuild exactly the
page now. -/
theorem delta_rebuilds_page (last now : List PageRow)
    (lastUnique : (last.map (·.1)).Nodup) (nowUnique : (now.map (·.1)).Nodup)
    (widths : ∀ l ∈ last, ∀ r ∈ now, l.1 = r.1 → l.2.length = r.2.length)
    (ds : List Delta) (framed : frame last now = .delta ds) :
    ds.foldl applyDelta last = now := by
  unfold frame at framed
  split at framed
  · cases framed
  · rename_i ordered
    have ordered : kept last now = kept now last := Classical.byContradiction ordered
    cases framed
    rw [List.foldl_append, leaves_filter, left_rows]
    have := entering_rebuilds last lastUnique now [] (last.filter fun r => holds now r.1)
      (by simpa using nowUnique) ordered (fun k mem => (List.mem_filter.mp mem).1)
      (fun k mem r mem' same => widths k (List.mem_filter.mp mem).1 r mem' same)
    simpa using this

theorem insert_perm (x : Entry) : ∀ (l : List Entry), (insertSorted x l).Perm (x :: l)
  | [] => List.Perm.refl _
  | y :: ys => by
    unfold insertSorted
    split
    · exact List.Perm.refl _
    · exact ((insert_perm x ys).cons y).trans (List.Perm.swap x y ys)

theorem sort_perm : ∀ (l : List Entry), (sortEntries l).Perm l
  | [] => List.Perm.refl _
  | x :: xs => (insert_perm x _).trans ((sort_perm xs).cons x)

theorem entry_shape {q : Query} {h : List Nat} {r : Row} {e : Entry} (found : entry q h r = some e) :
    e.2.2.1 = r.id ∧ e.2.2.2 = slotsOf q h r := by
  unfold entry at found
  split at found
  · cases found; exact ⟨rfl, rfl⟩
  · cases found

theorem entry_ids (q : Query) (h : List Nat) :
    ∀ (w : List Row), ((w.filterMap (entry q h)).map (·.2.2.1)).Sublist (w.map Row.id)
  | [] => by simp
  | r :: rs => by
    rw [List.filterMap_cons, List.map_cons]
    cases found : entry q h r with
    | none => exact (entry_ids q h rs).cons r.id
    | some e =>
      rw [List.map_cons, (entry_shape found).1]
      exact (entry_ids q h rs).cons_cons r.id

theorem page_unique (q : Query) (h : List Nat) (w : List Row) (unique : (w.map Row.id).Nodup) :
    ((page q h w).map (·.1)).Nodup := by
  unfold page
  rw [List.map_map]
  have : ((sortEntries (w.filterMap (entry q h))).map (·.2.2.1)).Perm
      ((w.filterMap (entry q h)).map (·.2.2.1)) := (sort_perm _).map _
  exact this.nodup_iff.mpr (unique.sublist (entry_ids q h w))

theorem page_width (q : Query) (h : List Nat) (w : List Row) :
    ∀ p ∈ page q h w, p.2.length = width := by
  intro p mem
  unfold page at mem
  have ⟨e, sorted, shaped⟩ := List.mem_map.mp mem
  have ⟨r, _, found⟩ := List.mem_filterMap.mp ((sort_perm _).mem_iff.mp sorted)
  rw [← shaped, (entry_shape found).2]
  simp [slotsOf]

/-- **Sparse patch equivalence (live pages).** Over rows of distinct ids,
a poll's `Delta`, applied to the page last delivered, rebuilds exactly
the page a fresh evaluation discloses now. -/
theorem poll_delta_rebuilds_page (q : Query) (h : List Nat) (moved : Bool) (w w' : List Row)
    (unique : (w.map Row.id).Nodup) (unique' : (w'.map Row.id).Nodup) (ds : List Delta)
    (polled : poll q h moved w w' = .delta ds) : ds.foldl applyDelta (page q h w) = page q h w' := by
  unfold poll at polled
  split at polled
  · split at polled
    · cases polled
    · exact delta_rebuilds_page _ _ (page_unique q h w unique) (page_unique q h w' unique')
        (fun l mem r mem' _ => by rw [page_width q h w l mem, page_width q h w' r mem'])
        ds polled
  · cases polled

theorem twin_disclose {h : List Nat} {r r' : Row} (stored : ∀ f, f ∉ h → r.stored f = r'.stored f)
    (f : Nat) : disclose h r f = disclose h r' f := by
  by_cases hidden : f ∈ h
  · simp [disclose, hidden]
  · exact disclose_eq_of_stored (stored f hidden)

theorem seen_twins (fp h : List Nat) :
    ∀ (a a' b b' : List Row), Twins h a b → Twins h a' b' → seen fp h a a' = seen fp h b b'
  | [], _, [], _, _, _ => by simp [seen]
  | _ :: _, [], _ :: _, [], _, _ => by simp [seen]
  | r :: rs, r' :: rs', s :: ss, s' :: ss', ⟨_, t, ts⟩, ⟨_, t', ts'⟩ => by
    simp only [seen]
    rw [seen_twins fp h rs rs' ss ss' ts ts']
    congr 1
    apply Bool.eq_iff_iff.mpr
    rw [told_iff, told_iff]
    simp only [twin_disclose t, twin_disclose t']
  | [], _, _ :: _, _, t, _ => t.elim
  | _ :: _, _, [], _, t, _ => t.elim
  | _ :: _, [], _ :: _, _ :: _, _, t' => t'.elim
  | _ :: _, _ :: _, _ :: _, [], _, t' => t'.elim

/-- **S8 non-interference (live pages).** Worlds that differ only in
fields withheld from the audience, before and after a commit, poll to the
same frame. -/
theorem twin_polls_alike (q : Query) (h : List Nat) (moved : Bool) (w₁ w₁' w₂ w₂' : List Row)
    (before : Twins h w₁ w₂) (after : Twins h w₁' w₂') :
    poll q h moved w₁ w₁' = poll q h moved w₂ w₂' := by
  have p := page_congr (twins_agree (· ∈ pageReads q) h _ _ before)
  have p' := page_congr (twins_agree (· ∈ pageReads q) h _ _ after)
  unfold poll wakes
  rw [p, p', twins_ids h _ _ before, twins_ids h _ _ after,
    seen_twins (pageReads q) h _ _ _ _ before after]

/-- **S8 non-interference (live pages).** A commit changing only fields
withheld from the audience polls `Quiet`. -/
theorem withheld_edit_is_quiet (q : Query) (h : List Nat) (w w' : List Row) (twins : Twins h w w') :
    poll q h false w w' = .quiet := by
  simp [poll, withheld_edit_never_wakes (pageReads q) h w w' twins]

/-! ## Moves between scopes the audience reads alike -/

/-- Rows `w` and `w'` pair up by id and store the same fields; any of them
may stand in another scope. -/
def Moved : List Row → List Row → Prop
  | [], [] => True
  | r :: rs, r' :: rs' => r.id = r'.id ∧ r.fields = r'.fields ∧ Moved rs rs'
  | _, _ => False

theorem moved_twins (h : List Nat) : ∀ (w w' : List Row), Moved w w' → Twins h w w'
  | [], [], _ => trivial
  | _ :: rs, _ :: rs', ⟨same, fields, rest⟩ =>
    ⟨same, fun _ _ => by simp [Row.stored, fields], moved_twins h rs rs' rest⟩
  | [], _ :: _, m => m.elim
  | _ :: _, [], m => m.elim

/-- **Visible moves, live pages.** Moving rows between scopes the audience
reads alike leaves the page a fresh evaluation discloses, and polls
`Quiet`: no move needs telling, because none changes what is shown. -/
theorem visible_move_is_quiet (q : Query) (h : List Nat) (w w' : List Row) (moved : Moved w w') :
    page q h w = page q h w' ∧ poll q h false w w' = .quiet :=
  have twins := moved_twins h w w' moved
  ⟨page_congr (twins_agree _ h w w' twins), withheld_edit_is_quiet q h w w' twins⟩

/-- **Visible moves, limited pages and cursors.** However the rows move
between two reads, every limited page holds the same rows, and the cursor
it hands out is the same position. -/
theorem visible_move_keeps_pages (q : Query) (h : List Nat) (limit : Nat)
    (after : Option Position) (w w' : List Row) (moved : Moved w w') :
    pageAfter q h limit after w = pageAfter q h limit after w' ∧
      cursorAfter q h limit after w = cursorAfter q h limit after w' := by
  have same : entriesAfter q h after w = entriesAfter q h after w' := by
    unfold entriesAfter
    rw [entries_congr q h w w' (twins_agree _ h w w' (moved_twins h w w' moved))]
  exact ⟨by rw [pageAfter, pageAfter, same], by rw [cursorAfter, cursorAfter, same]⟩

/-! ## Grouped folds: `Fold::set` -/

/-- A grouped fold's state: where each folded row is, with the value it
contributes (`Fold::rows`); each bucket's logical contributions
(`Fold::buckets`); and the buckets the evaluation changed. -/
structure Fold where
  rows : Nat → Option (Int × Int)
  buckets : Int → Nat → Option Int
  touched : List Int

def upd (rows : Nat → Option (Int × Int)) (e : Nat) (now : Option (Int × Int)) :
    Nat → Option (Int × Int) :=
  fun e' => if e' = e then now else rows e'

/-- The bucket store without row `e` of bucket `b` (the removal in `Fold::set`). -/
def clear (buckets : Int → Nat → Option Int) (b : Int) (e : Nat) : Int → Nat → Option Int :=
  fun b' e' => if b' = b ∧ e' = e then none else buckets b' e'

/-- The bucket store with row `e` of bucket `b` holding `v`. -/
def put (buckets : Int → Nat → Option Int) (b : Int) (e : Nat) (v : Int) : Int → Nat → Option Int :=
  fun b' e' => if b' = b ∧ e' = e then some v else buckets b' e'

def touch (b : Int) (touched : List Int) : List Int := if b ∈ touched then touched else b :: touched

/-- `Fold::set`: row `e` now placed at `now`, or folded no longer. A
row whose bucket and value are as they were touches nothing; a row
leaving its bucket leaves it, and the bucket it joins is touched. -/
def Fold.set (s : Fold) (e : Nat) (now : Option (Int × Int)) : Fold :=
  if s.rows e = now then s
  else
    let left : Fold := match s.rows e with
      | some (b, _) =>
        { s with
          buckets := if now.map Prod.fst = some b then s.buckets else clear s.buckets b e
          touched := touch b s.touched }
      | none => s
    match now with
    | some (b, v) =>
      { left with rows := upd left.rows e now, buckets := put left.buckets b e v,
                  touched := touch b left.touched }
    | none => { left with rows := upd left.rows e now }

/-- The bucket store a placement of every row determines. -/
def bucketOf (rows : Nat → Option (Int × Int)) (b : Int) (e : Nat) : Option Int :=
  match rows e with
  | some (b', v) => if b' = b then some v else none
  | none => none

/-- Each bucket holds exactly the rows placed in it, with their values. -/
def Consistent (s : Fold) : Prop := ∀ b e, s.buckets b e = bucketOf s.rows b e

theorem set_rows (s : Fold) (e : Nat) (now : Option (Int × Int)) :
    (s.set e now).rows = upd s.rows e now := by
  unfold Fold.set
  by_cases same : s.rows e = now
  · rw [ite_eq_left same]
    funext e'
    by_cases at_ : e' = e <;> simp [upd, at_, same]
  · rw [ite_eq_right same]
    cases hw : s.rows e with
    | none => cases now <;> rfl
    | some p => cases now <;> rfl

theorem set_consistent (s : Fold) (e : Nat) (now : Option (Int × Int)) (cons : Consistent s) :
    Consistent (s.set e now) := by
  obtain ⟨rows, buckets, touched⟩ := s
  have stored : buckets = fun b e => bucketOf rows b e := funext fun b => funext fun e => cons b e
  subst stored
  intro b e'
  rw [set_rows]
  unfold Fold.set
  by_cases same : rows e = now
  · rw [ite_eq_left same]
    have : upd rows e now = rows := by
      funext x
      by_cases hx : x = e <;> simp [upd, hx, same]
    rw [this]
  · rw [ite_eq_right same]
    by_cases at_ : e' = e
    · subst at_
      cases hw : rows e' with
      | none =>
        cases now with
        | none => exact absurd hw same
        | some p =>
          obtain ⟨nb, nv⟩ := p
          by_cases hb : nb = b <;> simp_all [put, upd, bucketOf, eq_comm]
      | some p =>
        obtain ⟨ob, ov⟩ := p
        cases now with
        | none => by_cases hb : ob = b <;> simp_all [clear, upd, bucketOf, eq_comm]
        | some p =>
          obtain ⟨nb, nv⟩ := p
          by_cases hb : nb = b <;> by_cases ho : ob = b <;> by_cases hn : ob = nb <;>
            simp_all [put, clear, upd, bucketOf, eq_comm]
    · have other : ∀ (x : Option (Int × Int)), (upd rows e x) e' = rows e' := by
        intro x; simp [upd, at_]
      cases hw : rows e with
      | none =>
        cases now with
        | none => exact absurd hw same
        | some p =>
          obtain ⟨nb, nv⟩ := p
          simp [hw, put, bucketOf, other, at_]
      | some p =>
        obtain ⟨ob, ov⟩ := p
        cases now with
        | none => simp [hw, clear, bucketOf, other, at_]
        | some p =>
          obtain ⟨nb, nv⟩ := p
          by_cases hn : nb = ob <;> simp [hw, put, clear, bucketOf, other, at_, hn]

/-- **No-op row.** A row whose bucket and value are as they were touches
nothing. -/
theorem unchanged_row_touches_nothing (s : Fold) (e : Nat) (now : Option (Int × Int))
    (same : s.rows e = now) : s.set e now = s := by
  simp [Fold.set, same]

theorem touch_length (b : Int) (t : List Int) : (touch b t).length ≤ t.length + 1 := by
  unfold touch; split <;> simp

theorem set_touches (s : Fold) (e : Nat) (now : Option (Int × Int)) :
    (s.set e now).touched.length ≤ s.touched.length + 2 := by
  unfold Fold.set
  by_cases same : s.rows e = now
  · rw [ite_eq_left same]; omega
  · rw [ite_eq_right same]
    cases hw : s.rows e with
    | none =>
      cases now with
      | none => simp
      | some p =>
        obtain ⟨nb, nv⟩ := p
        have := touch_length nb s.touched
        simp only; omega
    | some p =>
      obtain ⟨ob, ov⟩ := p
      have once := touch_length ob s.touched
      cases now with
      | none => simp only; omega
      | some p =>
        obtain ⟨nb, nv⟩ := p
        have twice := touch_length nb (touch ob s.touched)
        simp only; omega

/-- `k` changed rows, each set in turn. -/
def advanceFold (s : Fold) (changed : List Nat) (now : Nat → Option (Int × Int)) : Fold :=
  changed.foldl (fun s e => s.set e (now e)) s

/-- **Bucket-touch bound.** `k` changed rows touch at most `2k` buckets. -/
theorem fold_touches_at_most_two_per_row (now : Nat → Option (Int × Int)) :
    ∀ (changed : List Nat) (s : Fold),
      (advanceFold s changed now).touched.length ≤ s.touched.length + 2 * changed.length
  | [], s => by simp [advanceFold]
  | e :: es, s => by
    have rest := fold_touches_at_most_two_per_row now es (s.set e (now e))
    have one := set_touches s e (now e)
    simp only [advanceFold, List.foldl_cons, List.length_cons] at rest ⊢
    omega

theorem advance_matches (now : Nat → Option (Int × Int)) :
    ∀ (changed : List Nat) (s : Fold), Consistent s → (∀ e, s.rows e ≠ now e → e ∈ changed) →
      (advanceFold s changed now).rows = now ∧ Consistent (advanceFold s changed now)
  | [], s, cons, covers => by
    refine ⟨funext fun e => ?_, cons⟩
    exact Classical.byContradiction fun differs => by simpa using covers e differs
  | e :: es, s, cons, covers => by
    apply advance_matches now es (s.set e (now e)) (set_consistent s e (now e) cons)
    intro e' differs
    rw [set_rows] at differs
    by_cases at_ : e' = e
    · simp [upd, at_] at differs
    · have := covers e' (by simpa [upd, at_] using differs)
      simpa [at_] using this

/-- **Grouped fold equivalence.** From a fold consistent with where it
placed every row, setting each row whose placement changed rebuilds
exactly the fold a fresh grouping makes: every row placed as it is placed
now, and every bucket holding exactly its rows. -/
theorem fold_matches_scratch (s : Fold) (changed : List Nat) (now : Nat → Option (Int × Int))
    (cons : Consistent s) (covers : ∀ e, s.rows e ≠ now e → e ∈ changed) :
    (advanceFold s changed now).rows = now ∧
      ∀ b e, (advanceFold s changed now).buckets b e = bucketOf now b e := by
  have ⟨rows, cons'⟩ := advance_matches now changed s cons covers
  refine ⟨rows, fun b e => ?_⟩
  rw [cons' b e, rows]

/-! ## A grouped view's evaluation: `Admitted::update` -/

/-- `ReadView::changed_rows_within`: the rows whose watched fields'
disclosure changed. -/
def changedIds (fp h : List Nat) : List Row → List Row → List Nat
  | r :: rs, r' :: rs' =>
    (if fp.any (fun f => disclose h r f != disclose h r' f) then [r.id] else []) ++
      changedIds fp h rs rs'
  | _, _ => []

/-- A rebuild: every row placed afresh (the bucket-touch bound is about
incremental sets; a rebuild touches every bucket). -/
def rebuild (g : Grouping) (h : List Nat) (w : List Row) : Fold :=
  { rows := scratchRows g h w, buckets := bucketOf (scratchRows g h w), touched := [] }

/-- `Admitted::update` for a grouped view, from the fold over `w` under the
audience's posture `h` to the rows `w'` under `h'`: a moved posture (a
grant or revocation) or a row born or removed rebuilds; otherwise each
row whose watched fields' disclosure changed is set in turn. -/
def advance (g : Grouping) (h h' : List Nat) (w w' : List Row) (s : Fold) : Fold :=
  if h ≠ h' ∨ w.map Row.id ≠ w'.map Row.id then rebuild g h' w'
  else advanceFold { s with touched := [] } (changedIds (groupReads g) h w w') (scratchRows g h w')

theorem changed_covers (g : Grouping) (h : List Nat) :
    ∀ (w w' : List Row), w.map Row.id = w'.map Row.id → ∀ e,
      scratchRows g h w e ≠ scratchRows g h w' e → e ∈ changedIds (groupReads g) h w w'
  | [], [], _, _, differs => absurd rfl differs
  | r :: rs, r' :: rs', ids, e, differs => by
    simp only [List.map_cons, List.cons.injEq] at ids
    unfold scratchRows at differs
    simp only [changedIds, List.mem_append]
    cases hit : (r.id == e)
    · have hit' : (r'.id == e) = false := by rw [← ids.1]; exact hit
      simp only [List.find?_cons, hit, hit'] at differs
      exact Or.inr (changed_covers g h rs rs' ids.2 e differs)
    · have hit' : (r'.id == e) = true := by rw [← ids.1]; exact hit
      simp only [List.find?_cons, hit, hit'] at differs
      left
      have told : (groupReads g).any (fun f => disclose h r f != disclose h r' f) = true := by
        rw [List.any_eq_true]
        exact Classical.byContradiction fun quiet => differs (placement_congr fun f mem =>
          Classical.byContradiction fun ne => quiet ⟨f, mem, by simpa using ne⟩)
      simp only [told, ↓reduceIte, List.mem_singleton]
      exact (beq_iff_eq.mp hit).symm
  | [], _ :: _, ids, _, _ => absurd (ids_length ids) (by simp)
  | _ :: _, [], ids, _, _ => absurd (ids_length ids) (by simp)

/-- **Grouped fold equivalence (live).** From a fold matching a fresh
grouping of `w` under `h`, an evaluation at `w'` under `h'` (inserts,
updates, deletes, bucket moves, revocations) matches a fresh grouping of
`w'` under `h'`: every row placed as it is now, every bucket holding
exactly its rows. A withheld or absent key or value joins no bucket. -/
theorem grouped_advance_matches_scratch (g : Grouping) (h h' : List Nat) (w w' : List Row)
    (s : Fold) (cons : Consistent s) (start : s.rows = scratchRows g h w) :
    (advance g h h' w w' s).rows = scratchRows g h' w' ∧
      ∀ b e, (advance g h h' w w' s).buckets b e = bucketOf (scratchRows g h' w') b e := by
  unfold advance
  split
  · exact ⟨rfl, fun _ _ => rfl⟩
  · rename_i kept
    have same : h = h' := Classical.byContradiction fun moved => kept (Or.inl moved)
    have ids : w.map Row.id = w'.map Row.id :=
      Classical.byContradiction fun moved => kept (Or.inr moved)
    subst same
    exact fold_matches_scratch { s with touched := [] } _ _ cons fun e differs =>
      changed_covers g h w w' ids e (start ▸ differs)

/-- **Bucket-touch bound (live).** An incremental evaluation touches at
most two buckets per row whose watched fields' disclosure changed. -/
theorem grouped_advance_touches (g : Grouping) (h : List Nat) (w w' : List Row) (s : Fold)
    (ids : w.map Row.id = w'.map Row.id) :
    (advance g h h w w' s).touched.length ≤ 2 * (changedIds (groupReads g) h w w').length := by
  unfold advance
  rw [ite_eq_right (by simp [ids])]
  have := fold_touches_at_most_two_per_row (scratchRows g h w') (changedIds (groupReads g) h w w')
    { s with touched := [] }
  simpa using this

/-- **S8 (groups).** Worlds differing only in withheld fields group alike. -/
theorem twin_groups_alike (g : Grouping) (h : List Nat) (w w' : List Row) (twins : Twins h w w') :
    scratchRows g h w = scratchRows g h w' :=
  funext (scratch_congr g h w w' (twins_agree _ h w w' twins))

/-- **S8 (groups).** A row whose key or value is withheld joins no bucket,
exactly as one whose key or value is absent. -/
theorem undisclosed_joins_no_bucket (g : Grouping) (h : List Nat) (r : Row)
    (undisclosed : disclose h r g.key = .withheld ∨ disclose h r g.key = .absent ∨
      disclose h r g.value = .withheld ∨ disclose h r g.value = .absent) :
    placement g h r = none := by
  unfold placement
  split
  · rcases undisclosed with u | u | u | u <;> rw [u] <;> split <;> simp_all
  · rfl

/-! ## Conformance vectors

`crates/worth-query-open/tests/suite/live_groups/footprint_vectors.rs`
reads every `Edits` and `Vector` definition below from this file, makes
the same edits to the same accounts in a real home, and requires
production's wakes and frames to be exactly the vectors these theorems
compute. -/

/-- An account's fields: label, region, balance, credits, note, open,
desk (optional, sensitive) and exposure (sensitive). -/
def account (label region balance : Nat) : List Stored :=
  [some ↑label, some ↑region, some ↑balance, some 0, some 0, some 1, none, some 0]

/-- Eight open accounts: the `i`-th labelled `10 + i`, in region `i % 3`,
holding `i + 1`. -/
def desk : List Row := (List.range 8).map fun i => ⟨i, account (10 + i) (i % 3) (i + 1), 0⟩

/-- Sets field `field` of row `row` to `value`; field 8 inserts row `row`
labelled `value` in region 0 holding 1, and field 9 moves row `row` to
scope `value`, which the viewer reads as it reads scope 0. -/
def edit (w : List Row) (row field value : Nat) : List Row :=
  if field = 8 then w ++ [⟨row, account value 0 1, 0⟩]
  else if field = 9 then w.map fun r => if r.id = row then { r with scope := value } else r
  else w.map fun r => if r.id = row then { r with fields := r.fields.set field (some ↑value) } else r

def triples : List Nat → List (Nat × Nat × Nat)
  | a :: b :: c :: rest => (a, b, c) :: triples rest
  | _ => []

/-- The viewer: every field but the sensitive desk and exposure. -/
def viewer : List Nat := [6, 7]

/-- Open accounts' labels, by label. -/
def openLabels : Query := ⟨5, 0, [0]⟩
/-- Every field of open accounts, by label. -/
def openAccounts : Query := ⟨5, 0, List.range 8⟩
/-- The open accounts' balances by region. -/
def regions : Grouping := ⟨5, 1, 2⟩

def bit (b : Bool) : Nat := if b then 1 else 0

/-- Per edit: whether it wakes the open labels' page, the open accounts'
page, and the region board. -/
def wakeTrace : List Row → List (Nat × Nat × Nat) → List Nat
  | _, [] => []
  | w, (r, f, v) :: rest =>
    let w' := edit w r f v
    [bit (wakes (pageReads openLabels) viewer false w w'),
      bit (wakes (pageReads openAccounts) viewer false w w'),
      bit (wakes (groupReads regions) viewer false w w')] ++ wakeTrace w' rest

def deltaCode : Delta → List Nat
  | .leave e => [0, e]
  | .enter at_ row => [1, at_, row.1]
  | .update e fields => [2, e, fields.length] ++ fields.map (·.1)

def frameCode : Frame → List Nat
  | .reset rows => [1, rows.length] ++ rows.map (·.1)
  | .delta ds => [2, ds.length] ++ ds.flatMap deltaCode
  | .quiet => [0]

/-- The first frame of a page, then each poll's after each edit. -/
def pageTrace (q : Query) (h : List Nat) : List Row → List (Nat × Nat × Nat) → List Nat
  | _, [] => []
  | w, (r, f, v) :: rest =>
    let w' := edit w r f v
    frameCode (poll q h false w w') ++ pageTrace q h w' rest

/-- The fold of bucket `b`: how many rows, and their sum. -/
def aggregate (s : Fold) (b : Int) : Nat × Int :=
  let vs := (List.range 16).filterMap (s.buckets b)
  (vs.length, vs.foldl (· + ·) 0)

def regionKeys : List Int := [0, 1, 2]

def bucketCode (s : Fold) (k : Int) : List Nat :=
  [k.toNat, (aggregate s k).1, (aggregate s k).2.toNat]

/-- `Reset` with every bucket holding a row, by key. -/
def resetCode (s : Fold) : List Nat :=
  let held := regionKeys.filter fun k => (aggregate s k).1 ≠ 0
  [1, held.length] ++ held.flatMap (bucketCode s)

/-- The buckets an evaluation touched whose fold changed, by key: `Quiet`
when none did. -/
def groupCode (last s : Fold) : List Nat :=
  let moved := regionKeys.filter fun k => k ∈ s.touched ∧ aggregate last k ≠ aggregate s k
  if moved = [] then [0]
  else [2, moved.length] ++ moved.flatMap fun k =>
    if (aggregate s k).1 = 0 then [0, k.toNat] else [1] ++ bucketCode s k

/-- Each poll's frame after each edit, then the buckets the last
evaluation touched. -/
def groupTrace (g : Grouping) (h : List Nat) : Fold → List Row → List (Nat × Nat × Nat) → List Nat
  | _, _, [] => []
  | s, w, (r, f, v) :: rest =>
    let w' := edit w r f v
    if wakes (groupReads g) h false w w' then
      let s' := advance g h h w w' s
      groupCode s s' ++ [s'.touched.length] ++ groupTrace g h s' w' rest
    else [0, s.touched.length] ++ groupTrace g h s w' rest

def wakeEdits : List Nat := [0, 0, 50, 0, 1, 1, 0, 2, 99, 0, 4, 1, 0, 5, 2, 0, 6, 1, 0, 7, 1]

def pageEdits : List Nat := [2, 2, 50, 3, 7, 9, 4, 6, 5, 1, 5, 0, 5, 0, 5, 8, 8, 40, 6, 4, 3, 1, 5, 2]

def groupEdits : List Nat := [0, 1, 2, 4, 2, 20, 2, 5, 2, 1, 0, 60, 3, 5, 0, 6, 5, 0, 5, 7, 3, 6, 5, 1]

/-- A first frame: `Reset` with every bucket, which the rebuild touched. -/
def groupStart (s : Fold) : List Nat :=
  resetCode s ++ [(regionKeys.filter fun k => (aggregate s k).1 ≠ 0).length]

def wakeVector : List Nat := [1, 1, 0, 0, 1, 1, 0, 1, 1, 0, 1, 0, 1, 1, 1, 0, 0, 0, 0, 0, 0]

theorem wake_vector_conforms : wakeTrace desk (triples wakeEdits) = wakeVector := by
  decide

def pageVector : List Nat :=
  [1, 8, 0, 1, 2, 3, 4, 5, 6, 7, 2, 1, 2, 2, 1, 2, 0, 0, 2, 1, 0, 1, 1, 7, 5, 0, 2, 3, 4, 6, 7,
    2, 1, 1, 7, 8, 2, 1, 2, 6, 1, 4, 2, 1, 1, 2, 1]

theorem page_vector_conforms :
    frameCode (.reset (page openAccounts viewer desk)) ++
      pageTrace openAccounts viewer desk (triples pageEdits) = pageVector := by
  decide

/-- Six open accounts alike in label, so the order ties on every one. -/
def tiedDesk : List Row := (List.range 6).map fun i => ⟨i, account 10 (i % 3) (i + 1), 0⟩

/-- Each page records its rows and whether another page follows. -/
def movePage (q : Query) (h : List Nat) (after : Option Position) (w : List Row) : List Nat :=
  let rows := pageAfter q h 3 after w
  rows.length :: rows.map (·.1) ++ [bit (cursorAfter q h 3 after w).isSome]

/-- After each edit record the live frame, the first three rows and the
next three after the cursor the first page handed out before the edit. -/
def moveTrace (q : Query) (h : List Nat) : List Row → List (Nat × Nat × Nat) → List Nat
  | _, [] => []
  | w, (r, f, v) :: rest =>
    let w' := edit w r f v
    frameCode (poll q h false w w') ++ movePage q h none w' ++
      movePage q h (cursorAfter q h 3 none w) w' ++ moveTrace q h w' rest

def moveEdits : List Nat :=
  [0, 9, 1, 1, 2, 50, 5, 9, 1, 4, 9, 1, 0, 2, 60, 0, 9, 0, 2, 0, 12, 2, 9, 1, 2, 0, 10, 3, 9, 1]

def moveVector : List Nat :=
  [0, 3, 0, 1, 2, 1, 3, 3, 4, 5, 0,
   2, 1, 2, 1, 1, 2, 3, 0, 1, 2, 1, 3, 3, 4, 5, 0,
   0, 3, 0, 1, 2, 1, 3, 3, 4, 5, 0,
   0, 3, 0, 1, 2, 1, 3, 3, 4, 5, 0,
   2, 1, 2, 0, 1, 2, 3, 0, 1, 2, 1, 3, 3, 4, 5, 0,
   0, 3, 0, 1, 2, 1, 3, 3, 4, 5, 0,
   1, 6, 0, 1, 3, 4, 5, 2, 3, 0, 1, 3, 1, 3, 3, 4, 5, 1,
   0, 3, 0, 1, 3, 1, 3, 4, 5, 2, 0,
   1, 6, 0, 1, 2, 3, 4, 5, 3, 0, 1, 2, 1, 2, 4, 5, 0,
   0, 3, 0, 1, 2, 1, 3, 3, 4, 5, 0]

theorem move_vector_conforms :
    moveTrace openAccounts viewer tiedDesk (triples moveEdits) = moveVector := by
  decide

def groupVector : List Nat :=
  [1, 3, 0, 3, 12, 1, 3, 15, 2, 2, 9, 3, 2, 2, 1, 0, 2, 11, 1, 2, 3, 10, 2, 2, 1, 1, 1, 3, 30, 1,
    0, 0, 0, 0, 2, 1, 1, 0, 1, 7, 1, 2, 1, 0, 0, 1, 0, 1, 2, 1, 1, 0, 1, 7, 1]

theorem group_vector_conforms :
    groupStart (rebuild regions viewer desk) ++
      groupTrace regions viewer (rebuild regions viewer desk) desk (triples groupEdits) =
        groupVector := by
  decide

/-! ## Equality routing before the footprint fence

Assumptions & Code-Path Map
* System guarantee: predicate_change_wakes. At one entity, losing a disclosed
  row, gaining one, or changing any of its read fields while it matches
  cannot be suppressed. predicate_batch_wakes lifts this to the union
  of candidates across any number of entity changes.
* At fixed authority, on an open scalar aspect, the code of
  a visible row is its stored Int. Equality is necessary for admission
  (crates/worth-query-host/src/query/matcher.rs, footprint and Matcher::admits).
  The payload represents all other disclosed reads, including order,
  filter and fold inputs. Absent and invisible rows both contribute none.
* crates/worth-home/src/live/range.rs, Live::matched: a region index
  touched query returns every registration for that value (assumed index law).
  Matches::route and probes read both immutable heads for each changed
  entity, guarded by Disclosure::row and Home::with_live_disclosures.
  Mutants drop either head or require the predicate field itself to change.
* Home::notify_live (crates/worth-home/src/live.rs) retains footprint judgment and
  the release fence (A3). The model compares the disclosed read tuple, at
  fixed authority. Uncertain reads and rewinds bypass suppression (mutant
  drops fallback). A4 handles posture independently. Hidden relation
  moves readopted by live_postures_moved preserve the reader's disclosed
  inputs (Home::sees_any in crates/worth-home/src/live/posture.rs, environment
  assumption).
* predicate_vector_conforms reaches insert, rank-only edit, move, delete,
  an unrelated code and a miss on an unindexed rank (fourth
  column). crates/worth-query-open/tests/suite/live_footprints/predicates.rs
  replays those observations.
* scope_move_disclosure covers the uncertain placement case: a directory
  move reaches the footprint even without a physical presence change
  (Matches::route, footprint::judged), and Home::observes
  in crates/worth-home/src/live/release.rs checks presence at each head's own scope.
  scope_vector_conforms reaches exit, entry, exit and a hidden move,
  replayed by crates/worth-query-open/tests/suite/live_footprints/placements.rs in
  both cluster layouts. Mutants confuse scopes, omit directory moves or disclose a
  hidden move. The visibility decision at each scope, tree representation, grouping
  changes into entities, callback scheduling and races are assumptions.
-/

abbrev Endpoint := Option (Int × List Slot)

def hit (key : Int) (side : Endpoint) : Bool :=
  side.any fun row => row.1 == key

def contribution (key : Int) (side : Endpoint) : Endpoint :=
  side.filter fun row => row.1 == key

def routed (key : Int) (fallback : Bool) (old new : Endpoint) : Bool :=
  (fallback || hit key old || hit key new) && old != new

theorem uncertainty_covers_edits (key : Int) (old new : Endpoint) (changed : old ≠ new) :
    routed key true old new = true := by
  simp [routed, changed]

theorem predicate_change_wakes (key : Int) (fallback : Bool) (old new : Endpoint)
    (changed : contribution key old ≠ contribution key new) :
    routed key fallback old new = true := by
  have ne : old ≠ new := fun eq => changed (congrArg (contribution key) eq)
  have miss (s : Endpoint) (h : hit key s = false) : contribution key s = none := by
    cases s <;> simp_all [hit, contribution]
  by_cases a : hit key old = true
  · simp [routed, ne, a]
  by_cases b : hit key new = true
  · simp [routed, ne, b]
  exact (changed ((miss old (by simpa using a)).trans
    (miss new (by simpa using b)).symm)).elim

theorem predicate_batch_wakes (key : Int) (fallback : Bool) (batch : List (Endpoint × Endpoint))
    (changed : ∃ pair ∈ batch, contribution key pair.1 ≠ contribution key pair.2) :
    batch.any (fun pair => routed key fallback pair.1 pair.2) = true := by
  obtain ⟨pair, mem, diff⟩ := changed
  exact List.any_eq_true.mpr ⟨pair, mem, predicate_change_wakes key fallback _ _ diff⟩

/- Assumptions & Code-Path Map
The full judge applies the rest of the query to disclosed images satisfying
the necessary predicate. A side records a hit and the optional projection
after those remaining conditions. This abstracts any region, including a
union of intervals or a partitioned box. Missing and hidden images are misses.
Matcher::admits and routing::choose bind the same operands at open and resync.
Selector::source rechecks openness on narrow; BranchRoutes::rekey preserves
it. probes checks each source before reading. Matches::route covers failed
decisions and stale groups. RegionIndex::touched tests both sides using
RowRegions::holds. Permission interrupts are independent of row dispatch.
The model abstracts tree traversal, codecs and authorization internals.
The Rust routingVector replays a birth, projection edit, key move and deletion
on both sides of the host boundary. The disclosure and undecidable tests
exercise the other cases. No assumption about selectivity is required. -/
structure Side where
  matchesRegion : Bool
  projection : Option Nat

def shownBy (eligible : Bool) (s : Side) : Option Nat :=
  if eligible && !s.matchesRegion then none else s.projection

def dispatches (eligible uncertain moved : Bool) (old new : Side) : Bool :=
  !eligible || uncertain || moved || old.matchesRegion || new.matchesRegion

def fullJudge (eligible uncertain moved : Bool) (old new : Side) : Bool :=
  uncertain || moved || shownBy eligible old != shownBy eligible new

theorem routed_covers_judged (eligible uncertain moved : Bool) (old new : Side)
    (wake : fullJudge eligible uncertain moved old new = true) :
    dispatches eligible uncertain moved old new = true := by
  cases eligible <;> cases uncertain <;> cases moved <;> simp_all [dispatches, fullJudge, shownBy]
  grind

def routingTrace : List Nat :=
  let side := fun (key : Nat) (row : Option (Nat × Nat)) =>
    Side.mk (row.any fun p => p.1 == key) (row.map Prod.snd)
  let a := some (1,3)
  let b := some (1,9)
  let c := some (2,9)
  [(none,a),(a,b),(b,c),(c,none)].flatMap fun pair =>
    [1,2,3].map fun key =>
      (dispatches true false false (side key pair.1) (side key pair.2)).toNat

def routingVector : List Nat := [1,0,0, 1,0,0, 1,1,0, 0,1,0]
theorem routing_vector_conforms : routingTrace = routingVector := by decide

def predicateTrace : List Nat :=
  let a : Endpoint := some (1, [.value 3])
  let b : Endpoint := some (1, [.value 9])
  let c : Endpoint := some (2, [.value 9])
  [(none, a), (a, b), (b, c), (c, none)].flatMap fun pair =>
    [1, 2, 3].map (fun k => (routed k false pair.1 pair.2).toNat) ++
    [let rank := fun (s : Endpoint) => s.map fun row =>
       (if row.2 == [.value 3] then (3 : Int) else 9, row.2)
     (routed 30 false (rank pair.1) (rank pair.2)).toNat]

def predicateVector : List Nat := [1,0,0,0, 1,0,0,0, 1,1,0,0, 0,1,0,0]

theorem predicate_vector_conforms : predicateTrace = predicateVector := by decide

/-- An existing entity changes disclosure scope. Its program presence
key may change too. Visibility is evaluated at the respective heads. -/
def scopeWake (visible : Nat → Bool) (src dst : Nat) (presenceChanged : Bool) : Bool :=
  (presenceChanged || src != dst) && (visible src || visible dst)

theorem scope_move_disclosure (visible : Nat → Bool) (src dst : Nat) (presenceChanged : Bool)
    (move : src ≠ dst) :
    scopeWake visible src dst presenceChanged = (visible src || visible dst) := by
  simp [scopeWake, move]

def scopeTrace (crossCluster : Bool) : List Nat :=
  let visible := fun n : Nat => n == 0 || n == 3
  let back := if crossCluster then 3 else 0
  [scopeWake visible 0 1 crossCluster, scopeWake visible 1 back crossCluster,
   scopeWake visible back 1 crossCluster, scopeWake visible 1 2 true].map Bool.toNat

def scopeVector : List Nat := [1,1,1,0]

theorem scope_vector_conforms :
    scopeTrace true = scopeVector ∧ scopeTrace false = scopeVector := by decide

/-! ## A watched row whose directory alone changes

A fixed cluster has no physical presence delta. Expand a directory
replacement into its two presence halves, then disclose each at its
own scope. Frame codes are quiet (0), enter (1) and leave (2). -/
def directoryWake (fp h : List Nat) (r : Row) (cluster oldCluster source destination : Nat)
    (reads : Nat → Bool) : Bool :=
  let judged := cluster != oldCluster || source != destination
  let visible := fun scope => if reads scope then [r] else []
  judged && (wakes fp h false (visible source) [] || wakes fp h false [] (visible destination))

theorem directory_visibility (fp h : List Nat) (r : Row) (c oldC src dst : Nat) (reads : Nat → Bool)
    (same : c = oldC) (changed : reads src ≠ reads dst) :
    directoryWake fp h r c oldC src dst reads = true := by
  have different : src ≠ dst := fun eq => changed (congrArg reads eq)
  cases left : reads src <;> cases k : reads dst <;>
    simp_all [directoryWake, wakes, seen]

theorem directory_twins (fp h : List Nat) (r : Row) (c src dst : Nat) (reads : Nat → Bool)
    (hidden : reads src = false) (still : reads dst = false) :
    directoryWake fp h r c c src dst reads = false := by
  simp [directoryWake, hidden, still, wakes, seen]

def directoryTrace : List Nat :=
  [0, 1, 2].flatMap fun scope =>
    let reads := fun s : Nat => s == scope
    let sent := directoryWake [] [] (Row.mk 1 [] 0) 0 0 0 1 reads
    let rows := fun s : Nat => if reads s then [Row.mk 1 [] 0] else []
    let changed := wakes [] [] false (rows 0) (rows 1)
    [sent.toNat, if sent && changed then (if reads 1 then 1 else 2) else 0]

def directoryVector : List Nat := [1, 2, 1, 1, 0, 0]

theorem directory_vector_conforms : directoryTrace = directoryVector := by decide

/-! ## Destination traversal

Assumptions & Code-Path Map
* registration_exact starts empty. A step is one accepted posting change
  under shared.live (crates/worth-home/src/live/registration.rs,
  BranchRoutes::replace). Open/share install, narrow/refold replace, drop retires.
  Repost and silent adoption apply one step per row sibling before unlocking. Failed
  validation, unchanged postings and failed posture reads leave postings
  alone. posted is the projection of the unrouted set and region trees
  at one destination, not another map. Mutants alias siblings and keep a
  stale posting. Destination order is watch then interest as in notify_live.
* dispatch_equivalent compares release inputs after footprint::judged
  (crates/worth-home/src/live/footprint.rs), including the distinction between
  skipping release and settling authority on an empty slice in Home::notify_live.
  Explicit ranges can carry no footprint or a narrowed one. Non-Open
  ranges enter the unrouted set. Disclosed probes project coverage to the
  source table. A stale posture covers the entire batch for that group.
  The two sides receive the same release decision, including failure.
  clockVector in crates/worth-home/tests/suite/live_and_naming.rs binds a
  failed wall clock, wake and poll lag.
* Live::matched, Matches::route, probes and with_live_disclosures supply
  the per-entity probes for one branch (crates/worth-home/src/live/range.rs). Table,
  reader including purpose, aspect and held digest partition the trees.
  Unsettled groups supply no stable digest. A missing key on a present
  row is uncertain, an absent row supplies no key. Lawful assumes exact
  RegionIndex::touched and tree iteration at the posted keys. fixture_lawful
  instantiates it from arbitrary registration histories. predicateVector,
  scopeVector (including downward returns) and dispatchVector exercise
  these premises in
  crates/worth-query-open/tests/suite/live_footprints/predicates.rs,
  crates/worth-query-open/tests/suite/live_footprints/placements.rs,
  crates/worth-query-open/tests/suite/live_footprints/sharing.rs.
* dispatch_steps charges the very schedule used to visit destinations.
  A read returns groups of actual node visits and their emitted IDs.
  Costs count abstract tree visits and posting/lookup operations, with
  per-position fan-out and a sort allowance, not internals of the trees,
  ordered maps or sort. The view expands grouped positions for accounting.
  No bound on disclosure, storage, allocation, scheduling, concurrency or
  posture changes. Mutants omit empty visits, uncertainty or an old key,
  ignore the digest, retain duplicate entities or scan all registrations.
-/
namespace Dispatch


abbrev Destination := UInt64 × UInt64

theorem destination_bound (d : Destination) :
    d.1.toNat < 2^64 ∧ d.2.toNat < 2^64 := ⟨d.1.toNat_lt, d.2.toNat_lt⟩

inductive Posting where
  | unrouted (branch : Nat)
  | row (branch table reader aspect held : Nat) (lo hi : Int)
  deriving DecidableEq

def explicitRange (isOpen : Bool) (branch table reader aspect held : Nat) (lo hi : Int) :=
  if isOpen then Posting.row branch table reader aspect held lo hi else .unrouted branch

structure Registry where
  current : Destination → Option Posting
  posted : Destination → List Posting

def Exact (r : Registry) : Prop := ∀ d, r.posted d = (r.current d).toList

abbrev Edit := Destination × Option Posting

def empty : Registry := ⟨fun _ => none, fun _ => []⟩

def replace (r : Registry) (edit : Edit) : Registry :=
  let (d, next) := edit
  let old := r.current d
  if old = next then r else
  let installed := next.toList ++ r.posted d
  let kept := old.elim installed (fun p => installed.erase p)
  ⟨fun x => if x = d then next else r.current x,
   fun x => if x = (d.1, d.2) then kept else r.posted x⟩

theorem preserves (r : Registry) (e : Edit) (h : Exact r) : Exact (replace r e) := by
  obtain ⟨d, next⟩ := e
  intro x
  by_cases here : x = d
  · subst x
    cases old : r.current d <;> cases next <;> simp [replace, old, h d]
    rename_i p q
    by_cases eq : p = q
    · simp [eq, h d, old]
    · simp [eq, Ne.symm eq]
  · simp [replace]
    split <;> simp [here, h x]

def registered (edits : List Edit) : Registry := edits.foldl replace empty

theorem registration_exact (edits : List Edit) : Exact (registered edits) := by
  suffices ∀ (es : List Edit) (r : Registry), Exact r → Exact (es.foldl replace r) from
    this edits empty (fun _ => rfl)
  intro es
  induction es with
  | nil => exact fun _ h => h
  | cons e es ih => exact fun r h => ih (replace r e) (preserves r e h)

structure Probe where
  stable : Option Nat
  uncertain : Bool
  old : Option Int
  new : Option Int

structure Position where
  table : Nat
  entity : Nat
  field : Nat
  presence : Bool
  moved : Bool
  read : Nat → Nat → Probe

def inside (lo hi : Int) (value : Option Int) :=
  value.any fun v => lo <= v && v <= hi

-- Both sides come from the reader's disclosed image of this entity.
def exhaustive (x : Position) : Posting → Bool
  | .unrouted _ => true
  | .row _ t r a held lo hi =>
    let p := x.read r a
    t == x.table &&
      (p.stable != some held || p.uncertain || inside lo hi p.old || inside lo hi p.new)

def Posting.branch : Posting → Nat
  | .unrouted b | .row b .. => b

def seed (b : Nat) : Posting → Bool
  | .unrouted branch => branch == b
  | .row .. => false

-- Inverse reads return groups of visited nodes, each carrying the IDs
-- emitted there. Empty nodes count. This interface abstracts tree descent,
-- never an enumeration of all current watches to discover a match.
abbrev Groups := List (List (List Destination))
abbrev Lookup := (Posting → Bool) → Groups

def Lawful (r : Registry) (index : Lookup) : Prop :=
  ∀ test d, d ∈ (index test).flatten.flatten ↔ (r.posted d).any test = true

-- Keep old and new stabs separate, including duplicate hits. A membership
-- expansion for uncertain positions is charged on the first side. We
-- account per position, so sharing a list across a group only saves work.
def probe (b : Nat) (x : Position) (after : Bool) (p : Posting) : Bool :=
  p.branch == b && match p with
  | .unrouted _ => false
  | .row _ t r a held lo hi =>
    let v := x.read r a
    t == x.table &&
      (if v.stable == some held then
        (if v.uncertain then !after else inside lo hi (if after then v.new else v.old))
       else !after)

def selected (x : Position) (p : Posting) : Bool :=
  seed p.branch p || probe p.branch x false p || probe p.branch x true p

theorem selection (x : Position) (p : Posting) : selected x p = exhaustive x p := by
  cases p with
  | unrouted => simp [selected, seed, Posting.branch, exhaustive]
  | row b t r a held lo hi =>
    by_cases same : (x.read r a).stable = some held <;>
      cases uncertain : (x.read r a).uncertain <;>
      simp [selected, seed, probe, exhaustive, same, uncertain] <;> grind

def searches (index : Lookup) (b : Nat) (xs : List Position) : Groups :=
  index (seed b) ++ xs.flatMap fun x => index (probe b x false) ++ index (probe b x true)

-- Only membership and cardinality matter here. The callback vector
-- enumerates these keys in the watch/interest map's lexicographic order.
def keys (ids : List Destination) := ids.eraseDups

inductive Action where
  | group
  | node
  | post (d : Destination)
  | visit (d : Destination)

def traverse (gs : Groups) : List Action :=
  gs.flatMap fun g => .group :: g.flatMap fun node => .node :: node.map Action.post

def schedule (index : Lookup) (b : Nat) (xs : List Position) : List Action :=
  traverse (searches index b xs) ++ (keys (searches index b xs).flatten.flatten).map Action.visit

def Action.destination : Action → Option Destination
  | .visit d => some d
  | _ => none

def destinations (index : Lookup) (b : Nat) (xs : List Position) :=
  (schedule index b xs).filterMap Action.destination

theorem visits_only (index : Lookup) (b : Nat) (xs : List Position) :
    destinations index b xs = keys (searches index b xs).flatten.flatten := by
  have silent (gs : Groups) : (traverse gs).filterMap Action.destination = [] := by
    simp [traverse, List.filterMap_flatMap, Action.destination]
    grind
  simp [destinations, schedule, silent, List.filterMap_map, Function.comp_def, Action.destination]

theorem enumerated (es : List Edit) (index : Lookup) (h : Lawful (registered es) index)
    (b : Nat) (xs : List Position) (d : Destination) :
    d ∈ destinations index b xs ↔
    ((registered es).current d).any (fun p => seed b p ||
      xs.any fun x => probe b x false p || probe b x true p) = true := by
  have find (test : Posting → Bool) :
      d ∈ (index test).flatten.flatten ↔ ((registered es).current d).any test = true := by
    rw [h, registration_exact es d]
    cases (registered es).current d <;> simp
  rw [visits_only]
  unfold keys searches
  rw [List.mem_eraseDups]
  rw [List.flatten_append, List.flatten_append, List.mem_append, find]
  have more : d ∈ (xs.flatMap fun x => index (probe b x false) ++
      index (probe b x true)).flatten.flatten ↔
      ∃ x ∈ xs, d ∈ (index (probe b x false)).flatten.flatten ∨
        d ∈ (index (probe b x true)).flatten.flatten := by
    simp only [List.mem_flatten, List.mem_flatMap, List.mem_append]
    grind
  rw [more]
  simp only [find]
  cases (registered es).current d <;> simp [List.any_eq_true]

-- The footprint owns table presence and expands every aspect of a birth
-- or removal. A directory move can be judged without any program change.
structure Footprint where
  tables : List Nat
  fields : List (Nat × Nat)

def judged (fp : Footprint) (xs : List Position) :=
  let born := (xs.filter fun x => x.presence && fp.tables.contains x.table).map
    fun x => (x.table, x.entity)
  xs.filter fun x => fp.tables.contains x.table &&
    (x.moved || x.presence || fp.fields.contains (x.table, x.field) ||
      born.contains (x.table, x.entity))

-- None skips disclosure. Some [] still settles authority and can lag.
def release (fp : Option Footprint) (visit : Option (List Position)) :=
  visit.bind fun xs => match fp with
  | none => some xs
  | some f => let ys := judged f xs; if ys.isEmpty then none else some ys

-- An unstable group gets full coverage once its table was touched.
def stale (p : Posting) (x : Position) : Bool :=
  match p with
  | .unrouted _ => false
  | .row _ t r a held .. => t == x.table && (x.read r a).stable != some held

def union (index : Lookup) (b : Nat) (xs : List Position) (d : Destination) (p : Posting) :=
  if d ∈ destinations index b xs then
    some (if xs.any (stale p) then xs else xs.filter fun x => selected x p)
  else none

def scan (b : Nat) (xs : List Position) (p : Posting) :=
  if p.branch != b then none else
  match p with
  | .unrouted _ => some xs
  | .row .. =>
    if xs.any (exhaustive · p) then
      some (if xs.any (stale p) then xs else xs.filter (exhaustive · p))
    else none

theorem dispatch_equivalent (es : List Edit) (index : Lookup) (h : Lawful (registered es) index)
    (b : Nat) (xs : List Position) (d : Destination) (p : Posting)
    (current : (registered es).current d = some p) (fp : Option Footprint) :
    release fp (union index b xs d p) = release fp (scan b xs p) := by
  unfold union scan
  simp only [enumerated es index h, current, Option.any_some, selection]
  by_cases branch : p.branch = b
  · subst b
    cases p with
    | unrouted =>
      have all : xs.filter (fun _ => true) = xs := List.filter_eq_self.mpr (by simp)
      simp [seed, Posting.branch, exhaustive, all]
    | row br t r a held lo hi =>
      have hit (x : Position) := selection x (.row br t r a held lo hi)
      simp only [selected, seed, Bool.false_or] at hit
      simp only [seed, Bool.false_or, hit, bne_self_eq_false, Bool.false_eq_true, ↓reduceIte]
  · have no : seed b p = false := by cases p <;> simp_all [seed, Posting.branch]
    simp [no, probe, branch]

-- One-node inverse reads for the executable vectors. Only this fixture
-- materializes the postings to stand in for the trees.
def fixture (es : List Edit) : Lookup := fun test =>
  [[(es.map Prod.fst).eraseDups.filter fun d => ((registered es).posted d).any test]]

theorem fixture_lawful (es : List Edit) : Lawful (registered es) (fixture es) := by
  intro test d
  simp only [fixture, List.flatten_cons, List.flatten_nil, List.append_nil,
    List.mem_filter, List.mem_eraseDups, and_iff_right_iff_imp]
  intro hit
  apply Classical.byContradiction
  intro missing
  have untouched (rs : List Edit) (r : Registry) (no : d ∉ rs.map Prod.fst) :
      (rs.foldl replace r).current d = r.current d := by
    induction rs generalizing r with
    | nil => rfl
    | cons e rs ih =>
      simp only [List.map_cons, List.mem_cons, not_or] at no
      rw [List.foldl_cons, ih _ no.2]
      simp [replace]
      split <;> simp [no.1]
  rw [registration_exact es d, registered, untouched es empty missing] at hit
  contradiction

def one : Posting := .row 0 0 0 0 1 1 1
def two : Posting := .row 0 0 0 0 1 2 2
def listeners : List Edit :=
  [((0,0), some one), ((1,1), some two), ((0,2), some two),
   ((0,3), some (.row 0 0 0 0 1 30 30)), ((0,2), some two)]
def sample (old new : Int) : Position :=
  ⟨0,0,1,false,false,fun _ _ => ⟨some 1,false,some old,some new⟩⟩
def callbacks (es : List Edit) (x : Position) : List Nat :=
  [(0,0),(0,2),(0,3),(1,1)].filterMap fun d => do
    let p ← (registered es).current d
    let _ ← release (some ⟨[0],[(0,1)]⟩) (union (fixture es) 0 [x] d p)
    return d.2.toNat
def dispatchTrace :=
  callbacks listeners (sample 1 1) ++ callbacks listeners (sample 1 2) ++
  callbacks (listeners ++ [((0,0), none)]) (sample 2 2)
def dispatchVector : List Nat := [0,0,2,1,2,1]
theorem dispatch_vector_conforms : dispatchTrace = dispatchVector := by decide

-- A failed clock supplies no stable posture or disclosed key. Each
-- failed poll adds one lag to both siblings, draining the opener first.
def clockTrace : List Nat :=
  let p := explicitRange true 0 0 0 1 1 10 20
  let es := [((0,0), some p), ((0,1), some p)]
  let label := { sample 1 1 with read := fun _ _ => ⟨none,true,none,none⟩ }
  let birth := { label with presence := true, field := 0 }
  let failed := fun d fp => (release fp (union (fixture es) 0 [birth,label] d p)).isSome.toNat
  let broad := failed (0,0) none
  let narrow := failed (0,1) (some ⟨[0],[(0,1)]⟩)
  [broad, narrow, broad + 1, narrow + 2]

theorem range_release_cases :
    let miss := sample 1 1
    let hidden := explicitRange false 0 0 0 1 1 10 20
    let visible := explicitRange true 0 0 0 1 1 10 20
    (scan 0 [miss] hidden).isSome ∧
    (scan 0 [miss] visible).isNone ∧
    (scan 0 [{ sample 15 15 with table := 1 }] visible).isNone ∧
    (release (some ⟨[0],[]⟩) (scan 0 [miss] hidden)).isNone := by decide

def clockVector : List Nat := [1,1,2,3]
theorem clock_vector_conforms : clockTrace = clockVector := by decide

-- Charge each group, entered node and inverse callback before union.
-- Each destination lookup pays for watch and interest. The caller
-- supplies the comparison ceiling m per map operation. For a covered
-- position at most two head hits enter the sort. Charge that fan-out
-- even when the fallback list is already ordered and shared.
def sorting (r : Registry) (xs : List Position) (d : Destination) : Nat :=
  let n := 2 * (xs.filter fun x => (r.posted d).any (selected x)).length
  n * (1 + n.log2)

def charge (r : Registry) (xs : List Position) (m : Nat) : Action → Nat
  | .group | .node => 1
  | .post _ => m + 1
  | .visit d => 2 * m + 1 + sorting r xs d

def steps (r : Registry) (xs : List Position) (m : Nat) (actions : List Action) :=
  (actions.map (charge r xs m)).sum

theorem traversal_cost (r : Registry) (xs : List Position) (m : Nat) (gs : Groups) :
    steps r xs m (traverse gs) =
      gs.length + gs.flatten.length + gs.flatten.flatten.length * (m + 1) := by
  have nodes (g : List (List Destination)) :
      steps r xs m (g.flatMap fun node => .node :: node.map Action.post) =
        g.length + g.flatten.length * (m + 1) := by
    induction g with
    | nil => simp [steps]
    | cons node g ih =>
      have posted : steps r xs m (node.map Action.post) = node.length * (m + 1) := by
        induction node with
        | nil => simp [steps]
        | cons d ds rest => simp only [steps, List.map_cons, List.sum_cons,
            List.length_cons, Nat.add_mul, Nat.one_mul] at rest ⊢; rw [rest]; simp [charge, Nat.add_comm]
      simp only [steps, List.flatMap_cons, List.map_append, List.sum_append, List.map_cons,
        List.sum_cons, List.length_cons, List.flatten_cons, List.length_append, Nat.add_mul]
        at ih posted ⊢
      rw [posted, ih, charge]
      omega
  induction gs with
  | nil => simp [steps, traverse]
  | cons g gs ih =>
    simp only [steps, traverse, List.flatMap_cons, List.map_append, List.sum_append,
      List.map_cons, List.sum_cons, List.length_cons, List.flatten_cons, List.flatten_append,
      List.length_append, Nat.add_mul] at ih ⊢
    have ng := nodes g
    unfold steps at ng
    rw [ng, ih, charge]
    omega

theorem dispatch_steps (es : List Edit) (index : Lookup) (h : Lawful (registered es) index)
    (b : Nat) (xs : List Position) (m : Nat) :
    let gs := searches index b xs
    let ds := keys gs.flatten.flatten
    (∀ d ∈ destinations index b xs, ((registered es).current d).isSome = true) ∧
    steps (registered es) xs m (schedule index b xs) ≤
      gs.length + gs.flatten.length + gs.flatten.flatten.length * (m + 1) +
      ds.length * (2 * m + 1) + (ds.map (sorting (registered es) xs)).sum := by
  dsimp only
  constructor
  · intro d visit
    rw [enumerated es index h] at visit
    cases now : (registered es).current d <;> simp [now] at visit ⊢
  have visits (ds : List Destination) :
      steps (registered es) xs m (ds.map Action.visit) =
        ds.length * (2 * m + 1) + (ds.map (sorting (registered es) xs)).sum := by
    induction ds with
    | nil => simp [steps]
    | cons d ds ih =>
      simp only [steps, List.map_cons, List.sum_cons, List.length_cons, Nat.add_mul,
        Nat.one_mul] at ih ⊢
      rw [ih, charge]
      omega
  have walk := traversal_cost (registered es) xs m (searches index b xs)
  have deliver := visits (keys (searches index b xs).flatten.flatten)
  simp only [schedule, steps, List.map_append, List.sum_append] at walk deliver ⊢
  rw [walk, deliver]
  omega

end Dispatch

/-! ## What a live handle is owed

Draining a subscription forgets what it held, so a poll that fails after the
drain would lose the change. `LiveCursor` (crates/worth-query-host/src/live/cursor.rs)
answers two questions instead: what no poll reported before (`fresh`, which
pacing hears once), and every disclosed movement not yet delivered (`owed`).
A poll is what following the session onto another branch drained, what the
subscription then held, and how the poll ended. -/

namespace Delivery

/-- `cursor::Moved`. `readopted` is a posture taken over through nothing the
reader observes. -/
structure Moved where
  commits : Nat := 0
  lagged : Nat := 0
  left : Option Nat := none
  readopted : Option Nat := none
  deriving DecidableEq

def Moved.posture (m : Moved) : Bool := m.lagged > 0 || m.left.isSome

def Moved.any (m : Moved) : Bool := m.commits > 0 || m.posture

/-- `Moved::then`. -/
def Moved.andThen (m later : Moved) : Moved :=
  { commits := m.commits + later.commits
    lagged := m.lagged + later.lagged
    left := m.left.or later.left
    readopted := later.readopted.or m.readopted }

/-- `Moved::disclosed`: a hidden readoption is never owed. -/
def Moved.disclosed (m : Moved) : Moved := { m with readopted := none }

structure Cursor where
  unreported : Moved := {}
  owed : Moved := {}
  deriving DecidableEq

structure Wake where
  fresh : Moved
  owed : Moved
  deriving DecidableEq

/-- How a poll ended: refused before the subscription was drained, failed in
a read after it, held back by its pace, or told (a frame, or an evaluation
that found the answer unchanged). -/
inductive Ending where
  | refused
  | failed
  | held
  | told
  deriving DecidableEq

/-- The end of `LiveCursor::follow`: a switch is recorded as it is drained. -/
def Cursor.follow (c : Cursor) (switched : Option Moved) : Cursor :=
  match switched with
  | none => c
  | some m => { c with unreported := c.unreported.andThen m }

/-- The end of `LiveCursor::poll`. -/
def Cursor.report (c : Cursor) (drained : Moved) : Cursor × Wake :=
  let fresh := c.unreported.andThen drained
  let owed := c.owed.andThen fresh.disclosed
  (⟨{}, owed⟩, ⟨fresh, owed⟩)

/-- `LiveCursor::delivered`, as the three readers call it. -/
def Cursor.settle (c : Cursor) : Ending → Cursor
  | .told => { c with owed := {} }
  | .held => c
  | .failed => c
  | .refused => c

structure Poll where
  switched : Option Moved := none
  drained : Moved := {}
  ending : Ending

def Cursor.poll (c : Cursor) (p : Poll) : Cursor × Option Wake :=
  let followed := c.follow p.switched
  match p.ending with
  | .refused => (followed, none)
  | ending =>
    let (reported, wake) := followed.report p.drained
    (reported.settle ending, some wake)

def Cursor.run (c : Cursor) (ps : List Poll) : Cursor := ps.foldl (fun c p => (c.poll p).1) c

/-- `LivePage::drive`: the paced change's generation moves on fresh movement. -/
def pace (generation : Nat) (w : Wake) : Nat :=
  if w.fresh.any then generation + 1 else generation

/-- What a reader delivers for what it owes (`Changes::tell`), where `alike`
says a diff from the last delivered commit can tell it. -/
inductive Told where
  | quiet
  | delta
  | reset (missed : Nat)
  deriving DecidableEq

def tell (alike : Bool) (owed : Moved) : Told :=
  if owed.lagged > 0 then .reset owed.lagged
  else if !owed.any then .quiet
  else if alike then .delta
  else .reset owed.commits

/-! What a poll took out of the subscriptions, counted without the cursor. -/

def Poll.drains (p : Poll) (part : Moved → Nat) : Nat :=
  (p.switched.map part).getD 0 + if p.ending = .refused then 0 else part p.drained

def Poll.leaves (p : Poll) : Bool :=
  (p.switched.map (·.left.isSome)).getD false ||
    if p.ending = .refused then false else p.drained.left.isSome

theorem poll_reports (c : Cursor) (p : Poll) (reached : p.ending ≠ .refused) :
    (c.poll p).2 = some ((c.follow p.switched).report p.drained).2 ∧
      (c.poll p).1 = ((c.follow p.switched).report p.drained).1.settle p.ending := by
  unfold Cursor.poll
  cases ending : p.ending <;> simp_all

/-- What a cursor holds of a movement no frame told. -/
def Cursor.holds (c : Cursor) (part : Moved → Nat) : Nat := part c.owed + part c.unreported

theorem untold_poll_holds (c : Cursor) (p : Poll) (untold : p.ending ≠ .told) :
    (c.poll p).1.holds (·.commits) = c.holds (·.commits) + p.drains (·.commits) ∧
    (c.poll p).1.holds (·.lagged) = c.holds (·.lagged) + p.drains (·.lagged) ∧
    ((c.poll p).1.owed.left.isSome || (c.poll p).1.unreported.left.isSome) =
      (c.owed.left.isSome || c.unreported.left.isSome || p.leaves) := by
  obtain ⟨switched, drained, ending⟩ := p
  refine ⟨?_, ?_, ?_⟩
  · cases switched <;> cases ending <;>
      simp_all [Cursor.poll, Cursor.follow, Cursor.report, Cursor.settle, Cursor.holds,
        Moved.andThen, Moved.disclosed, Poll.drains] <;> omega
  · cases switched <;> cases ending <;>
      simp_all [Cursor.poll, Cursor.follow, Cursor.report, Cursor.settle, Cursor.holds,
        Moved.andThen, Moved.disclosed, Poll.drains] <;> omega
  · cases switched <;> cases ending <;>
      simp_all [Cursor.poll, Cursor.follow, Cursor.report, Cursor.settle,
        Moved.andThen, Moved.disclosed, Poll.leaves, Bool.or_assoc]

theorem untold_run_holds (ps : List Poll) : ∀ (c : Cursor), (∀ q ∈ ps, q.ending ≠ .told) →
    (c.run ps).holds (·.commits) = c.holds (·.commits) + (ps.map (·.drains (·.commits))).sum ∧
    (c.run ps).holds (·.lagged) = c.holds (·.lagged) + (ps.map (·.drains (·.lagged))).sum ∧
    ((c.run ps).owed.left.isSome || (c.run ps).unreported.left.isSome) =
      (c.owed.left.isSome || c.unreported.left.isSome || ps.any Poll.leaves) := by
  induction ps with
  | nil => intro c _; simp [Cursor.run]
  | cons p ps ih =>
    intro c untold
    have head := untold_poll_holds c p (untold p (by simp))
    have rest := ih (c.poll p).1 (fun q mem => untold q (by simp [mem]))
    simp only [Cursor.run, List.foldl_cons, List.map_cons, List.sum_cons, List.any_cons] at rest ⊢
    refine ⟨?_, ?_, ?_⟩
    · rw [rest.1, head.1]; omega
    · rw [rest.2.1, head.2.1]; omega
    · rw [rest.2.2, head.2.2, Bool.or_assoc]

/-- However many polls in a row told nothing, the next one to report owes
every commit, every lag and the switch they drained, and tells them as one
poll that drained them all would have. -/
theorem failed_poll_keeps_debt (c : Cursor) (ps : List Poll) (p : Poll)
    (untold : ∀ q ∈ ps, q.ending ≠ .told) (reached : p.ending ≠ .refused) :
    ∃ w, ((c.run ps).poll p).2 = some w ∧
      w.owed.commits = c.holds (·.commits) + ((ps ++ [p]).map (·.drains (·.commits))).sum ∧
      w.owed.lagged = c.holds (·.lagged) + ((ps ++ [p]).map (·.drains (·.lagged))).sum ∧
      w.owed.left.isSome =
        (c.owed.left.isSome || c.unreported.left.isSome || (ps ++ [p]).any Poll.leaves) := by
  have before := untold_run_holds ps c untold
  refine ⟨_, (poll_reports (c.run ps) p reached).1, ?_⟩
  obtain ⟨switched, drained, ending⟩ := p
  simp only [Cursor.holds] at before ⊢
  simp only [List.map_append, List.sum_append, List.any_append, List.map_cons, List.map_nil,
    List.sum_cons, List.sum_nil, List.any_cons, List.any_nil, Bool.or_false]
  obtain ⟨commits, lagged, left⟩ := before
  refine ⟨?_, ?_, ?_⟩
  · rw [← Nat.add_assoc, ← commits]
    cases switched <;>
      simp_all [Cursor.follow, Cursor.report, Moved.andThen, Moved.disclosed, Poll.drains] <;> omega
  · rw [← Nat.add_assoc, ← lagged]
    cases switched <;>
      simp_all [Cursor.follow, Cursor.report, Moved.andThen, Moved.disclosed, Poll.drains] <;> omega
  · rw [← Bool.or_assoc, ← left]
    clear left commits lagged untold
    cases switched <;>
      simp_all [Cursor.follow, Cursor.report, Moved.andThen, Moved.disclosed, Poll.leaves,
        Bool.or_assoc]

/-- A reader owns its last delivered answer separately from the cursor. The
candidate may be an internal representation that fails conversion to a frame. -/
structure Reader (α : Type) where
  last : α
  cursor : Cursor := {}

def Reader.step {α : Type} (r : Reader α) (p : Poll) (candidate : α) : Reader α × Option Wake :=
  let (next, wake) := r.cursor.poll p
  let last := match p.ending with
    | .told => candidate
    | .failed => r.last
    | .held | .refused => r.last
  (⟨last, next⟩, wake)

def Reader.run {α : Type} (r : Reader α) (xs : List (Poll × α)) : Reader α :=
  xs.foldl (fun s x => (s.step x.1 x.2).1) r

/-- Every unsuccessful prefix preserves the baseline. The first successful
poll reports the entire accumulated debt and installs the new baseline with
neither reported nor unreported movement outstanding. -/
theorem delivery_is_atomic (α : Type) (r : Reader α) (xs : List (Poll × α))
    (p : Poll) (answer : α) (waiting : ∀ x ∈ xs, x.1.ending ≠ .told)
    (success : p.ending = .told) :
    let ps := xs.map Prod.fst
    let prior := r.run xs
    let result := prior.step p answer
    prior.last = r.last ∧ prior.cursor = r.cursor.run ps ∧
    result.1 = ⟨answer, {}⟩ ∧ ∃ w, result.2 = some w ∧
      w.owed.commits = r.cursor.holds (·.commits) + ((ps ++ [p]).map (·.drains (·.commits))).sum ∧
      w.owed.lagged = r.cursor.holds (·.lagged) + ((ps ++ [p]).map (·.drains (·.lagged))).sum ∧
      w.owed.left.isSome =
        (r.cursor.owed.left.isSome || r.cursor.unreported.left.isSome || (ps ++ [p]).any Poll.leaves) := by
  have kept : r.run xs = ⟨r.last, r.cursor.run (xs.map Prod.fst)⟩ := by
    induction xs generalizing r with
    | nil => rfl
    | cons x xs ih =>
      have head := waiting x (by simp)
      have rest := ih (r.step x.1 x.2).1 (fun y mem => waiting y (by simp [mem]))
      simp only [Reader.run, Cursor.run, List.foldl_cons, List.map_cons] at rest ⊢
      rw [rest]
      cases e : x.1.ending <;> simp_all [Reader.step]
  have untold : ∀ q ∈ xs.map Prod.fst, q.ending ≠ .told := by
    intro q mem
    obtain ⟨x, hx, rfl⟩ := List.mem_map.mp mem
    exact waiting x hx
  dsimp only
  rw [kept]
  refine ⟨rfl, rfl, ?_, failed_poll_keeps_debt _ _ _ untold (by simp [success])⟩
  simp [Reader.step, Cursor.poll, success, Cursor.report, Cursor.settle]

/-- A poll that finds nothing new to drain. -/
def Poll.Silent (p : Poll) : Prop := p.switched = none ∧ p.drained.any = false

theorem silent_fields {m : Moved} (silent : m.any = false) :
    m.commits = 0 ∧ m.lagged = 0 ∧ m.left = none := by
  obtain ⟨commits, lagged, left, readopted⟩ := m
  cases left <;> simp_all [Moved.any, Moved.posture]

/-- The next poll gives the frame the failed one would have, and the poll
after it gives none: no failure turns a delta into a reset, and nothing
delivered is told again. -/
theorem debt_repaid_once (alike : Bool) (p q r : Poll) (failed : p.ending = .failed)
    (told : q.ending = .told) (after : r.ending ≠ .refused) (silent : q.Silent ∧ r.Silent) :
    let first := Cursor.poll {} p
    let second := first.1.poll q
    second.2.map (tell alike ·.owed) = first.2.map (tell alike ·.owed) ∧
      (second.1.poll r).2.map (tell alike ·.owed) = some .quiet := by
  obtain ⟨switched, drained, ending⟩ := p
  obtain ⟨qs, qd, qe⟩ := q
  obtain ⟨rs, rd, re⟩ := r
  obtain ⟨⟨hq, hqd⟩, ⟨hr, hrd⟩⟩ := silent
  have fq := silent_fields hqd
  have fr := silent_fields hrd
  simp only at failed told after hq hr fq fr
  subst failed told hq hr
  cases re <;> cases switched <;>
    simp_all [Cursor.poll, Cursor.follow, Cursor.report, Cursor.settle, Moved.andThen,
      Moved.disclosed, tell, Moved.any, Moved.posture]

/-- The wakes a run of polls reported. -/
def reports : Cursor → List Poll → List Wake
  | _, [] => []
  | c, p :: ps => (c.poll p).2.toList ++ reports (c.poll p).1 ps

def paced (c : Cursor) (generation : Nat) (ps : List Poll) : Nat :=
  (reports c ps).foldl pace generation

theorem poll_conserves (c : Cursor) (p : Poll) :
    ((c.poll p).2.toList.map (·.fresh.commits)).sum + (c.poll p).1.unreported.commits =
      c.unreported.commits + p.drains (·.commits) ∧
    ((c.poll p).2.toList.map (·.fresh.lagged)).sum + (c.poll p).1.unreported.lagged =
      c.unreported.lagged + p.drains (·.lagged) := by
  obtain ⟨switched, drained, ending⟩ := p
  cases switched <;> cases ending <;>
    simp [Cursor.poll, Cursor.follow, Cursor.report, Cursor.settle, Moved.andThen,
      Poll.drains] <;> omega

theorem silent_polls_hold_still (ps : List Poll) : ∀ (c : Cursor) (g : Nat),
    c.unreported.any = false → (∀ q ∈ ps, q.Silent) → paced c g ps = g := by
  induction ps with
  | nil => intros; rfl
  | cons p ps ih =>
    intro c g clean silent
    have ⟨still_there, quiet⟩ := silent p (by simp)
    have held := silent_fields clean
    have drained := silent_fields quiet
    have still : (c.poll p).2.toList.foldl pace g = g ∧ (c.poll p).1.unreported.any = false := by
      obtain ⟨switched, moved, ending⟩ := p
      simp only at still_there drained
      subst still_there
      cases ending <;>
        simp_all [Cursor.poll, Cursor.follow, Cursor.report, Cursor.settle, pace, Moved.andThen,
          Moved.any, Moved.posture]
    simp only [paced, reports, List.foldl_append]
    rw [still.1]
    exact ih _ g still.2 (fun q mem => silent q (by simp [mem]))

/-- Every commit and lag drained is reported as fresh exactly once, whatever
each poll came to; and once a poll reported, no number of polls that drain
nothing moves the generation again, however long the change is held. -/
theorem fresh_reported_once :
    (∀ (ps : List Poll) (c : Cursor),
      ((reports c ps).map (·.fresh.commits)).sum + (c.run ps).unreported.commits =
        c.unreported.commits + (ps.map (·.drains (·.commits))).sum ∧
      ((reports c ps).map (·.fresh.lagged)).sum + (c.run ps).unreported.lagged =
        c.unreported.lagged + (ps.map (·.drains (·.lagged))).sum) ∧
    (∀ (c : Cursor) (g : Nat) (p : Poll) (ps : List Poll), p.ending ≠ .refused →
      (∀ q ∈ ps, q.Silent) → paced c g (p :: ps) = paced c g [p]) := by
  constructor
  · intro ps
    induction ps with
    | nil => intro c; simp [reports, Cursor.run]
    | cons p ps ih =>
      intro c
      have head := poll_conserves c p
      have rest := ih (c.poll p).1
      simp only [reports, Cursor.run, List.foldl_cons, List.map_append, List.sum_append,
        List.map_cons, List.sum_cons] at head rest ⊢
      omega
  · intro c g p ps reached silent
    simp only [paced, reports, List.append_nil, List.foldl_append]
    apply silent_polls_hold_still ps _ _ _ silent
    obtain ⟨switched, moved, ending⟩ := p
    cases ending <;>
      simp_all [Cursor.poll, Cursor.report, Cursor.settle, Moved.any, Moved.posture]

/-- Two movements the reader cannot tell apart: they differ at most in a
posture taken over through nothing it observes. -/
def Moved.Alike (m m' : Moved) : Prop :=
  m.commits = m'.commits ∧ m.lagged = m'.lagged ∧ m.left = m'.left

def SwitchedAlike : Option Moved → Option Moved → Prop
  | none, none => True
  | some m, some m' => m.Alike m'
  | _, _ => False

/-- The same polls of two homes that differ only in what is hidden. -/
def Twins : List Poll → List Poll → Prop
  | [], [] => True
  | p :: ps, p' :: ps' => p.ending = p'.ending ∧ SwitchedAlike p.switched p'.switched ∧
      p.drained.Alike p'.drained ∧ Twins ps ps'
  | _, _ => False

/-- All a reader is told of one poll: its frame, whether the change's
generation moved, and whether it was evaluated at once. -/
def shown (alike : Bool) (w : Wake) : Told × Nat × Bool :=
  (tell alike w.owed, pace 0 w, w.fresh.posture)

def told (alike : Bool) : Cursor → List Poll → List (Option (Told × Nat × Bool))
  | _, [] => []
  | c, p :: ps => (c.poll p).2.map (shown alike) :: told alike (c.poll p).1 ps

theorem twins_told (alike : Bool) : ∀ (ps ps' : List Poll) (c c' : Cursor),
    c.owed = c'.owed → c.unreported.Alike c'.unreported → Twins ps ps' →
    told alike c ps = told alike c' ps'
  | [], [], _, _, _, _, _ => rfl
  | [], _ :: _, _, _, _, _, twins => twins.elim
  | _ :: _, [], _, _, _, _, twins => twins.elim
  | p :: ps, p' :: ps', c, c', owed, unreported, twins => by
    obtain ⟨switched, drained, ending⟩ := p
    obtain ⟨switched', drained', ending'⟩ := p'
    obtain ⟨same, switches, drains, rest⟩ := twins
    simp only at same switches drains
    subst same
    have step : (c.poll ⟨switched, drained, ending⟩).2.map (shown alike) =
          (c'.poll ⟨switched', drained', ending⟩).2.map (shown alike) ∧
        (c.poll ⟨switched, drained, ending⟩).1.owed =
          (c'.poll ⟨switched', drained', ending⟩).1.owed ∧
        (c.poll ⟨switched, drained, ending⟩).1.unreported.Alike
          (c'.poll ⟨switched', drained', ending⟩).1.unreported := by
      cases switched <;> cases switched' <;> cases ending <;>
        simp_all [SwitchedAlike, Moved.Alike, Cursor.poll, Cursor.follow, Cursor.report,
          Cursor.settle, Moved.andThen, Moved.disclosed, shown, pace, Moved.any, Moved.posture]
    simp only [told]
    rw [step.1, twins_told alike ps ps' _ _ step.2.1 step.2.2 rest]

/-- Homes that differ only in hidden movement are told alike, whatever polls
fail; and where all movement is hidden no poll shows anything, no failure
leaves a debt, and pacing never hears of it. -/
theorem silent_debt_is_quiet (alike : Bool) :
    (∀ (ps ps' : List Poll), Twins ps ps' → told alike {} ps = told alike {} ps') ∧
    (∀ (ps : List Poll), (∀ q ∈ ps, q.Silent) →
      (∀ s ∈ told alike {} ps, s = none ∨ s = some (.quiet, 0, false)) ∧
        (Cursor.run {} ps).owed = {} ∧ paced {} 0 ps = 0) := by
  refine ⟨fun ps ps' twins => twins_told alike ps ps' _ _ rfl ⟨rfl, rfl, rfl⟩ twins, ?_⟩
  suffices all : ∀ (ps : List Poll) (c : Cursor), c.owed = {} → c.unreported.any = false →
      (∀ q ∈ ps, q.Silent) →
      (∀ s ∈ told alike c ps, s = none ∨ s = some (.quiet, 0, false)) ∧ (c.run ps).owed = {} by
    intro ps silent
    have found := all ps {} rfl rfl silent
    exact ⟨found.1, found.2, silent_polls_hold_still ps _ 0 rfl silent⟩
  intro ps
  induction ps with
  | nil => intro c owed _ _; simp [told, Cursor.run, owed]
  | cons p ps ih =>
    intro c owed clean silent
    have ⟨still_there, quiet⟩ := silent p (by simp)
    have held := silent_fields clean
    have drained := silent_fields quiet
    have still : ((c.poll p).2.map (shown alike) = none ∨
          (c.poll p).2.map (shown alike) = some (.quiet, 0, false)) ∧
        (c.poll p).1.owed = {} ∧ (c.poll p).1.unreported.any = false := by
      obtain ⟨switched, moved, ending⟩ := p
      simp only at still_there drained
      subst still_there
      cases ending <;>
        simp_all [Cursor.poll, Cursor.follow, Cursor.report, Cursor.settle, shown, tell, pace,
          Moved.andThen, Moved.disclosed, Moved.any, Moved.posture]
    have rest := ih (c.poll p).1 still.2.1 still.2.2 (fun q mem => silent q (by simp [mem]))
    refine ⟨?_, rest.2⟩
    intro s mem
    simp only [told, List.mem_cons] at mem
    rcases mem with rfl | mem
    · exact still.1
    · exact rest.1 s mem

/-- A commit at fixed posture, with its two stored worlds and the outcome of
the poll. An internal posture readoption can accompany an invisible edit. -/
structure Edit where
  old : List Row
  now : List Row
  ending : Ending
  readopted : Option Nat

def Edit.classify (fp h : List Nat) (e : Edit) : Poll :=
  { ending := e.ending
    drained := { commits := (wakes fp h false e.old e.now).toNat, readopted := e.readopted } }

/-- The complementary positive case: a page difference crosses the release
fence and survives a failed evaluation as debt against the old page. -/
theorem failed_page_change_is_owed (q : Query) (h : List Nat) (old now : List Row)
    (changed : page q h old ≠ page q h now) :
    let edit : Edit := ⟨old, now, .failed, none⟩
    let r : Reader (List PageRow) := ⟨page q h old, {}⟩
    let after := (r.step (edit.classify (pageReads q) h) (page q h now)).1
    after.last = page q h old ∧ after.cursor.owed.commits = 1 := by
  simp [Reader.step, Edit.classify, page_change_wakes q h old now changed, Cursor.poll,
    Cursor.follow, Cursor.report, Cursor.settle, Moved.andThen, Moved.disclosed]

/-- Even with visible commits interleaved, two histories differing only in
withheld fields and internal readoptions produce the same reports. -/
theorem twin_edits_told_alike (fp h : List Nat) (alike : Bool) (pairs : List (Edit × Edit))
    (same : ∀ e ∈ pairs, e.1.ending = e.2.ending ∧
      LiveFootprint.Twins h e.1.old e.2.old ∧ LiveFootprint.Twins h e.1.now e.2.now) :
    told alike {} (pairs.map fun e => e.1.classify fp h) =
      told alike {} (pairs.map fun e => e.2.classify fp h) := by
  apply (silent_debt_is_quiet alike).1
  induction pairs with
  | nil => trivial
  | cons e es ih =>
    obtain ⟨ending, before, after⟩ := same e (by simp)
    have rest := ih (fun x mem => same x (by simp [mem]))
    simp only [List.map_cons, Twins]
    refine ⟨ending, trivial, ?_, rest⟩
    simp [Moved.Alike, Edit.classify, wakes, twins_ids h _ _ before, twins_ids h _ _ after,
      seen_twins fp h _ _ _ _ before after]

/-- Start at stored worlds, before release or drain. Withheld changes cannot
affect a report, leave debt or start a pacing window, even across failures. -/
theorem hidden_debt_is_quiet (fp h : List Nat) (alike : Bool) (edits : List Edit)
    (hidden : ∀ e ∈ edits, LiveFootprint.Twins h e.old e.now) :
    let ps := edits.map (Edit.classify fp h)
    (∀ s ∈ told alike {} ps, s = none ∨ s = some (.quiet, 0, false)) ∧
      (Cursor.run {} ps).owed = {} ∧ paced {} 0 ps = 0 := by
  apply (silent_debt_is_quiet alike).2
  intro q mem
  obtain ⟨e, he, rfl⟩ := List.mem_map.mp mem
  simp [Poll.Silent, Edit.classify, withheld_edit_never_wakes fp h _ _ (hidden e he),
    Moved.any, Moved.posture]

/-! ### Conformance vectors

A Rust stream runs the first script
(crates/worth-query-open/tests/suite/live_changes/polling.rs) and a Rust page the
second (crates/worth-query-open/tests/suite/live_queries/owed.rs). -/

/-- Unread commits a subscription retains before it lags. -/
def retained : Nat := 2

def drain (unread : Nat) : Moved :=
  if unread ≤ retained then { commits := unread } else { lagged := unread - retained }

def toldCode : Told → List Nat
  | .quiet => [0]
  | .delta => [1]
  | .reset missed => [2, missed]

/-- One change stream, by steps of three numbers: commits landing on its
branch, whether the session then switches between two branches disclosing
alike, and where the poll is refused (0 nowhere, 1 on entering the branch,
2 in the first read after the drain). A refused poll writes 3. -/
def streamTrace : Cursor → Nat → List Nat → List Nat
  | c, unread, commits :: switch :: refused :: rest =>
    let unread := unread + commits
    let switched := if switch = 1 then
      some { drain unread with commits := 0, left := some 0 } else none
    let unread := if switch = 1 then 0 else unread
    let ending := if refused = 1 then .refused else if refused = 2 then .failed else .told
    let (after, wake) := c.poll ⟨switched, drain unread, ending⟩
    let code := match ending, wake with
      | .told, some w => toldCode (tell true w.owed)
      | _, _ => [3]
    code ++ streamTrace after (if refused = 1 then unread else 0) rest
  | _, _, _ => []

def streamScript : List Nat :=
  [2, 0, 0, 1, 0, 2, 0, 0, 0, 0, 0, 0, 3, 0, 2, 1, 0, 2, 0, 0, 0, 0, 0, 0,
   0, 1, 1, 0, 0, 0, 0, 0, 0, 3, 1, 1, 1, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0,
   0, 1, 2, 1, 0, 2, 0, 0, 0, 0, 0, 0]

def streamVector : List Nat :=
  [1, 3, 1, 0, 3, 3, 2, 1, 0, 3, 1, 0, 3, 2, 1, 0, 3, 1, 3, 3, 1, 0]

theorem stream_vector_conforms : streamTrace {} 0 streamScript = streamVector := by decide

/-- A debounced page's window and first retry, in microseconds. -/
def window : Nat := 100
def backoff : Nat := 1000

/-- One debounced page, by steps of three numbers: microseconds passing,
commits landing, and whether an evaluation would be refused. `left` is how
long the page still waits. Each poll writes 0 for quiet, 1 for a frame and 3
for a wait, then how long is left of it. -/
def pageTrace : Cursor → Nat → Option Nat → List Nat → List Nat
  | c, generation, left, passed :: commits :: refused :: rest =>
    let (reported, wake) := c.report (drain commits)
    let heard := pace generation wake
    match if heard > generation then some window else left.map (· - passed) with
    | none => [0, 0] ++ pageTrace (reported.settle .told) heard none rest
    | some (more + 1) =>
      [3, more + 1] ++ pageTrace (reported.settle .held) heard (some (more + 1)) rest
    | some 0 =>
      if refused = 1 then
        [3, backoff] ++ pageTrace (reported.settle .failed) heard (some backoff) rest
      else [1, 0] ++ pageTrace (reported.settle .told) heard none rest
  | _, _, _, _ => []

def pageScript : List Nat :=
  [0, 1, 0, 30, 0, 0, 30, 0, 0, 40, 0, 0, 0, 0, 0,
   0, 2, 0, 60, 1, 0, 60, 0, 0, 40, 0, 1, 1, 0, 0, 998, 0, 0, 1, 0, 0, 5, 0, 0]

def heldVector : List Nat :=
  [3, 100, 3, 70, 3, 40, 1, 0, 0, 0,
   3, 100, 3, 100, 3, 40, 3, 1000, 3, 999, 3, 1, 1, 0, 0, 0]

theorem held_vector_conforms : pageTrace {} 0 none pageScript = heldVector := by decide

/-- One line, initially quantity 1 and band 2. Each pair gives a replacement
quantity (0 means no write) and whether backoff holds this poll. Band is
quantity + 1. A positive band above 127 fails i8 conversion after the drain.
Codes: 3 conversion error, 2 pending, 1 remove old and upsert new, 0 quiet. -/
def bandTrace : Reader Nat → Nat → List Nat → List Nat
  | r, quantity, write :: held :: rest =>
    let now := if write = 0 then quantity else write
    let key := now + 1
    let ending : Ending := if held = 1 then .held else if key > 127 then .failed else .told
    let (next, wake) := r.step { drained := { commits := (write != 0).toNat }, ending } key
    let code := match ending, wake with
      | .failed, _ => [3]
      | .held, _ => [2]
      | .told, some w => if w.owed.any && r.last != next.last then [1, r.last, next.last] else [0]
      | _, _ => []
    code ++ bandTrace next now rest
  | _, _, _ => []

def bandScript : List Nat := [127, 0, 0, 1, 0, 0, 2, 0, 0, 0, 4, 0, 0, 0]
def bandVector : List Nat := [3, 2, 3, 1, 2, 3, 0, 1, 3, 5, 0]

theorem band_vector_conforms : bandTrace ⟨2, {}⟩ 1 bandScript = bandVector := by decide

end Delivery


/- A commit is projected to each disclosed logical mutation separately.
   Link and unlink publish the same outgoing key. The generation identifies
   a branch position even when undo restores the same commit id. -/
namespace Dynamic

inductive Key where
  | row (entity aspect : Nat)
  | edge (relation owner : Nat) (incoming : Bool)
  | relation (kind : Nat)
  | placement (table : Nat)
  | posting (aspect endpoint : Nat)
  | name (record : Nat)
  | holder (entity : Nat)
  deriving DecidableEq

inductive Change where
  | write (entity aspect : Nat)
  | placement (table entity : Nat)
  | link (kind src dst : Nat)
  | unlink (kind src dst : Nat)
  | posting (aspect : Nat) (before after : Option Nat)
  | name (record : Nat) (before after : Option Nat)

def keys : Change → List Key
  | .write e a => [.row e a]
  | .placement t _ => [.placement t]
  | .link r s t | .unlink r s t => [.relation r, .edge r s false, .edge r t true]
  | .posting a old new => (old.toList ++ new.toList).map (Key.posting a)
  | .name n old new => .name n :: (old.toList ++ new.toList).map Key.holder

def matchesKey (fp : List Key) (c : Change) : Bool :=
  (keys c).any fun k => fp.contains k

theorem posting_routes (a e : Nat) (old new : Option Nat) (fp : List Key)
    (side : old = some e ∨ new = some e) (held : Key.posting a e ∈ fp) :
    matchesKey fp (.posting a old new) = true := by
  rcases side with rfl | rfl <;> simp [matchesKey, keys, held]

theorem name_routes (n : Nat) (old new : Option Nat) (fp : List Key)
    (held : Key.name n ∈ fp ∨ ∃ e, (old = some e ∨ new = some e) ∧ Key.holder e ∈ fp) :
    matchesKey fp (.name n old new) = true := by
  rcases held with h | ⟨e, side, h⟩
  · simp [matchesKey, keys, h]
  · rcases side with rfl | rfl <;> simp [matchesKey, keys, h]

/-- The independent obligations projected onto a single table. A join
posts a placement obligation even with no materialized result row. -/
def independent : Key → Bool
  | .row .. | .placement .. | .posting .. => true
  | _ => false

def selectsOnly (fp : List Key) : Bool := !(fp.any independent)

def admitsTable (fp : List Key) (selectorHit : Bool) : Bool :=
  !selectsOnly fp || selectorHit

theorem selector_preserves_obligations (fp : List Key) (hit : Bool) (e a : Nat)
    (held : Key.row e a ∈ fp ∨ Key.placement e ∈ fp ∨ Key.posting a e ∈ fp) :
    admitsTable fp hit = true := by
  have h : fp.any independent = true := by
    apply List.any_eq_true.mpr
    rcases held with h | h | h
    · exact ⟨_, h, rfl⟩
    · exact ⟨_, h, rfl⟩
    · exact ⟨_, h, rfl⟩
  simp [admitsTable, selectsOnly, h]

/-- Scope changes are independent of link identity. The identifying row
is optional. The old and new disclosure decisions happen outside routing. -/
def relationFootprint (key : Key) (src dst : Nat) (identified : Option Nat) : List Key :=
  key :: .placement src :: .placement dst :: identified.toList.map Key.placement

theorem placement_routes (key : Key) (src dst t entity : Nat) (identified : Option Nat)
    (member : t = src ∨ t = dst ∨ identified = some t) :
    matchesKey (relationFootprint key src dst identified) (.placement t entity) = true := by
  rcases member with rfl | rfl | rfl <;>
    simp [matchesKey, keys, relationFootprint]

def install (old next : List Key) : List Key := old ++ next

def retry (sample head : Nat) : Bool := sample != head

/-- `gap` commits landed after evaluation but before installation. `during`
landed under the registry union. Validation is a position read after install.
Delivery debt for the old answer must survive even an abandoned handoff. -/
structure Swap where
  sample : Nat
  gap : List Change
  during : List Change
  after : List Change

def Swap.head (s : Swap) : Nat := s.sample + s.gap.length + s.during.length

def caught (old next : List Key) (s : Swap) (c : Change) : Prop :=
  (c ∈ s.gap → retry s.sample s.head = true ∨ matchesKey old c = true) ∧
  (c ∈ s.during → matchesKey (install old next) c = true) ∧
  (c ∈ s.after → (∃ k ∈ keys c, k ∈ next) → matchesKey next c = true)

private theorem routes (fp : List Key) (c : Change) (h : ∃ k ∈ keys c, k ∈ fp) :
    matchesKey fp c = true := by
  simpa [matchesKey, List.any_eq_true] using h

theorem dynamic_footprint_no_missed_change (old next : List Key) (s : Swap) (c : Change)
    (relevant : ∃ k ∈ keys c, k ∈ old ∨ k ∈ next) : caught old next s c := by
  refine ⟨?_, ?_, fun _ h => routes next c h⟩
  · intro landed
    have positive := List.length_pos_of_mem landed
    left
    simp only [retry, bne_iff_ne, Swap.head]
    omega
  · intro _
    apply routes
    simpa [install] using relevant

-- Observe links, unlinks, an unrelated source, the reverse endpoint, the
-- switch gap and the retired and newly installed dependencies.
def dynamicTrace : List Nat :=
  let a := Key.row 1 0
  let b := Key.row 2 0
  let out := Key.edge 3 1 false
  let forward := relationFootprint out 10 11 none
  let backward := relationFootprint (.edge 3 2 true) 10 11 none
  let raced : Swap := ⟨4, [.write 2 0], [], []⟩
  let left := Key.posting 4 1
  let transfer := Change.name 5 (some 1) (some 2)
  [matchesKey [out] (.link 3 1 2), matchesKey [out] (.unlink 3 1 2),
   matchesKey [out] (.link 3 2 1), matchesKey [.edge 3 2 true] (.link 3 1 2),
   retry raced.sample raced.head, matchesKey (install [a] [b]) (.write 1 0),
   matchesKey [b] (.write 1 0), matchesKey [b] (.write 2 0),
   matchesKey forward (.placement 11 2), matchesKey backward (.placement 10 1),
   -- A previously empty left posting, departure, then a different partition.
   matchesKey [left] (.posting 4 none (some 1)),
   matchesKey [left] (.posting 4 (some 1) none),
   matchesKey [left] (.posting 4 none (some 2)),
   matchesKey [.name 5] transfer, matchesKey [.holder 1] transfer,
   matchesKey [.holder 2] transfer, matchesKey [.holder 3] transfer,
   -- Same-table selector misses with a point, a join, and neither.
   admitsTable (install [] [a]) false, admitsTable [left] false,
   admitsTable [] false].map Bool.toNat

def dynamicVector : List Nat := [1, 1, 0, 1, 1, 1, 0, 1, 1, 1,
  1, 1, 0, 1, 1, 1, 0, 1, 1, 0]

theorem dynamic_vector_conforms : dynamicTrace = dynamicVector := by decide

end Dynamic

end LiveFootprint
