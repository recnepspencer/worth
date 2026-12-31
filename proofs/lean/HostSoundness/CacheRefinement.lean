import PostureSoundness
import ReadingFrontier

/-!
# Memo and live-aggregate refinement

Composes `PostureSoundness.posture_completeness` with footprint soundness
and the incremental reduction of a live aggregate. The host caches two
derived answers by the disclosure posture: the tier-two memo
(`crates/worth-query-host/src/memo/answers/engine.rs`,
`crates/worth-query-runtime/src/memo/store.rs`), keyed by the recipe, the posture
(naming the head's relation epoch under a relation-reading policy), and the
footprint span identities (`crates/worth-relational/src/readings.rs`); and the
live fold (`crates/worth-query-host/src/live/fold.rs`), whose rows
`crates/worth-query-host/src/live/admitted.rs` on each evaluation keeps, re-reads
where the branch changed them since its last commit, or rebuilds when the posture
moved.

`cache_refinement`: from an empty memo and no aggregate, after ANY sequence
of authority writes (grants, revocations, memberships, window ticks),
commits (including relation moves), memo lookups and aggregate refreshes,
every memo lookup answers exactly what a fresh, uncached read disclosed
under live authority would, and every refresh leaves exactly the fresh
disclosed reduction: never a stale or revoked value.
-/

/- Assumptions & Code-Path Map
System guarantee: `cache_refinement`, `lookup_refines`, `refresh_refines`.

Assumptions:
  A1 A disclosed read depends only on the posture, the relation edges the
     policy reads (bound into the posture through the head's relation
     epoch) and the rows' values: `PostureSoundness.posture_completeness`.
  Footprint soundness follows from span_sound. A version in this model
  names a confirmed equivalence class, with raw crossings handled by
  Branch::advance and disclosed comparisons by dependencies::compare.
  A3 The memo key binds the recipe, the principal's live posture on the
     branch, which names the head's relation epoch (`MemoDisclosure::capture`
     in crates/worth-query-host/src/memo/answers/disclosure.rs through `Pinned::disclosed`
     in crates/worth-query-runtime/src/core/pinned.rs), and the footprint's
     versions at the pinned commit (`ReadingKey::new`,
     crates/worth-query-host/src/memo/answers/disclosure.rs). Mutants: the key drops the
     posture, or binds the posture without its relation epoch.
  A4 A lookup answers or records an output only while the posture and view it
     was keyed under stand (`MemoDisclosure::current`,
     crates/worth-query-host/src/memo/answers/disclosure.rs, re-checked before a hit
     returns and before `Engine::publish` publishes a result); the model's lookup
     is that atomic step. The interleaving is HostSessionLifecycle.qnt's.
  A5 `ReadView::changed_rows_within`
     (crates/worth-relational/src/view/diff.rs) reports every row whose value
     differs between two commits of the branch, or none when too many changed or
     the earlier commit left the branch (`changed`,
     crates/worth-query-host/src/live/admitted.rs). Hypothesis `ChangesSound`.
  A6 `Fold::set` updates the exact sum and value counts for each bucket
     (crates/worth-query-host/src/live/fold.rs). The model keeps the
     contributions and abstracts over the arithmetic. Mutants: the refresh takes the delta path
     when the posture moved, or keeps changed rows.
  A7 For a fixed recipe and standing posture, predicate_refines applies
     A5 to disclosed rows encoded by natural numbers (absent or invisible
     is none). The query and spatial predicates are deterministic on these
     projections. crates/worth-query-host/src/memo/answers/predicates/replay.rs
     checks old and new membership
     through Matcher::admits and Window::admits. Mutants omit either
     side or count a disjoint edit. predicate_vector is replayed by
     crates/worth-query-open/tests/suite/footprint_memo/predicates.rs
     for both tracked reads.
     This lemma abstracts geometry, cursor encoding and index maintenance.
  Reachability: `refile_reruns_memo` shows a relation move makes a memo key
  miss; `revocation_rebuilds_aggregate` shows a revocation forces the
  rebuild path.

Modeled Rust paths:
  crates/worth-query-host/src/memo/answers/asking.rs: JobContext::ask
  crates/worth-query-host/src/memo/answers/engine.rs: Engine::settle
  crates/worth-query-host/src/memo/answers/disclosure.rs: MemoDisclosure::current
  crates/worth-relational/src/readings.rs: ReadingKey::new
  crates/worth-query-runtime/src/memo/resident.rs: MemoStore::lookup, MemoStore::record
  crates/worth-query-host/src/live/admitted.rs: Admitted::update,
    Admitted::apply, Admitted::rebuild, changed
  crates/worth-query-host/src/live/fold.rs: Fold::set, Fold::rebuild
  crates/worth-query-runtime/src/core/fenced.rs: Core::open_view, Core::posture
  crates/worth-relational/src/view/posture.rs: ReadView::posture

Unmodeled Rust paths: LRU eviction (`MemoStore::record` past the budget;
  losing an entry only reruns its producer), footprint restart counting, a
  version's dependence on the order an audience first reads commits in (a read
  of an older commit may move versions on: it only reruns a producer),
  observational and `require_fresh_occurrence` producers (never reused),
  concurrent lookups sharing one production (`MemoStore::acquire`), nested
  demands on other workers (`Confined::ask_each`,
  crates/worth-query-host/src/memo/answers/asking.rs, whose ordered child evidence
  crates/worth-query-open/tests/suite/ordered_demands/footprints.rs compares
  with a serial loop's), memo
  entries persisted across a reopen
  (crates/worth-query-host/src/memo/answers/persisted.rs), a historical commit's
  own relation edges (its epoch partitions `ReadingKey`, so versions never
  carry over between epochs), a posture move the principal cannot observe, which
  keeps the fold (`Admitted::adopt`), output clamping and min/max (the reduction is any function of the
  entries), and the posture/view read order race, which
  HostSessionLifecycle.qnt models.

Conformance: crates/worth-query-open/tests/suite/cache_refinement_vectors.rs
loads this file, builds the sheet its rows describe on a real home, runs the
script's lookups through `JobContext::ask`, its refreshes through a live
fold and its authority writes through the governance door, and compares each
answer, each memo hit and each refresh's touched rows with `cache_vector`, which
`sheet_admitted` puts inside `cache_refinement`'s hypotheses. The vector's policy
reads no relation; crates/worth-query-open/tests/suite/posture_isolation.rs
drives a relation move through the memo and the fold by hand.

Rust witnesses:
  crates/worth-query-open/tests/suite/footprint_memo/predicates.rs::disclosed_predicate_changes_match_the_proved_vector_across_reopen
  crates/worth-query-open/tests/suite/ordered_demands/footprints.rs::the_recorded_footprint_is_byte_identical_to_a_serial_loop_on_any_schedule
  crates/worth-query-open/tests/suite/cache_refinement_vectors.rs::the_memo_and_the_live_fold_observe_what_cache_vector_proves
  crates/worth-query-open/tests/suite/posture_isolation.rs::moving_a_row_out_of_a_granted_folder_re_decides_the_memo_and_the_fold
-/

namespace CacheRefinement

open PostureSoundness

/-- The world one principal reads on one branch: the policy, each head's
relation edges, values and footprint versions, and each row's scope. -/
structure Env where
  pol : Policy
  world : Nat → Data
  vals : Nat → Nat → Int
  ver : Nat → Nat → Nat
  scope : Nat → Nat
  changed : Nat → Nat → Option (List Nat)
  prod : Nat → List (Option Int) → Int
  P : Nat
  B : Nat

def FootprintSound (e : Env) : Prop := ∀ c c' r, e.ver c r = e.ver c' r → e.vals c r = e.vals c' r

/-- A common span names a common basis. Its unmarked rows are preserved
by publication, and the rows marked on either path compare equal. -/
theorem span_sound (e : Env) (basis : Nat → Nat → Nat)
    (crossed : Nat → Nat → List Nat)
    (unmarked : ∀ c r, r ∉ crossed c r → e.vals c r = e.vals (basis (e.ver c r) r) r)
    (compared : ∀ c r, r ∈ crossed c r → e.vals c r = e.vals (basis (e.ver c r) r) r) :
    FootprintSound e := by
  have valid : ∀ c r, e.vals c r = e.vals (basis (e.ver c r) r) r := by
    intro c r
    by_cases h : r ∈ crossed c r
    · exact compared c r h
    · exact unmarked c r h
  intro c d r eq
  exact (valid c r).trans (by rw [eq]; exact (valid d r).symm)

def ChangesSound (e : Env) : Prop :=
  ∀ a b cs, e.changed a b = some cs → ∀ r, r ∉ cs → e.vals a r = e.vals b r

abbrev Post := (Lane → Option (Nat × Nat)) × Option Nat

noncomputable def postureOf (e : Env) (s : State) : Post :=
  posture e.pol s.auth e.P e.B s.now s.epoch

open Classical in
/-- Row `r` of commit `c` as the principal sees it now: disclosed under live
authority and the head's edges. -/
noncomputable def seen (e : Env) (s : State) (c r : Nat) : Option Int :=
  if decision e.pol s.auth (e.world s.head) e.P e.B ⟨r, e.scope r⟩ s.now = .allowed
  then some (e.vals c r) else none

/-- A fresh, uncached read of producer `recipe` over footprint `rows` of
commit `c`. -/
noncomputable def fresh (e : Env) (s : State) (recipe c : Nat) (rows : List Nat) : Int :=
  e.prod recipe (rows.map (seen e s c))

abbrev Key := Nat × Post × List (Nat × Nat)

open Classical in
/-- The version a span assigns row `r` at commit `c`: that of the
last change it was disclosed, so a row it may not see has only one. -/
noncomputable def version (e : Env) (s : State) (c r : Nat) : Nat :=
  if decision e.pol s.auth (e.world s.head) e.P e.B ⟨r, e.scope r⟩ s.now = .allowed
  then e.ver c r else 0

noncomputable def key (e : Env) (s : State) (recipe c : Nat) (rows : List Nat) : Key :=
  (recipe, postureOf e s, rows.map (fun r => (r, version e s c r)))

/-- The live aggregate: the commit and posture it last refreshed at, and
its tree's entries. -/
abbrev Agg := Nat × Post × (Nat → Option Int)

structure Host where
  st : State
  memo : List (Key × Int)
  agg : Option Agg

open Classical in
noncomputable def find (k : Key) : List (Key × Int) → Option Int
  | [] => none
  | (k', v) :: rest => if k' = k then some v else find k rest

/-- `JobContext::ask` over commit `c`. -/
noncomputable def lookup (e : Env) (recipe c : Nat) (rows : List Nat) (h : Host) : Host × Int :=
  match find (key e h.st recipe c rows) h.memo with
  | some out => (h, out)
  | none =>
    ({ h with memo := (key e h.st recipe c rows, fresh e h.st recipe c rows) :: h.memo },
      fresh e h.st recipe c rows)

/-- What a refresh did to the tree: the rows it re-read, or a rebuild. -/
inductive Touch where
  | reread (rows : Nat)
  | rebuilt
  deriving DecidableEq, Repr

open Classical in
/-- `Admitted::update` at the branch head, and what it touched. -/
noncomputable def refreshed (e : Env) (h : Host) : Host × Touch :=
  match h.agg with
  | some (at_, q, tree) =>
    if q = postureOf e h.st ∧ at_ = h.st.head then (h, .reread 0)
    else if q = postureOf e h.st then
      match e.changed at_ h.st.head with
      | some cs => ({ h with agg := some (h.st.head, postureOf e h.st,
          fun r => if r ∈ cs then seen e h.st h.st.head r else tree r) }, .reread cs.length)
      | none => ({ h with agg := some (h.st.head, postureOf e h.st, seen e h.st h.st.head) }, .rebuilt)
    else ({ h with agg := some (h.st.head, postureOf e h.st, seen e h.st h.st.head) }, .rebuilt)
  | none => ({ h with agg := some (h.st.head, postureOf e h.st, seen e h.st h.st.head) }, .rebuilt)

noncomputable def refresh (e : Env) (h : Host) : Host := (refreshed e h).1

inductive HStep (e : Env) : Host → Host → Prop where
  | env (h : Host) (s' : State) : Step e.world h.st s' → HStep e h { h with st := s' }
  | memo (h : Host) (recipe c : Nat) (rows : List Nat) : HStep e h (lookup e recipe c rows h).1
  | refresh (h : Host) : HStep e h (refresh e h)

inductive HSteps (e : Env) : Host → Host → Prop where
  | refl (h : Host) : HSteps e h h
  | tail {h m t : Host} : HSteps e h m → HStep e m t → HSteps e h t

/-- Every cached answer was a fresh answer at an earlier point of this
history, under the key it is filed by. -/
structure Sound (e : Env) (h : Host) : Prop where
  tracked : Tracked h.st.auth
  bound : Bound e.world h.st
  memo : ∀ k out, (k, out) ∈ h.memo → ∃ s0 recipe c rows, Tracked s0.auth ∧ Bound e.world s0 ∧
    Steps e.world s0 h.st ∧ k = key e s0 recipe c rows ∧ out = fresh e s0 recipe c rows
  agg : ∀ at_ q tree, h.agg = some (at_, q, tree) → ∃ s0, Tracked s0.auth ∧ Bound e.world s0 ∧
    Steps e.world s0 h.st ∧ s0.head = at_ ∧ q = postureOf e s0 ∧ tree = seen e s0 at_

theorem steps_trans {world : Nat → Data} {s m t : State} (a : Steps world s m)
    (b : Steps world m t) : Steps world s t := by
  induction b with
  | refl => exact a
  | tail _ st ih => exact Steps.tail ih st

/-- Equal postures along one history decide every row alike. -/
theorem decision_stands {e : Env} {s0 s : State} (inv : Tracked s0.auth)
    (bound : Bound e.world s0) (run : Steps e.world s0 s)
    (same : postureOf e s0 = postureOf e s) (r : Nat) :
    decision e.pol s0.auth (e.world s0.head) e.P e.B ⟨r, e.scope r⟩ s0.now =
    decision e.pol s.auth (e.world s.head) e.P e.B ⟨r, e.scope r⟩ s.now := by
  have d : disclosure e.pol s0.auth (e.world s0.head) e.P e.B ⟨r, e.scope r⟩ s0.now =
      disclosure e.pol s.auth (e.world s.head) e.P e.B ⟨r, e.scope r⟩ s.now :=
    Classical.byContradiction fun ne => posture_completeness inv bound run e.P e.B _ ne same
  exact congrArg Disclosure.decision d

theorem seen_stands {e : Env} {s0 s : State} (inv : Tracked s0.auth)
    (bound : Bound e.world s0) (run : Steps e.world s0 s)
    (same : postureOf e s0 = postureOf e s) {c c' r : Nat} (v : e.vals c r = e.vals c' r) :
    seen e s0 c r = seen e s c' r := by
  unfold seen
  rw [decision_stands inv bound run same r, v]

/-- Equal versions under equal postures name equal disclosed content. -/
theorem version_stands {e : Env} (fs : FootprintSound e) {s0 s : State} (inv : Tracked s0.auth)
    (bound : Bound e.world s0) (run : Steps e.world s0 s)
    (same : postureOf e s0 = postureOf e s) {c c' r : Nat}
    (v : version e s0 c r = version e s c' r) : seen e s0 c r = seen e s c' r := by
  unfold version at v
  unfold seen
  rw [decision_stands inv bound run same r] at v ⊢
  split at v
  · rw [fs _ _ r v]
  · next denied => rw [ite_eq_right denied, ite_eq_right denied]

theorem find_mem {k : Key} {out : Int} : ∀ {l : List (Key × Int)}, find k l = some out → (k, out) ∈ l
  | [], h => by cases h
  | (k', v) :: rest, h => by
    unfold find at h
    by_cases e : k' = k
    · simp [e] at h; subst e h; exact List.mem_cons_self
    · simp [e] at h; exact List.mem_cons_of_mem _ (find_mem h)

theorem map_pairs_eq {f g : Nat → Nat} : ∀ {l l' : List Nat},
    l.map (fun r => (r, f r)) = l'.map (fun r => (r, g r)) → l = l' ∧ ∀ r ∈ l, f r = g r
  | [], [], _ => ⟨rfl, fun _ h => by cases h⟩
  | [], _ :: _, h => by cases h
  | _ :: _, [], h => by cases h
  | a :: l, b :: l', h => by
    simp only [List.map_cons, List.cons.injEq, Prod.mk.injEq] at h
    obtain ⟨⟨rfl, fa⟩, rest⟩ := h
    obtain ⟨rfl, rs⟩ := map_pairs_eq rest
    exact ⟨rfl, fun r hr => by
      cases hr with
      | head => exact fa
      | tail _ hr => exact rs r hr⟩

/-- **Memo refinement.** A lookup answers what a fresh disclosed read would. -/
theorem lookup_refines {e : Env} (fs : FootprintSound e) {h : Host} (sound : Sound e h)
    (recipe c : Nat) (rows : List Nat) :
    (lookup e recipe c rows h).2 = fresh e h.st recipe c rows := by
  unfold lookup
  cases hit : find (key e h.st recipe c rows) h.memo with
  | none => rfl
  | some out =>
    show out = _
    obtain ⟨s0, recipe0, c0, rows0, inv, b0, run, k, o⟩ := sound.memo _ out (find_mem hit)
    unfold key at k
    simp only [Prod.mk.injEq] at k
    obtain ⟨rfl, same, vs⟩ := k
    obtain ⟨rfl, vers⟩ := map_pairs_eq vs
    rw [o]
    unfold fresh
    congr 1
    apply List.map_congr_left
    intro r hr
    exact version_stands fs inv b0 run same.symm (vers r hr).symm

/-- **Aggregate refinement.** A refresh leaves the fresh disclosed reduction. -/
theorem refresh_refines {e : Env} (cs : ChangesSound e) {h : Host} (sound : Sound e h) :
    ∀ at_ q tree, (refresh e h).agg = some (at_, q, tree) →
      at_ = h.st.head ∧ q = postureOf e h.st ∧ tree = seen e h.st h.st.head := by
  intro at_ q tree hr
  unfold refresh refreshed at hr
  cases ha : h.agg with
  | none => simp [ha] at hr; obtain ⟨rfl, rfl, rfl⟩ := hr; exact ⟨rfl, rfl, rfl⟩
  | some agg =>
    obtain ⟨a0, q0, t0⟩ := agg
    obtain ⟨s0, inv, b0, run, hd, hq, ht⟩ := sound.agg a0 q0 t0 ha
    simp only [ha] at hr
    by_cases stand : q0 = postureOf e h.st ∧ a0 = h.st.head
    · simp only [stand, and_self, ite_true, ha, Option.some.injEq, Prod.mk.injEq] at hr
      obtain ⟨rfl, rfl, rfl⟩ := hr
      refine ⟨by first | rfl | exact stand.2, by first | rfl | exact stand.1, ?_⟩
      rw [ht]
      funext r
      exact seen_stands inv b0 run (hq ▸ stand.1) (by rw [stand.2])
    · simp only [stand, ite_false] at hr
      by_cases same : q0 = postureOf e h.st
      · simp only [same, ite_true] at hr
        cases hc : e.changed a0 h.st.head with
        | none => simp [hc] at hr; obtain ⟨rfl, rfl, rfl⟩ := hr; exact ⟨rfl, rfl, rfl⟩
        | some rows =>
          simp only [hc, Option.some.injEq, Prod.mk.injEq] at hr
          obtain ⟨rfl, rfl, rfl⟩ := hr
          refine ⟨rfl, rfl, ?_⟩
          funext r
          by_cases k : r ∈ rows
          · simp [k]
          · simp only [k, ite_false, ht]
            exact seen_stands inv b0 run (hq ▸ same) (cs _ _ rows hc r k)
      · simp only [same, ite_false, Option.some.injEq, Prod.mk.injEq] at hr
        obtain ⟨rfl, rfl, rfl⟩ := hr
        exact ⟨rfl, rfl, rfl⟩

theorem refresh_st (e : Env) (h : Host) : (refresh e h).st = h.st := by
  unfold refresh refreshed; split <;> (try split) <;> (try split) <;> (try split) <;> rfl

theorem refresh_memo (e : Env) (h : Host) : (refresh e h).memo = h.memo := by
  unfold refresh refreshed; split <;> (try split) <;> (try split) <;> (try split) <;> rfl

theorem sound_step {e : Env} (cs : ChangesSound e) {h h' : Host} (sound : Sound e h)
    (step : HStep e h h') : Sound e h' := by
  cases step with
  | env s' st =>
    refine ⟨?_, ?_, fun k out m => ?_, fun at_ q tree ha => ?_⟩
    · exact steps_tracked (Steps.tail (Steps.refl _) st) sound.tracked
    · exact steps_bound (Steps.tail (Steps.refl _) st) sound.bound
    · obtain ⟨s0, r0, c0, w0, inv, b0, run, k0, o0⟩ := sound.memo k out m
      exact ⟨s0, r0, c0, w0, inv, b0, Steps.tail run st, k0, o0⟩
    · obtain ⟨s0, inv, b0, run, hd, hq, ht⟩ := sound.agg at_ q tree ha
      exact ⟨s0, inv, b0, Steps.tail run st, hd, hq, ht⟩
  | memo recipe c rows =>
    unfold lookup
    cases hit : find (key e h.st recipe c rows) h.memo with
    | some out => exact sound
    | none =>
      refine ⟨sound.tracked, sound.bound, fun k out m => ?_, sound.agg⟩
      cases m with
      | head => exact ⟨h.st, recipe, c, rows, sound.tracked, sound.bound, Steps.refl _, rfl, rfl⟩
      | tail _ m => exact sound.memo k out m
  | refresh =>
    refine ⟨by rw [refresh_st]; exact sound.tracked, by rw [refresh_st]; exact sound.bound,
      by rw [refresh_memo, refresh_st]; exact sound.memo, fun at_ q tree ha => ?_⟩
    obtain ⟨rfl, rfl, rfl⟩ := refresh_refines cs sound at_ q tree ha
    rw [refresh_st]
    exact ⟨h.st, sound.tracked, sound.bound, Steps.refl _, rfl, rfl, rfl⟩

/-- A host as it opens: tracked authority, its head its own relation epoch,
an empty memo and no aggregate. -/
def Fresh (h : Host) : Prop := Tracked h.st.auth ∧ h.st.epoch = h.st.head ∧ h.memo = [] ∧ h.agg = none

theorem sound_init {e : Env} {h : Host} (f : Fresh h) : Sound e h := by
  obtain ⟨t, ep, m, a⟩ := f
  refine ⟨t, by unfold Bound; rw [ep], fun k out hm => ?_, fun at_ q tree ha => ?_⟩
  · rw [m] at hm; cases hm
  · rw [a] at ha; cases ha

/-- **Cache refinement.** After any history from a fresh host, a memo
lookup answers, and a refresh leaves, exactly the fresh read disclosed under
live authority. -/
theorem cache_refinement {e : Env} (fs : FootprintSound e) (cs : ChangesSound e)
    {h h' : Host} (init : Fresh h) (run : HSteps e h h') :
    (∀ recipe c rows, (lookup e recipe c rows h').2 = fresh e h'.st recipe c rows) ∧
    (∀ at_ q tree, (refresh e h').agg = some (at_, q, tree) → tree = seen e h'.st h'.st.head) := by
  have sound : Sound e h' := by
    induction run with
    | refl => exact sound_init init
    | tail _ step ih => exact sound_step cs ih step
  exact ⟨lookup_refines fs sound, fun at_ q tree hr => (refresh_refines cs sound at_ q tree hr).2.2⟩

/-! ## Reachability -/

/-- A relation move under an inheriting policy rotates the memo key: the
commit is its own relation epoch, which the posture names. -/
theorem refile_reruns_memo (e : Env) (hb : e.pol.relationBound = true) (s : State)
    (bound : Bound e.world s) (h' : Nat) (moves : e.world h' ≠ e.world s.head)
    (recipe c : Nat) (rows : List Nat) :
    key e s recipe c rows ≠
      key e { s with head := h', epoch := relationEpoch e.world s h' } recipe c rows := by
  intro k
  have := congrArg (fun k : Key => k.2.1) k
  exact relation_move_moves_posture hb bound h' moves e.P e.B this.symm

/-- After a revocation that moves the posture, a refresh takes the rebuild
path, whatever the tree held. -/
theorem revocation_rebuilds_aggregate (e : Env) (h : Host) (at_ : Nat) (tree : Nat → Option Int)
    (q : Post) (moved : q ≠ postureOf e h.st) (ha : h.agg = some (at_, q, tree)) :
    (refresh e h).agg = some (h.st.head, postureOf e h.st, seen e h.st h.st.head) := by
  unfold refresh refreshed
  simp [ha, moved]

/-! ## Conformance vector -/

inductive Op where
  | read (c : Nat)
  | fold
  | commit (h : Nat)
  | write (c : Change)

/-- What a caller observes of one operation: a lookup's answer and whether the
memo served it, or the aggregate's reduction and what the refresh touched. -/
inductive Outcome where
  | answered (reused : Bool) (out : Int)
  | folded (touch : Touch) (sum : Int)
  | done
  deriving DecidableEq, Repr

/-- The disclosed rows' sum: what both the vector's producer and its live
aggregate reduce to. -/
def total (xs : List (Option Int)) : Int := (xs.map (fun x => x.getD 0)).sum

/-- One operation: a lookup of recipe 0 over `footprint` of a commit, a
refresh of the aggregate over `rows`, a commit to a head, or an authority
write. -/
noncomputable def exec (e : Env) (footprint rows : List Nat) (h : Host) : Op → Host × Outcome
  | .read c =>
    ((lookup e 0 c footprint h).1,
      .answered (find (key e h.st 0 c footprint) h.memo).isSome (lookup e 0 c footprint h).2)
  | .fold =>
    ((refreshed e h).1, .folded (refreshed e h).2
      (match (refreshed e h).1.agg with
       | some (_, _, tree) => total (rows.map tree)
       | none => 0))
  | .commit c => ({ h with st := { h.st with head := c, epoch := relationEpoch e.world h.st c } }, .done)
  | .write c => ({ h with st := { h.st with auth := apply h.st.auth c } }, .done)

/-- Every operation is a step of the model `cache_refinement` is about. -/
theorem exec_step (e : Env) (footprint rows : List Nat) (h : Host) (op : Op) :
    HStep e h (exec e footprint rows h op).1 := by
  cases op with
  | read c => exact HStep.memo h 0 c footprint
  | fold => exact HStep.refresh h
  | commit c => exact HStep.env h _ (Step.commit h.st c)
  | write c => exact HStep.env h _ (Step.change h.st c)

noncomputable def outcomes (e : Env) (footprint rows : List Nat) : Host → List Op → List Outcome
  | _, [] => []
  | h, op :: ops =>
    (exec e footprint rows h op).2 :: outcomes e footprint rows (exec e footprint rows h op).1 ops

/-- Each row's scope and history: the commits that wrote it, newest first,
and what each left there. Alice (`aliceHome`) reads scope 9 alone. -/
def sheetRows : List (Nat × List (Nat × Int)) :=
  [(9, [(2, 11), (1, 2)]), (9, [(4, 17), (3, 13), (1, 3)]), (9, [(4, 19), (1, 5)]),
   (9, [(4, 23), (1, 7)]), (8, [(1, 100)])]

/-- The rows the memoized producer reads: one Alice sees, one she never does. -/
def sheetFootprint : List Nat := [0, 4]

/-- Row `r` at commit `c`: the commit that last wrote it, and its value. -/
def cell (c r : Nat) : Nat × Int :=
  ((((sheetRows[r]?).map Prod.snd).getD []).find? (fun w => decide (w.1 ≤ c))).getD (0, 0)

/-- The rows that moved between two commits; none when more moved than a
quarter of the rows Alice sees (`DensityAdaptive`). -/
def sheetChanged (a b : Nat) : Option (List Nat) :=
  if 4 * ((List.range 5).filter (fun r => (cell a r).1 != (cell b r).1)).length ≤ 4
  then some ((List.range 5).filter (fun r => (cell a r).1 != (cell b r).1)) else none

def sheet : Env where
  pol := plain
  world := fun _ => noEdges
  vals := fun c r => (cell c r).2
  ver := fun c r => (cell c r).1
  scope := fun r => ((sheetRows[r]?).map Prod.fst).getD 0
  changed := sheetChanged
  prod := fun _ => total
  P := 0
  B := 0

def opened : Host := ⟨⟨aliceHome, 0, 1, 1⟩, [], none⟩

/-- An idle repeat, an edit inside the memo's footprint and one outside it,
another principal's grant, Alice's revocation and re-grant, and a commit too
dense to apply row by row; commit 1 is read again as each of them leaves it. -/
def cacheScript : List Op :=
  [.read 1, .read 1, .fold, .fold,
   .commit 2, .read 2, .read 1, .fold,
   .commit 3, .read 3, .fold,
   .write (.grant 2 (.scope 9) ⟨7, true, false, none, some 50, none⟩), .read 3, .fold,
   .write (.revoke (.scope 9) 1), .read 3, .read 1, .fold,
   .write (.grant 1 (.scope 9) ⟨0, true, false, none, none, none⟩), .read 1, .read 3, .fold,
   .commit 4, .read 4, .fold]

theorem sheet_rows_end {r : Nat} (c : Nat) (h : 5 ≤ r) : cell c r = (0, 0) := by
  have : sheetRows[r]? = none := List.getElem?_eq_none (by simpa [sheetRows] using h)
  simp [cell, this]

theorem sheet_footprint : FootprintSound sheet := by
  intro c c' r same
  show (cell c r).2 = (cell c' r).2
  have v : (cell c r).1 = (cell c' r).1 := same
  by_cases h : 5 ≤ r
  · rw [sheet_rows_end c h, sheet_rows_end c' h]
  · have : r = 0 ∨ r = 1 ∨ r = 2 ∨ r = 3 ∨ r = 4 := by omega
    rcases this with rfl | rfl | rfl | rfl | rfl <;>
      simp only [cell, sheetRows] at v ⊢ <;> revert v <;>
      simp only [List.getElem?_cons_zero, List.getElem?_cons_succ, Option.map_some, Option.getD_some,
        List.find?] <;> (repeat' split) <;> simp

theorem sheet_changes : ChangesSound sheet := by
  intro a b cs hc r hr
  by_cases h : 5 ≤ r
  · show (cell a r).2 = (cell b r).2
    rw [sheet_rows_end a h, sheet_rows_end b h]
  · refine sheet_footprint a b r ?_
    show (cell a r).1 = (cell b r).1
    have hc : sheetChanged a b = some cs := hc
    unfold sheetChanged at hc
    split at hc
    · cases hc
      simpa [show r < 5 by omega] using hr
    · cases hc

/-- The vector's world meets every hypothesis of `cache_refinement`, so each
of its answers is the fresh disclosed one. -/
theorem sheet_admitted : FootprintSound sheet ∧ ChangesSound sheet ∧ Fresh opened :=
  ⟨sheet_footprint, sheet_changes, aliceHome_tracked, rfl, rfl, rfl⟩

/-- Alice's posture after her own authority moved `n` times. -/
def stamp (n : Nat) : Post :=
  (fun ℓ => if ℓ = .subject 0 then some (n, 0)
    else if ℓ = .branch 0 ∨ ℓ = .subjectOn 0 0 then some (0, 0) else none, none)

theorem stamp_inj {m n : Nat} : stamp m = stamp n ↔ m = n := by
  refine ⟨fun h => ?_, fun h => h ▸ rfl⟩
  have := congrFun (congrArg Prod.fst h) (.subject 0)
  simpa [stamp] using this

/-- An authority where every grant is a direct, unwindowed allow, and Alice
holds at most grant 1 on scope 9. -/
structure Direct (A : Auth) (n : Nat) (held : Bool) : Prop where
  groups : ∀ m g, A.groups m g = false
  active : A.active 0 = true
  direct : ∀ i t h, A.grants i t = some h → h.allow = true ∧ h.parent = none ∧
    (h.subject = 0 → held = true ∧ t = .scope 9)
  holds : held = true → A.grants 1 (.scope 9) = some aliceReads
  own : A.lanes (.subject 0) = ⟨n, []⟩
  branch : A.lanes (.branch 0) = ⟨0, []⟩
  onBranch : A.lanes (.subjectOn 0 0) = ⟨0, []⟩

theorem direct_reach {A : Auth} {n : Nat} {held : Bool} (d : Direct A n held) {s : Nat} :
    Reach A 0 s ↔ s = 0 := by
  refine ⟨fun h => ?_, fun h => h ▸ Reach.self⟩
  induction h with
  | self => rfl
  | group _ hg _ => rw [d.groups] at hg; cases hg
  | parent _ hi _ hx _ _ => rw [(d.direct _ _ _ hi).2.1] at hx; cases hx

theorem direct_posture {A : Auth} {n : Nat} {held : Bool} (d : Direct A n held) (now epoch : Nat) :
    posture plain A 0 0 now epoch = stamp n := by
  have none_ : plain.relationBound = false := rfl
  unfold posture stamp
  rw [none_]
  congr 1
  funext ℓ
  unfold image
  cases ℓ with
  | subject s => by_cases z : s = 0 <;> simp [Folded, direct_reach d, z, d.own, reached]
  | subjectOn s b =>
    by_cases z : s = 0 <;> by_cases y : b = 0 <;>
      simp [Folded, direct_reach d, z, y, d.onBranch, reached]
  | branch b => by_cases y : b = 0 <;> simp [Folded, y, d.branch, reached]

theorem direct_decision {A : Auth} {n : Nat} {held : Bool} (d : Direct A n held) (r : Row) (now : Nat) :
    decision plain A noEdges 0 0 r now = .allowed ↔ held = true ∧ r.scope = 9 := by
  have deny : ¬ Applies plain A noEdges 0 0 r now false := by
    rintro ⟨i, t, h, hg, ha, -⟩
    rw [(d.direct i t h hg).1] at ha; cases ha
  by_cases k : held = true ∧ r.scope = 9
  · simp only [k, and_self, iff_true]
    refine decision_allowed deny rfl ⟨1, .scope 9, aliceReads, d.holds k.1, rfl, Member.self, d.active,
      ⟨fun v e => by simp [aliceReads] at e, fun e x => by simp [aliceReads] at x⟩, k.2.symm, ?_⟩
    intro _ x hx; simp [aliceReads] at hx
  · simp only [k, iff_false]
    have : ¬ Applies plain A noEdges 0 0 r now true := by
      rintro ⟨i, t, h, hg, -, hm, -, -, hc, -⟩
      obtain ⟨hh, rfl⟩ := (d.direct i t h hg).2.2 ((direct_reach d).1 (member_reach hm))
      exact k ⟨hh, hc.symm⟩
    rw [decision_withheld deny rfl this]; simp

/-- What Alice sees of the sheet: scope 9's rows, while she holds her grant. -/
theorem direct_seen {A : Auth} {n : Nat} {held : Bool} (d : Direct A n held) (now head epoch c r : Nat) :
    seen sheet ⟨A, now, head, epoch⟩ c r =
      if held = true ∧ sheet.scope r = 9 then some (cell c r).2 else none := by
  have sees := direct_decision d ⟨r, sheet.scope r⟩ now
  unfold seen
  by_cases k : held = true ∧ sheet.scope r = 9
  · rw [ite_eq_left k]; exact ite_eq_left (sees.2 k)
  · rw [ite_eq_right k]; exact ite_eq_right (fun a => k (sees.1 a))

/-- The versions Alice's clock gives the sheet. -/
theorem direct_version {A : Auth} {n : Nat} {held : Bool} (d : Direct A n held)
    (now head epoch c r : Nat) : version sheet ⟨A, now, head, epoch⟩ c r =
      if held = true ∧ sheet.scope r = 9 then (cell c r).1 else 0 := by
  have sees := direct_decision d ⟨r, sheet.scope r⟩ now
  unfold version
  by_cases k : held = true ∧ sheet.scope r = 9
  · rw [ite_eq_left k]; exact ite_eq_left (sees.2 k)
  · rw [ite_eq_right k]; exact ite_eq_right (fun a => k (sees.1 a))

/-- The authority after Bob's grant, Alice's revocation and her re-grant. -/
def bobHome : Auth := apply aliceHome (.grant 2 (.scope 9) ⟨7, true, false, none, some 50, none⟩)
def revokedHome : Auth := apply bobHome (.revoke (.scope 9) 1)
def regrantedHome : Auth := apply revokedHome (.grant 1 (.scope 9) ⟨0, true, false, none, none, none⟩)

theorem alice_direct : Direct aliceHome 1 true where
  groups _ _ := rfl
  active := rfl
  direct i t h hg := by
    simp only [aliceHome] at hg
    split at hg <;> cases hg
    simp [aliceReads, *]
  holds _ := by simp [aliceHome]
  own := by simp [aliceHome]
  branch := by simp [aliceHome]
  onBranch := by simp [aliceHome]

theorem bob_direct : Direct bobHome 1 true where
  groups _ _ := rfl
  active := rfl
  direct i t h hg := by
    simp only [bobHome, apply, write] at hg
    split at hg
    · cases hg; simp
    · exact alice_direct.direct i t h hg
  holds _ := by simp [bobHome, apply, write, aliceHome]
  own := by simp [bobHome, apply, advance, moved, aliceHome, laneOf]
  branch := by simp [bobHome, apply, advance, moved, aliceHome, laneOf]
  onBranch := by simp [bobHome, apply, advance, moved, aliceHome, laneOf]

theorem revoked_grants (i : Nat) (t : Target) :
    revokedHome.grants i t = if i = 1 ∧ t = .scope 9 then none else bobHome.grants i t := by
  simp only [revokedHome, apply, write, bob_direct.holds rfl]

theorem revoked_direct : Direct revokedHome 2 false where
  groups _ _ := by simp [revokedHome, apply, write, bob_direct.holds rfl, bob_direct.groups]
  active := by simp [revokedHome, apply, write, bob_direct.holds rfl, bob_direct.active]
  direct i t h hg := by
    rw [revoked_grants] at hg
    split at hg
    · cases hg
    · rename_i other
      obtain ⟨a, p, z⟩ := bob_direct.direct i t h hg
      refine ⟨a, p, fun k => absurd ⟨?_, (z k).2⟩ other⟩
      obtain ⟨-, rfl⟩ := z k
      simp only [bobHome, apply, write] at hg
      split at hg
      · cases hg; cases k
      · simp only [aliceHome] at hg; split at hg
        · simp_all
        · cases hg
  holds h := by cases h
  own := by simp [revokedHome, apply, advance, moved, bob_direct.holds rfl, bob_direct.own, laneOf,
    aliceReads, installed]
  branch := by simp [revokedHome, apply, advance, moved, bob_direct.holds rfl, bob_direct.branch, laneOf]
  onBranch := by
    simp [revokedHome, apply, advance, moved, bob_direct.holds rfl, bob_direct.onBranch, laneOf]

theorem regranted_direct : Direct regrantedHome 3 true where
  groups m g := revoked_direct.groups m g
  active := revoked_direct.active
  direct i t h hg := by
    simp only [regrantedHome, apply, write] at hg
    split at hg
    · cases hg; simp [*]
    · obtain ⟨a, p, z⟩ := revoked_direct.direct i t h hg
      exact ⟨a, p, fun k => absurd (z k).1 (by decide)⟩
  holds _ := by simp [regrantedHome, apply, write, aliceReads]
  own := by simp [regrantedHome, apply, advance, moved, revoked_grants, revoked_direct.own, laneOf,
    installed, windowOf]
  branch := by simp [regrantedHome, apply, advance, moved, revoked_grants, revoked_direct.branch, laneOf]
  onBranch := by
    simp [regrantedHome, apply, advance, moved, revoked_grants, revoked_direct.onBranch, laneOf]

/-- Alice's posture at each authority of the script. -/
theorem alice_stamp (now head epoch : Nat) :
    postureOf sheet ⟨aliceHome, now, head, epoch⟩ = stamp 1 := direct_posture alice_direct now epoch
theorem bob_stamp (now head epoch : Nat) :
    postureOf sheet ⟨bobHome, now, head, epoch⟩ = stamp 1 := direct_posture bob_direct now epoch
theorem revoked_stamp (now head epoch : Nat) :
    postureOf sheet ⟨revokedHome, now, head, epoch⟩ = stamp 2 := direct_posture revoked_direct now epoch
theorem regranted_stamp (now head epoch : Nat) :
    postureOf sheet ⟨regrantedHome, now, head, epoch⟩ = stamp 3 :=
  direct_posture regranted_direct now epoch

/-- The memo answers again only what stands unmoved for Alice (two commits of a
row she may not see are one answer), and a refresh re-reads only what moved; a revoked row is in neither answer at once, at the head and
at an older commit alike. -/
theorem cache_vector : outcomes sheet sheetFootprint (List.range 5) opened cacheScript =
    [.answered false 2, .answered true 2, .folded .rebuilt 17, .folded (.reread 0) 17,
     .done, .answered false 11, .answered true 2, .folded (.reread 1) 26,
     .done, .answered true 11, .folded (.reread 1) 36,
     .done, .answered true 11, .folded (.reread 0) 36,
     .done, .answered false 0, .answered true 0, .folded .rebuilt 0,
     .done, .answered false 2, .answered false 11, .folded .rebuilt 36,
     .done, .answered true 11, .folded .rebuilt 70] := by
  have grantBob : apply aliceHome (.grant 2 (.scope 9) ⟨7, true, false, none, some 50, none⟩) =
    bobHome := rfl
  have revoke : apply bobHome (.revoke (.scope 9) 1) = revokedHome := rfl
  have regrant : apply revokedHome (.grant 1 (.scope 9) ⟨0, true, false, none, none, none⟩) =
    regrantedHome := rfl
  have scope : sheet.scope = fun r => ((sheetRows[r]?).map Prod.fst).getD 0 := rfl
  have changed : sheet.changed = sheetChanged := rfl
  have prod : sheet.prod = fun _ => total := rfl
  simp [outcomes, cacheScript, opened, exec, lookup, find, key, fresh, refreshed, total,
    sheetFootprint, grantBob, revoke, regrant, alice_stamp, bob_stamp, revoked_stamp,
    regranted_stamp, stamp_inj, direct_seen alice_direct, direct_seen revoked_direct,
    direct_seen regranted_direct, direct_version alice_direct,
    direct_version bob_direct, direct_version revoked_direct, direct_version regranted_direct, scope, changed, prod,
    sheetChanged, cell, sheetRows, List.range, List.range.loop]

/-- A disclosed row contributes to a region or query exactly when admitted.
    The value includes every projected field and order key. -/
def selected (accept : Nat → Bool) (row : Option Nat) : Option Nat :=
  row.filter accept

/-- Validate both sides of a disclosed change, including an empty range. -/
def touches (accept : Nat → Bool) (old new : Option Nat) : Bool :=
  (selected accept old).isSome || (selected accept new).isSome

/-- A complete disclosed diff with no affected row leaves the entire
    selected map equal, hence every deterministic page and continuation. -/
theorem predicate_refines (accept : Nat → Bool) (old new : Nat → Option Nat)
    (changed : List Nat) (complete : ∀ r, old r ≠ new r → r ∈ changed)
    (hit : ∀ r ∈ changed, touches accept (old r) (new r) = false) :
    (fun r => selected accept (old r)) = (fun r => selected accept (new r)) := by
  funext r
  by_cases h : old r = new r
  · rw [h]
  have quiet := hit r (complete r h)
  unfold touches at quiet
  cases a : selected accept (old r) <;> cases b : selected accept (new r) <;>
    simp_all only [Option.isSome_none, Option.isSome_some, Bool.or_false, Bool.or_true,
      Bool.true_eq_false]

/-- Zero deletes the variable row. The others set its height. The spatial
    window ends at four and the query has two fixed rows before this one. -/
def predicateScript : List Nat := [3, 0, 6, 5, 4, 3, 5, 0, 4, 0]

def predicateTrace (old : Option Nat) : List Nat → List (Nat × Nat)
  | [] => []
  | z :: zs =>
    let new := if z = 0 then none else some z
    let inside := fun n => decide (n ≤ 4)
    let rerun := old != new && touches inside old new
    (rerun.toNat, (selected inside new).getD 0) :: predicateTrace new zs

theorem predicate_vector : predicateTrace none predicateScript =
    [(1,3), (1,0), (0,0), (0,0), (1,4), (1,3), (1,0), (0,0), (1,4), (1,0)] := by
  decide

end CacheRefinement
