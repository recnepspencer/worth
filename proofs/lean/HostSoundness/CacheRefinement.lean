import PostureSoundness

/-!
# Memo and live-aggregate refinement

Composes `PostureSoundness.posture_completeness` with footprint soundness
and the incremental reduction of a live aggregate. The host caches two
derived answers by the disclosure posture: the tier-two memo
(`crates/worth-query-host/src/read/memo/mod.rs`, `memo/store.rs`), keyed by
the recipe, the posture (naming the head's relation epoch under a
relation-reading policy), and the footprint rows' versions (`memo/versions.rs`); and the live
aggregate (`crates/worth-query-host/src/aggregate/mod.rs`), which keeps a
`ReductionTree` and on refresh keeps it, re-reduces only the rows the branch
changed since its last commit, or rebuilds it when the posture moved.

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
  A2 Footprint soundness: two equal row versions name equal disclosed
     content (`Versions::row`, crates/worth-query-host/src/memo/versions.rs,
     whose versions are commit ids of the last observed change). Hypothesis
     `FootprintSound`; mutant: the memo key drops the versions.
  A3 The memo key binds the recipe, the posture as `cache_posture` reads it
     (`PinnedSnapshot::posture`, the principal's live posture on the branch,
     which names the head's relation epoch: crates/worth-query-host/src/
     disclose/pinned.rs) and the footprint's versions at the pinned commit
     (`memo_key`, read/memo/mod.rs). Mutants: the key drops the posture, or
     binds the posture without its relation epoch.
  A4 `remember` records only while the posture it keyed stands (the memo
     lock is held across the re-check); the model's lookup is that
     atomic step. The interleaving is HostSessionLifecycle.qnt's.
  A5 `changes_between` reports every row whose value differs between two
     commits of the branch, or none when too many changed or the earlier
     commit left the branch (crates/worth-query-host/src/session/changes.rs,
     `LiveAggregate::changes`). Hypothesis `ChangesSound`.
  A6 `ReductionTree::insert`/`remove` keep the reduction equal to the
     reduction of its entries (crates/worth-exec, its Verus kernel); the
     model keeps the entries. Mutants: the refresh takes the delta path
     when the posture moved, or keeps changed rows.
  Reachability: `refile_reruns_memo` shows a relation move makes a memo key
  miss; `revocation_rebuilds_aggregate` shows a revocation forces the
  rebuild path.

Modeled Rust paths:
  crates/worth-query-host/src/read/memo/mod.rs: PinnedSnapshot::memoized,
    lookup, remember, memo_key, footprint
  crates/worth-query-host/src/memo/store.rs: MemoStore::hit, MemoStore::record
  crates/worth-query-host/src/aggregate/mod.rs: LiveAggregate::refresh,
    apply, rebuild, changes
  crates/worth-query-host/src/home/fenced.rs: Core::fenced_read, Core::posture
  crates/worth-relational/src/view/posture.rs: ReadView::posture

Unmodeled Rust paths: LRU eviction (`MemoStore::record` past the budget;
  losing an entry only reruns its producer), footprint restart counting,
  observational and `require_fresh_occurrence` producers (never reused),
  saturating sums and min/max (the reduction is any function of the
  entries), and the posture/view read order race, which
  HostSessionLifecycle.qnt models.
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

noncomputable def key (e : Env) (s : State) (recipe c : Nat) (rows : List Nat) : Key :=
  (recipe, postureOf e s, rows.map (fun r => (r, e.ver c r)))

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

/-- `PinnedSnapshot::memoized` over commit `c`. -/
noncomputable def lookup (e : Env) (recipe c : Nat) (rows : List Nat) (h : Host) : Host × Int :=
  match find (key e h.st recipe c rows) h.memo with
  | some out => (h, out)
  | none =>
    ({ h with memo := (key e h.st recipe c rows, fresh e h.st recipe c rows) :: h.memo },
      fresh e h.st recipe c rows)

open Classical in
/-- `LiveAggregate::refresh` at the branch head. -/
noncomputable def refresh (e : Env) (h : Host) : Host :=
  match h.agg with
  | some (at_, q, tree) =>
    if q = postureOf e h.st ∧ at_ = h.st.head then h
    else if q = postureOf e h.st then
      match e.changed at_ h.st.head with
      | some cs => { h with agg := some (h.st.head, postureOf e h.st,
          fun r => if r ∈ cs then seen e h.st h.st.head r else tree r) }
      | none => { h with agg := some (h.st.head, postureOf e h.st, seen e h.st h.st.head) }
    else { h with agg := some (h.st.head, postureOf e h.st, seen e h.st h.st.head) }
  | none => { h with agg := some (h.st.head, postureOf e h.st, seen e h.st h.st.head) }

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
    exact seen_stands inv b0 run same.symm (fs _ _ r (vers r hr).symm)

/-- **Aggregate refinement.** A refresh leaves the fresh disclosed reduction. -/
theorem refresh_refines {e : Env} (cs : ChangesSound e) {h : Host} (sound : Sound e h) :
    ∀ at_ q tree, (refresh e h).agg = some (at_, q, tree) →
      at_ = h.st.head ∧ q = postureOf e h.st ∧ tree = seen e h.st h.st.head := by
  intro at_ q tree hr
  unfold refresh at hr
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
  unfold refresh; split <;> (try split) <;> (try split) <;> (try split) <;> rfl

theorem refresh_memo (e : Env) (h : Host) : (refresh e h).memo = h.memo := by
  unfold refresh; split <;> (try split) <;> (try split) <;> (try split) <;> rfl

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
  unfold refresh
  simp [ha, moved]

end CacheRefinement
