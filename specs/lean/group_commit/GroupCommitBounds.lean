-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/group_commit/queue.rs:292-315 sha256:ce124801edaedabb47bd00fe65c34f5ea3f2f0617f8d5c511df756779c0d1060
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/group_commit/queue.rs:334-341 sha256:72e93689ff368e5cd747ee72df5c518ff3e386fa65b3156440b09aa8236ea30c
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/group_commit/queue.rs:362-386 sha256:b01e534a56bb9472273bf028c62e974802ac2ff70ecc78797b1ba0c2e47517f8
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/group_commit/cohort.rs:88-174 sha256:e9106f33c693d99ba8308a099e537383594099895d2201ff82c1280dc82416c8
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/group_commit/cohort.rs:223-245 sha256:e02c30f763fd3ef008d742bc1779ebf52f76ab781489f1efed39d97403bebef8
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/bundle/plan.rs:147-162 sha256:05230314cb92749e9bfd6e3131c8a216289b4065056ed6a0895037af27f0ea98
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/grouping/wal_barrier/acknowledgement.rs:30-56 sha256:fb0eb68cc685c488161183eae33df7d1b7137c78d4963667bea00e092f751b16
/-
WAL group commit of concurrent ordered-journal bundles.

Mirrors
  workspaces/worth-store/crates/worth-store/src/physical_runtime/
    ordered_journal/publication/group_commit/queue.rs
        `take_cohort`                      -> `takeCohort`
        `LeaderTenure::drop`               -> `release`
    ordered_journal/publication/group_commit/cohort.rs
        `admit_members`                    -> `admitAll`
        `settle_admitted`                  -> `report`
    ordered_journal/publication/bundle/plan.rs
        in-batch predecessor / durable successor in `add_bundle` -> `judge`
    durability/grouping/wal_barrier/acknowledgement.rs
        `WalGroupAcknowledgement::select`  -> `groupFlushes`

Members are one-entry bundles: a journal, a position and a payload digest.
`judge` is `add_bundle` for one entry: a journal the batch already extends
admits exactly its next position and defers anything else to the next
cohort (`BatchInteraction`); otherwise the durable head decides: the head
plus one appends, an identical durable entry is already committed, anything
else is refused (`PositionConflict` / `PositionGap`). A deferred member is
re-judged in a later cohort against the durable state the cohort produced.

  * `cohort_linearizable`: replaying the admitted members one at a time,
    each alone against durable state, admits every one of them: the cohort
    is the sequential FIFO history of its admitted members;
  * `no_poisoned_sibling`: a member not admitted leaves every sibling's
    verdict exactly as in the cohort without it;
  * `racing_writer_refused_after_winner`, `conflict_vector`: two writers
    racing for one position: the first appends, the second is deferred and
    then refused against the durable winner; the decided vector is the one
    the Rust court `a_racing_writer_in_a_cohort_is_refused_without_poisoning_its_peers`
    observes;
  * `strictest_durability_honored`, `uniform_cohort_durability`: the cohort
    barrier is at least every member's request; with the Store's single
    declared durability it is exactly that durability;
  * `members_report_shared_barrier`: every published member reports the
    achieved durability of the cohort's one WAL group;
  * `take_bound`, `take_head`, `take_split`, `one_shared_sync`,
    `admit_steps`: a cohort is a FIFO prefix of 1..maxBatch members, costs
    one step per member and exactly one WAL sync when anything is admitted;
  * `release_answers_every_taken_follower`, `release_never_strands`: a
    leader's release, normal or unwinding, answers every member it took and
    either empties the queue or promotes its head;
  * mutants `downgrade_mutant_violates`, `per_member_ordinal_mutant_overclaims`,
    `poisoning_mutant_violates`, `forgetful_release_mutant_hangs`.
-/

namespace GroupCommitBounds

/-! ## Durability -/

inductive Durability where
  | checkpointSync
  | barrierSync
  | strictFullSync
deriving Repr, DecidableEq

def durabilityRank : Durability → Nat
  | .checkpointSync => 0
  | .barrierSync => 1
  | .strictFullSync => 2

def strictest (a b : Durability) : Durability :=
  if durabilityRank a ≥ durabilityRank b then a else b

def cohortDurability (ds : List Durability) : Durability :=
  ds.foldl strictest .checkpointSync

theorem rank_strictest_left (a b : Durability) :
    durabilityRank a ≤ durabilityRank (strictest a b) := by
  unfold strictest; split <;> omega

theorem rank_strictest_right (a b : Durability) :
    durabilityRank b ≤ durabilityRank (strictest a b) := by
  unfold strictest; split <;> omega

theorem foldl_ge_init (ds : List Durability) (init : Durability) :
    durabilityRank init ≤ durabilityRank (ds.foldl strictest init) := by
  induction ds generalizing init with
  | nil => simp
  | cons x xs ih =>
    exact Nat.le_trans (rank_strictest_left init x) (ih (strictest init x))

theorem foldl_ge_member (ds : List Durability) (init d : Durability) (h : d ∈ ds) :
    durabilityRank d ≤ durabilityRank (ds.foldl strictest init) := by
  induction ds generalizing init with
  | nil => simp at h
  | cons x xs ih =>
    simp only [List.foldl_cons]
    rcases List.mem_cons.mp h with rfl | hx
    · exact Nat.le_trans (rank_strictest_right init d) (foldl_ge_init xs _)
    · exact ih _ hx

/-- No member is published from a barrier weaker than it requested. -/
theorem strictest_durability_honored (ds : List Durability) (d : Durability) (h : d ∈ ds) :
    durabilityRank d ≤ durabilityRank (cohortDurability ds) :=
  foldl_ge_member ds .checkpointSync d h

theorem strictest_self (d : Durability) : strictest d d = d := by
  simp [strictest]

theorem foldl_replicate_self (n : Nat) (d : Durability) :
    (List.replicate n d).foldl strictest d = d := by
  induction n with
  | zero => rfl
  | succ n ih => simp [List.replicate_succ, List.foldl_cons, strictest_self, ih]

/-- The Store declares one durability for every commit: a cohort of any
size flushes at exactly that durability. -/
theorem uniform_cohort_durability (n : Nat) (d : Durability) :
    cohortDurability (List.replicate (n + 1) d) = d := by
  have first : strictest .checkpointSync d = d := by
    cases d <;> rfl
  simp [cohortDurability, List.replicate_succ, List.foldl_cons, first, foldl_replicate_self]

/-- Mutant: the cohort flushes at its leader's durability. -/
def leaderDurability (ds : List Durability) : Durability :=
  ds.headD .checkpointSync

theorem downgrade_mutant_violates :
    ∃ ds d, d ∈ ds ∧ durabilityRank (leaderDurability ds) < durabilityRank d :=
  ⟨[.checkpointSync, .strictFullSync], .strictFullSync, by decide, by decide⟩

/-! ## The shared barrier's report under `CheckpointSync` -/

inductive Achieved where
  | processCrash
  | powerLoss
deriving Repr, DecidableEq

/-- `select` under `CheckpointSync { interval }`: the group with ordinal
`ordinal` fully flushes exactly when the interval divides it. -/
def groupFlushes (interval ordinal : Nat) : Bool :=
  ordinal % interval == 0

def achievedOf (flushed : Bool) : Achieved :=
  if flushed then .powerLoss else .processCrash

/-- `settle_admitted`: every admitted member of the cohort whose one WAL
group has `ordinal` reports that group's achieved durability. -/
def report (interval ordinal : Nat) (members : List Nat) : List Achieved :=
  members.map fun _ => achievedOf (groupFlushes interval ordinal)

theorem members_report_shared_barrier (interval ordinal : Nat) (members : List Nat)
    (a : Achieved) (h : a ∈ report interval ordinal members) :
    a = achievedOf (groupFlushes interval ordinal) := by
  unfold report at h
  obtain ⟨_, _, rfl⟩ := List.mem_map.mp h
  rfl

/-- Mutant: each member counts as its own WAL group. -/
def reportPerMember (interval ordinal : Nat) (members : List Nat) : List Achieved :=
  members.mapIdx fun i _ => achievedOf (groupFlushes interval (ordinal + i))

/-- The mutant reports power-loss durability for a member whose cohort was
never flushed. -/
theorem per_member_ordinal_mutant_overclaims :
    groupFlushes 2 1 = false ∧ Achieved.powerLoss ∈ reportPerMember 2 1 [7, 8] := by
  decide

/-! ## Bounded cohorts -/

/-- `take_cohort` over the queued members' payload bytes: FIFO, the head
always, then members while the cohort has room in both caps. -/
def takeCohort (maxB maxBytes : Nat) : Nat → Nat → List Nat → List Nat × List Nat
  | _, _, [] => ([], [])
  | count, bytes, b :: rest =>
    if 0 < count ∧ (count = maxB ∨ maxBytes < bytes + b) then ([], b :: rest)
    else
      let r := takeCohort maxB maxBytes (count + 1) (bytes + b) rest
      (b :: r.1, r.2)

theorem take_split (maxB maxBytes count bytes : Nat) (ws : List Nat) :
    (takeCohort maxB maxBytes count bytes ws).1 ++ (takeCohort maxB maxBytes count bytes ws).2
      = ws := by
  induction ws generalizing count bytes with
  | nil => rfl
  | cons b rest ih =>
    unfold takeCohort
    split
    · rfl
    · simp [ih]

theorem take_bound_from (maxB maxBytes : Nat) (hB : 1 ≤ maxB) :
    ∀ (ws : List Nat) (count bytes : Nat), count ≤ maxB →
      count + (takeCohort maxB maxBytes count bytes ws).1.length ≤ maxB := by
  intro ws
  induction ws with
  | nil => intro count bytes h; simp [takeCohort]; omega
  | cons b rest ih =>
    intro count bytes h
    unfold takeCohort
    split
    · simp; omega
    · rename_i hstop
      have hroom : count + 1 ≤ maxB := by
        by_cases hc : count = 0
        · omega
        · have : count ≠ maxB := fun e => hstop ⟨by omega, Or.inl e⟩
          omega
      have := ih (count + 1) (bytes + b) hroom
      simp only [List.length_cons]
      omega

/-- A cohort never carries more than `maxBatch` members. -/
theorem take_bound (maxB maxBytes : Nat) (hB : 1 ≤ maxB) (ws : List Nat) :
    (takeCohort maxB maxBytes 0 0 ws).1.length ≤ maxB := by
  have := take_bound_from maxB maxBytes hB ws 0 0 (Nat.zero_le _)
  omega

/-- A nonempty queue always yields a nonempty cohort: the head rides. -/
theorem take_head (maxB maxBytes b : Nat) (rest : List Nat) :
    (takeCohort maxB maxBytes 0 0 (b :: rest)).1.head? = some b := by
  simp [takeCohort]

/-! ## FIFO admission -/

structure Member where
  journal : Nat
  position : Nat
  payload : Nat
deriving Repr, DecidableEq

/-- Durable journals: each head position and the payload stored at each
committed position. -/
structure Durable where
  head : Nat → Nat
  stored : Nat → Nat → Nat

inductive Verdict where
  | accept
  | durable
  | refuse
  | defer
deriving Repr, DecidableEq

def upd {α : Type} (f : Nat → α) (k : Nat) (v : α) : Nat → α :=
  fun x => if x = k then v else f x

/-- `add_bundle` for one entry, given the last position the batch already
carries per journal. -/
def judge (d : Durable) (chain : Nat → Option Nat) (m : Member) : Verdict :=
  match chain m.journal with
  | some last => if m.position = last + 1 then .accept else .defer
  | none =>
    if m.position = d.head m.journal + 1 then .accept
    else if 1 ≤ m.position ∧ m.position ≤ d.head m.journal ∧
        d.stored m.journal m.position = m.payload then .durable
    else .refuse

def extend (chain : Nat → Option Nat) (m : Member) (v : Verdict) : Nat → Option Nat :=
  if v = .accept then upd chain m.journal (some m.position) else chain

/-- `admit_members`: each member in FIFO order against the batch built by
the members before it. -/
def admitAll (d : Durable) : (Nat → Option Nat) → List Member → List (Member × Verdict)
  | _, [] => []
  | chain, m :: ms => (m, judge d chain m) :: admitAll d (extend chain m (judge d chain m)) ms

def chainAfter (d : Durable) : (Nat → Option Nat) → List Member → (Nat → Option Nat)
  | chain, [] => chain
  | chain, m :: ms => chainAfter d (extend chain m (judge d chain m)) ms

theorem admit_append (d : Durable) (xs ys : List Member) (chain : Nat → Option Nat) :
    admitAll d chain (xs ++ ys) = admitAll d chain xs ++ admitAll d (chainAfter d chain xs) ys := by
  induction xs generalizing chain with
  | nil => rfl
  | cons x xs ih => simp [admitAll, chainAfter, ih]

/-- A member that is not admitted changes no sibling's verdict: the cohort
answers every other member exactly as the cohort without it. -/
theorem no_poisoned_sibling (d : Durable) (chain : Nat → Option Nat)
    (pre post : List Member) (m : Member)
    (h : judge d (chainAfter d chain pre) m ≠ .accept) :
    admitAll d chain (pre ++ m :: post) =
        admitAll d chain pre ++ (m, judge d (chainAfter d chain pre) m) ::
          admitAll d (chainAfter d chain pre) post ∧
      admitAll d chain (pre ++ post) =
        admitAll d chain pre ++ admitAll d (chainAfter d chain pre) post := by
  refine ⟨?_, admit_append d pre post chain⟩
  rw [admit_append]
  simp [admitAll, extend, h]

/-- The head of a cohort is judged against durable state alone: it is never
deferred. -/
theorem head_never_deferred (d : Durable) (m : Member) :
    judge d (fun _ => none) m ≠ .defer := by
  unfold judge
  simp only
  split
  · simp
  · split <;> simp

/-- Committing one admitted member: its journal's head advances to it. -/
def commitOne (d : Durable) (m : Member) : Durable :=
  { head := upd d.head m.journal m.position,
    stored := fun j p => if j = m.journal ∧ p = m.position then m.payload else d.stored j p }

/-- Sequential history: each member, alone against the durable state the
members before it produced, is admitted. -/
def sequentiallyAdmitted : Durable → List Member → Prop
  | _, [] => True
  | d, m :: ms => judge d (fun _ => none) m = .accept ∧ sequentiallyAdmitted (commitOne d m) ms

def admitted (vs : List (Member × Verdict)) : List Member :=
  (vs.filter fun mv => mv.2 = .accept).map Prod.fst

/-- The batch and the replayed durable state agree on every journal. -/
def Agrees (d : Durable) (chain : Nat → Option Nat) (replayed : Durable) : Prop :=
  ∀ j, (chain j = none ∧ replayed.head j = d.head j) ∨
    (∃ p, chain j = some p ∧ replayed.head j = p)

theorem agrees_judge (d replayed : Durable) (chain : Nat → Option Nat) (m : Member)
    (ha : Agrees d chain replayed) (h : judge d chain m = .accept) :
    judge replayed (fun _ => none) m = .accept := by
  unfold judge at h ⊢
  rcases ha m.journal with ⟨hn, hh⟩ | ⟨p, hs, hh⟩
  · rw [hn] at h; simp only at h
    split at h
    · simp [*]
    · split at h <;> simp at h
  · rw [hs] at h; simp only at h
    split at h
    · simp [*]
    · simp at h

theorem agrees_extend (d replayed : Durable) (chain : Nat → Option Nat) (m : Member)
    (ha : Agrees d chain replayed) :
    Agrees d (upd chain m.journal (some m.position)) (commitOne replayed m) := by
  intro j
  by_cases hj : j = m.journal
  · right; exact ⟨m.position, by simp [upd, hj], by simp [commitOne, upd, hj]⟩
  · have := ha j
    simpa [upd, commitOne, hj] using this

theorem admit_linearizable (d : Durable) :
    ∀ (ms : List Member) (chain : Nat → Option Nat) (replayed : Durable),
      Agrees d chain replayed → sequentiallyAdmitted replayed (admitted (admitAll d chain ms)) := by
  intro ms
  induction ms with
  | nil => intro _ _ _; simp [admitAll, admitted, sequentiallyAdmitted]
  | cons m ms ih =>
    intro chain replayed ha
    by_cases hv : judge d chain m = .accept
    · have step := ih (upd chain m.journal (some m.position)) (commitOne replayed m)
        (agrees_extend d replayed chain m ha)
      simp only [admitAll, admitted, List.filter_cons, hv, extend] at step ⊢
      exact ⟨agrees_judge d replayed chain m ha hv, by simpa [admitted] using step⟩
    · have step := ih chain replayed ha
      simp only [admitAll, admitted, List.filter_cons, hv, extend] at step ⊢
      simpa [admitted] using step

/-- A cohort's admitted members are exactly a sequential FIFO history over
the durable state it started from. -/
theorem cohort_linearizable (d : Durable) (cohort : List Member) :
    sequentiallyAdmitted d (admitted (admitAll d (fun _ => none) cohort)) :=
  admit_linearizable d cohort _ d (fun _ => Or.inl ⟨rfl, rfl⟩)

/-- Two writers race for one journal position with different payloads:
the first appends, the second is deferred, and against the durable winner
it is refused. -/
theorem racing_writer_refused_after_winner (d : Durable) (j p x y : Nat)
    (hp : p = d.head j + 1) (hxy : x ≠ y) :
    admitAll d (fun _ => none) [⟨j, p, x⟩, ⟨j, p, y⟩] =
        [(⟨j, p, x⟩, .accept), (⟨j, p, y⟩, .defer)] ∧
      judge (commitOne d ⟨j, p, x⟩) (fun _ => none) ⟨j, p, y⟩ = .refuse := by
  subst hp
  constructor
  · simp [admitAll, judge, extend, upd]
  · simpa [judge, commitOne, upd] using hxy

/-- The court's cohort: winner, racer, exact duplicate of the winner and an
unrelated writer, then the deferred pair as the next cohort. -/
def court : Durable := { head := fun _ => 0, stored := fun _ _ => 0 }

theorem conflict_vector :
    (admitAll court (fun _ => none) [⟨0, 1, 10⟩, ⟨0, 1, 11⟩, ⟨0, 1, 10⟩, ⟨1, 1, 20⟩]).map Prod.snd =
        [.accept, .defer, .defer, .accept] ∧
      (admitAll (commitOne (commitOne court ⟨0, 1, 10⟩) ⟨1, 1, 20⟩) (fun _ => none)
          [⟨0, 1, 11⟩, ⟨0, 1, 10⟩]).map Prod.snd = [.refuse, .durable] := by
  decide

/-- Mutant: one refused or deferred member aborts the whole cohort. -/
def admitAborting (d : Durable) (chain : Nat → Option Nat) (ms : List Member) :
    List (Member × Verdict) :=
  let vs := admitAll d chain ms
  if vs.all (fun mv => mv.2 = .accept) then vs else vs.map fun mv => (mv.1, .refuse)

theorem poisoning_mutant_violates :
    (admitAll court (fun _ => none) [⟨0, 1, 10⟩, ⟨0, 1, 11⟩, ⟨1, 1, 20⟩]).map Prod.snd =
        [.accept, .defer, .accept] ∧
      (admitAborting court (fun _ => none) [⟨0, 1, 10⟩, ⟨0, 1, 11⟩, ⟨1, 1, 20⟩]).map Prod.snd =
        [.refuse, .refuse, .refuse] := by
  decide

/-! ## One shared sync, bounded steps -/

structure TimeM (α : Type) where
  val : α
  steps : Nat

/-- One cohort: one planning step per member, then one shared WAL sync when
any member was admitted. -/
def publishCohortM (d : Durable) (cohort : List Member) : TimeM Nat :=
  ⟨if admitted (admitAll d (fun _ => none) cohort) = [] then 0 else 1, cohort.length⟩

theorem one_shared_sync (d : Durable) (cohort : List Member)
    (h : admitted (admitAll d (fun _ => none) cohort) ≠ []) :
    (publishCohortM d cohort).val = 1 := by
  simp [publishCohortM, h]

theorem admit_steps (d : Durable) (cohort : List Member) (maxB : Nat)
    (h : cohort.length ≤ maxB) :
    (publishCohortM d cohort).val ≤ 1 ∧ (publishCohortM d cohort).steps ≤ maxB := by
  unfold publishCohortM
  constructor
  · split <;> simp
  · simpa using h

/-! ## Release: no member is stranded -/

structure Queue where
  waiting : List Nat
  answered : List Nat
  leading : Bool
  promoted : Option Nat

/-- `LeaderTenure::drop`: the leader's own unqueued member leaves, every
taken follower without an answer receives a loss, and the head of the
queue, if any, is promoted to lead. -/
def release (q : Queue) (own : Nat) (taken : List Nat) : Queue :=
  let waiting := q.waiting.filter (· ≠ own)
  { waiting := waiting,
    answered := q.answered ++ taken.filter (· ≠ own),
    leading := !waiting.isEmpty,
    promoted := waiting.head? }

theorem release_answers_every_taken_follower (q : Queue) (own t : Nat) (taken : List Nat)
    (ht : t ∈ taken) (hne : t ≠ own) :
    t ∈ (release q own taken).answered := by
  simp [release, ht, hne]

theorem release_never_strands (q : Queue) (own : Nat) (taken : List Nat) :
    let r := release q own taken
    (r.waiting = [] ∧ r.leading = false) ∨
      (∃ h rest, r.waiting = h :: rest ∧ r.promoted = some h ∧ h ≠ own ∧ r.leading = true) := by
  simp only [release]
  cases hw : q.waiting.filter (· ≠ own) with
  | nil => left; simp
  | cons h rest =>
    right
    have hmem : h ∈ q.waiting.filter (· ≠ own) := by rw [hw]; simp
    refine ⟨h, rest, rfl, rfl, ?_, rfl⟩
    simpa using (List.mem_filter.mp hmem).2

/-- Mutant: the release forgets the members it took. -/
def releaseForgetful (q : Queue) (own : Nat) (_taken : List Nat) : Queue :=
  { release q own [] with }

theorem forgetful_release_mutant_hangs :
    5 ∉ (releaseForgetful ⟨[], [], true, none⟩ 0 [0, 5]).answered := by
  decide

/-! ## Deferred-journal FIFO preservation under capacity/placement deferral -/

/-- A member paired with whether it fits the current batch's capacity/placement. -/
structure BoundedMember where
  member : Member
  fits : Bool
deriving Repr, DecidableEq

/-- `admit_members` with deferred-journal tracking: once any member on journal `j`
is deferred due to batch capacity/placement (`fits = false`, when the batch is
non-empty), every subsequent member touching `j` is also deferred so it cannot
jump ahead of or hit a false `PositionGap` against stale durable state. -/
def admitBounded (d : Durable) (batchNonEmpty : Bool) (chain : Nat → Option Nat)
    (deferredJs : List Nat) : List BoundedMember → List (Member × Verdict)
  | [] => []
  | bm :: rest =>
    if bm.member.journal ∈ deferredJs then
      (bm.member, .defer) :: admitBounded d batchNonEmpty chain deferredJs rest
    else if batchNonEmpty && !bm.fits then
      (bm.member, .defer) ::
        admitBounded d batchNonEmpty chain (bm.member.journal :: deferredJs) rest
    else
      let v := judge d chain bm.member
      let nextChain := extend chain bm.member v
      let nextNonEmpty := batchNonEmpty || decide (v = .accept)
      let nextDeferred := if v = .defer then bm.member.journal :: deferredJs else deferredJs
      (bm.member, v) :: admitBounded d nextNonEmpty nextChain nextDeferred rest

/-- Any member whose journal is already in `deferredJs` is deferred untouched. -/
theorem deferred_journal_defers_later_same_journal (d : Durable) (ne : Bool)
    (chain : Nat → Option Nat) (deferredJs : List Nat) (bm : BoundedMember)
    (rest : List BoundedMember) (hmem : bm.member.journal ∈ deferredJs) :
    (admitBounded d ne chain deferredJs (bm :: rest)).head? = some (bm.member, .defer) := by
  simp [admitBounded, hmem]

/-- Mutant: forgets `deferredJs` after a capacity/placement deferral. -/
def admitBoundedWithoutDeferredTracking (d : Durable) (batchNonEmpty : Bool)
    (chain : Nat → Option Nat) : List BoundedMember → List (Member × Verdict)
  | [] => []
  | bm :: rest =>
    if batchNonEmpty && !bm.fits then
      (bm.member, .defer) :: admitBoundedWithoutDeferredTracking d batchNonEmpty chain rest
    else
      let v := judge d chain bm.member
      let nextChain := extend chain bm.member v
      let nextNonEmpty := batchNonEmpty || decide (v = .accept)
      (bm.member, v) :: admitBoundedWithoutDeferredTracking d nextNonEmpty nextChain rest

/-- On `[A@1(fits), B@1(deferred by cap), B@2(fits)]`, tracking `deferred_journals`
defers `B@2` behind `B@1`, whereas the mutant without tracking falsely refuses
`B@2` with `PositionGap` against stale durable head `0`. -/
theorem mutant_no_deferred_journal_tracking_violates_fifo :
    let cohort : List BoundedMember :=
      [⟨⟨0, 1, 10⟩, true⟩, ⟨⟨1, 1, 20⟩, false⟩, ⟨⟨1, 2, 21⟩, true⟩]
    (admitBounded court false (fun _ => none) [] cohort).map Prod.snd =
        [.accept, .defer, .defer] ∧
      (admitBoundedWithoutDeferredTracking court false (fun _ => none) cohort).map Prod.snd =
        [.accept, .defer, .refuse] := by
  decide

end GroupCommitBounds
