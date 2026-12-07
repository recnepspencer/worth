-- proof-mirror: workspaces/worth-store/crates/worth-store-ordered-journal/src/cohort_queue/mod.rs:297-318 sha256:9b99a80d496ab49195d383b9c361a9e7c6732a9a6e6a426cd9c6d258b26fe3c0
-- proof-mirror: workspaces/worth-store/crates/worth-store-ordered-journal/src/cohort_queue/mod.rs:337-344 sha256:a866435c0fbb41397b5c28745f745d4869a568a77e5570b62abb9c7d7c23f65b
-- proof-mirror: workspaces/worth-store/crates/worth-store-ordered-journal/src/cohort_queue/mod.rs:362-389 sha256:2f24479345217cb60a14c51cad96d6668c450e4171b33f957de0e98e121ac314
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/group_commit/cohort.rs:120-195 sha256:d3ffbb435a30cefe8978ca3bb05af6c02d120b3918d7d40defef744a27e086fb
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/group_commit/cohort.rs:249-263 sha256:d0b2dfbb4080735932a42d4387eb8e3cbb4e1e8033ab972c15dd5cc77b4371a6
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/bundle/plan.rs:147-162 sha256:05230314cb92749e9bfd6e3131c8a216289b4065056ed6a0895037af27f0ea98
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/bundle/plan.rs:369-385 sha256:7cfb872967196bea142e06e8cc2302d2ad501321085ac61d08f791176b16b83a
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/group_commit/queued_entries.rs:49-82 sha256:325b10db41de2b620f1337934e298f5ca5460545c6efeee951d06a5a5912f9b9
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/grouping/wal_barrier/acknowledgement.rs:30-56 sha256:fb0eb68cc685c488161183eae33df7d1b7137c78d4963667bea00e092f751b16
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/grouping/wal_barrier/port/cadence.rs:19-34 sha256:139344904153dd51e7185c4df82d957708980a9b0e1cdb2a0e12abe857cca99c
/-
WAL group commit of concurrent ordered-journal bundles.

Mirrors
  workspaces/worth-store/crates/worth-store/src/physical_runtime/
    worth-store-ordered-journal/src/cohort_queue/mod.rs
        `take_cohort`                      -> `takeCohort`
        `LeaderTenure::drop`               -> `release`
    ordered_journal/publication/group_commit/cohort.rs
        `admit_members`                    -> `admitAll`
        `settle_admitted`                  -> `report`
    durability/grouping/wal_barrier/port/cadence.rs
        full-sync override                 -> `cohortFlushes`
    ordered_journal/publication/bundle/plan.rs
        in-batch predecessor / durable successor in `add_bundle` -> `judge`
        `BatchPlanner::tail_position`      -> `tailPosition`
    ordered_journal/publication/group_commit/queued_entries.rs
        `QueuedEntries::position_in`       -> `tailMember`
        `EntryPositioning::restore_queued` -> re-positioning in a later cohort
    durability/grouping/wal_barrier/acknowledgement.rs
        `WalGroupAcknowledgement::select`  -> `acknowledgement`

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
    barrier is at least every admitted member's request; with uniform
    durability it is exactly the Store's declared durability;
  * `members_report_shared_barrier`: every published member reports the
    achieved durability of the cohort's one WAL group;
  * `take_bound`, `take_head`, `take_split`, `one_shared_wal_member`,
    `admit_steps`: a cohort is a FIFO prefix of 1..maxBatch members, costs
    one step per member and one WAL member when anything is admitted;
  * `release_answers_every_taken_follower`, `release_never_strands`: a
    leader's release, normal or unwinding, answers every member it took and
    either empties the queue or promotes its head;
  * `tail_member_accepted`, `tail_cohort_all_accepted`,
    `tail_cohort_consecutive`, `tail_vector`: a tail append positioned by its
    leader against the batch the members before it built is admitted under
    any durable state and batch, so a cohort of tail appends to one journal
    commits consecutive positions from the durable head in queue order, and
    a tail append deferred to a later cohort is admitted there at that
    cohort's position; `pre_guessed_tail_conflicts` is the race the leader's
    assignment removes;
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

/-- A uniform cohort of any size requests exactly its common durability. -/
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

/-! ## The shared barrier's report -/

inductive Achieved where
  | processCrash
  | orderedCrash
  | powerLoss
  deriving Repr, DecidableEq

inductive Flush where
  | none
  | barrier
  | full
  deriving Repr, DecidableEq

def groupFlushes (interval ordinal : Nat) : Bool :=
  ordinal % interval == 0

/-- The Store floor selects both the actual flush and its reported durability. -/
def acknowledgement (floor : Durability) (barrierWeaker : Bool)
    (interval ordinal : Nat) : Flush × Achieved :=
  match floor with
  | .strictFullSync => (.full, .powerLoss)
  | .barrierSync => (.barrier, if barrierWeaker then .orderedCrash else .powerLoss)
  | .checkpointSync =>
      if groupFlushes interval ordinal then (.full, .powerLoss) else (.none, .processCrash)

/-- A full request overrides the Store floor at the same group ordinal. -/
def cohortAcknowledgement (floor : Durability) (barrierWeaker : Bool)
    (interval ordinal : Nat) (requests : List Durability) : Flush × Achieved :=
  if cohortDurability requests = .strictFullSync then (.full, .powerLoss)
  else acknowledgement floor barrierWeaker interval ordinal

def cohortFlushes (interval ordinal : Nat) (requests : List Durability) : Bool :=
  (cohortAcknowledgement .checkpointSync false interval ordinal requests).1 == .full

theorem strict_request_requires_a_full_barrier (floor : Durability) (barrierWeaker : Bool)
    (interval ordinal : Nat) (requests : List Durability) (h : Durability.strictFullSync ∈ requests) :
    cohortAcknowledgement floor barrierWeaker interval ordinal requests = (.full, .powerLoss) := by
  have rank := strictest_durability_honored requests .strictFullSync h
  cases hd : cohortDurability requests <;> simp_all [cohortAcknowledgement, durabilityRank]

theorem strict_request_overrides_checkpoint_cadence (interval ordinal : Nat)
    (requests : List Durability) (h : Durability.strictFullSync ∈ requests) :
    cohortFlushes interval ordinal requests = true := by
  simp [cohortFlushes, strict_request_requires_a_full_barrier _ _ _ _ _ h]

theorem barrier_reports_power_loss_when_it_is_not_weaker (interval ordinal : Nat) :
    acknowledgement .barrierSync false interval ordinal = (.barrier, .powerLoss) := by
  rfl

theorem weaker_barrier_reports_ordering (interval ordinal : Nat) :
    acknowledgement .barrierSync true interval ordinal = (.barrier, .orderedCrash) := by
  rfl

/-- `settle_admitted`: every admitted member shares its group's achieved durability. -/
def report (floor : Durability) (barrierWeaker : Bool) (interval ordinal : Nat)
    (members : List Durability) : List Achieved :=
  members.map fun _ => (cohortAcknowledgement floor barrierWeaker interval ordinal members).2

theorem members_report_shared_barrier (floor : Durability) (barrierWeaker : Bool)
    (interval ordinal : Nat) (members : List Durability) (a : Achieved)
    (h : a ∈ report floor barrierWeaker interval ordinal members) :
    a = (cohortAcknowledgement floor barrierWeaker interval ordinal members).2 := by
  unfold report at h
  obtain ⟨_, _, rfl⟩ := List.mem_map.mp h
  rfl

/-- Mutant: each member counts as its own WAL group. -/
def reportPerMember (interval ordinal : Nat) (members : List Nat) : List Achieved :=
  members.mapIdx fun i _ => (acknowledgement .checkpointSync false interval (ordinal + i)).2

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

/-- After the head goes in, any further member must fit the remaining byte budget. -/
theorem take_bytes_from (maxB maxBytes : Nat) (ws : List Nat) :
    ∀ (count bytes : Nat), 0 < count →
      bytes + (takeCohort maxB maxBytes count bytes ws).1.sum ≤ max bytes maxBytes := by
  induction ws with
  | nil => intro count bytes _; simpa [takeCohort] using Nat.le_max_left bytes maxBytes
  | cons b rest ih =>
    intro count bytes positive
    unfold takeCohort
    split
    · simpa using Nat.le_max_left bytes maxBytes
    · rename_i continues
      have fits : bytes + b ≤ maxBytes := by
        exact Nat.le_of_not_gt (fun exceeds => continues ⟨positive, Or.inr exceeds⟩)
      have bound := ih (count + 1) (bytes + b) (by omega)
      rw [Nat.max_eq_right fits] at bound
      have limit := Nat.le_max_right bytes maxBytes
      simp only [List.sum_cons]
      omega

/-- The byte cap holds except for the head, which must be able to lead alone. -/
theorem take_byte_bound (maxB maxBytes b : Nat) (rest : List Nat) :
    (takeCohort maxB maxBytes 0 0 (b :: rest)).1.sum ≤ max b maxBytes := by
  simpa [takeCohort] using take_bytes_from maxB maxBytes rest 1 b (by decide)

theorem an_oversized_head_rides_alone (maxB maxBytes b : Nat) (rest : List Nat)
    (oversized : maxBytes < b) :
    takeCohort maxB maxBytes 0 0 (b :: rest) = ([b], rest) := by
  cases rest with
  | nil => simp [takeCohort]
  | cons next tail =>
    have exceeds : maxBytes < b + next := by omega
    simp [takeCohort, exceeds]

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

/-- One cohort: one planning step per member, then one shared WAL member when
any member was admitted. -/
def publishCohortM (d : Durable) (cohort : List Member) : TimeM Nat :=
  ⟨if admitted (admitAll d (fun _ => none) cohort) = [] then 0 else 1, cohort.length⟩

theorem one_shared_wal_member (d : Durable) (cohort : List Member)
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
def release (q : Queue) (own : Nat) (taken : List Nat) (unwinding : Bool := false) : Queue :=
  let waiting := q.waiting.filter (· ≠ own)
  let answered := if unwinding then q.answered.filter (· ≠ own) else q.answered
  { waiting := waiting,
    answered := answered ++ taken.filter (· ≠ own),
    leading := !waiting.isEmpty,
    promoted := waiting.head? }

/-- Explicit settlement removes this ticket from the leader's unfinished
list and makes its answer available under the same queue predicate. -/
def settle (q : Queue) (taken : List Nat) (ticket : Nat) : Queue × List Nat :=
  ({ q with answered := ticket :: q.answered }, taken.filter (· ≠ ticket))

theorem settled_ticket_is_answered_and_needs_no_unwind_answer
    (q : Queue) (taken : List Nat) (ticket : Nat) :
    ticket ∈ (settle q taken ticket).1.answered ∧ ticket ∉ (settle q taken ticket).2 := by
  simp [settle]

theorem unwinding_leader_drops_its_own_answer (q : Queue) (own : Nat) (taken : List Nat) :
    own ∉ (release q own taken true).answered := by
  simp [release]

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

/-! ## Leader-assigned tail positions -/

/-- `BatchPlanner::tail_position`: a tail append takes the successor of the
batch's last entry of its journal, otherwise of the durable head. -/
def tailPosition (d : Durable) (chain : Nat → Option Nat) (j : Nat) : Nat :=
  match chain j with
  | some last => last + 1
  | none => d.head j + 1

/-- `QueuedEntries::position_in`: the member a tail append becomes once its
leader positions it against the batch built so far. -/
def tailMember (d : Durable) (chain : Nat → Option Nat) (j payload : Nat) : Member :=
  ⟨j, tailPosition d chain j, payload⟩

/-- The position check accepts a leader-positioned tail append against every
durable state and in-batch chain. The model abstracts other admission bounds. -/
theorem tail_member_accepted (d : Durable) (chain : Nat → Option Nat) (j payload : Nat) :
    judge d chain (tailMember d chain j payload) = .accept := by
  unfold judge tailMember tailPosition
  cases chain j <;> simp

/-- `admit_members` over tail appends `(journal, payload)` in queue order. -/
def admitTail (d : Durable) : (Nat → Option Nat) → List (Nat × Nat) → List (Member × Verdict)
  | _, [] => []
  | chain, (j, x) :: rest =>
    (tailMember d chain j x, judge d chain (tailMember d chain j x)) ::
      admitTail d (extend chain (tailMember d chain j x) (judge d chain (tailMember d chain j x)))
        rest

/-- Every tail append of a cohort is admitted. -/
theorem tail_cohort_all_accepted (d : Durable) :
    ∀ (ws : List (Nat × Nat)) (chain : Nat → Option Nat) (mv : Member × Verdict),
      mv ∈ admitTail d chain ws → mv.2 = .accept := by
  intro ws
  induction ws with
  | nil => intro _ _ h; simp [admitTail] at h
  | cons w rest ih =>
    intro chain mv h
    obtain ⟨j, x⟩ := w
    simp only [admitTail, List.mem_cons] at h
    rcases h with rfl | h
    · exact tail_member_accepted d chain j x
    · exact ih _ mv h

theorem tail_position_after_accept (d : Durable) (chain : Nat → Option Nat) (j x : Nat) :
    tailPosition d (extend chain (tailMember d chain j x) .accept) j =
      tailPosition d chain j + 1 := by
  simp [extend, tailMember, tailPosition, upd]

/-- One journal: a cohort of tail appends commits consecutive positions from
the batch's next position, in queue order. -/
theorem tail_positions_consecutive (d : Durable) (j : Nat) :
    ∀ (xs : List Nat) (chain : Nat → Option Nat),
      (admitTail d chain (xs.map fun x => (j, x))).map (fun mv => mv.1.position) =
        (List.range xs.length).map fun i => tailPosition d chain j + i := by
  intro xs
  induction xs with
  | nil => intro _; simp [admitTail]
  | cons x rest ih =>
    intro chain
    have step := ih (extend chain (tailMember d chain j x) .accept)
    rw [tail_position_after_accept] at step
    simp only [List.map_cons, admitTail, tail_member_accepted, List.length_cons,
      List.range_succ_eq_map, List.map_map, List.cons.injEq]
    refine ⟨by simp [tailMember], ?_⟩
    rw [step]
    apply List.map_congr_left
    intro i _
    simp only [Function.comp]
    omega

/-- From durable state alone, a cohort of `n` tail appends to journal `j`
commits positions `head + 1 .. head + n`. -/
theorem tail_cohort_consecutive (d : Durable) (j : Nat) (xs : List Nat) :
    (admitTail d (fun _ => none) (xs.map fun x => (j, x))).map (fun mv => mv.1.position) =
      (List.range xs.length).map fun i => d.head j + 1 + i := by
  simpa [tailPosition] using tail_positions_consecutive d j xs (fun _ => none)

/-- The Rust court `one_cohort_carries_sixteen_tail_appends_at_consecutive_positions_under_one_barrier`,
at four writers: all admitted at positions 1..4 in queue order. -/
theorem tail_vector :
    (admitTail court (fun _ => none) [(0, 10), (0, 11), (0, 12), (0, 13)]).map
        (fun mv => (mv.1.position, mv.2)) =
      [(1, .accept), (2, .accept), (3, .accept), (4, .accept)] := by
  decide

/-- What tail assignment removes: writers that each guess the observed head
plus one race; one appends and the others are deferred, then refused. -/
theorem pre_guessed_tail_conflicts :
    (admitAll court (fun _ => none) [⟨0, 1, 10⟩, ⟨0, 1, 11⟩, ⟨0, 1, 12⟩]).map Prod.snd =
        [.accept, .defer, .defer] ∧
      (admitAll (commitOne court ⟨0, 1, 10⟩) (fun _ => none) [⟨0, 1, 11⟩, ⟨0, 1, 12⟩]).map
        Prod.snd = [.refuse, .refuse] := by
  decide

/-- A capacity-deferred tail append planned behind a predecessor that never
committed is positioned again. Retaining position 2 would cause a gap. -/
theorem deferred_tail_repositions_after_failed_cohort :
    let emptyChain : Nat → Option Nat := fun _ => none
    let planned := extend emptyChain ⟨0, 1, 10⟩ .accept
    judge court emptyChain (tailMember court emptyChain 0 11) = .accept ∧
      judge court emptyChain (tailMember court planned 0 11) = .refuse := by
  decide

/-! ## Terminal observation of the runtime conformance court -/

def courtMember (id : Nat) : Member := ⟨if id = 2 then 1 else 0, 1, id⟩

def courtRequest (id : Nat) : Durability :=
  if id = 1 then .strictFullSync else .checkpointSync

/-- Replays the cohort against a fresh relative anchor basis, including the
deferred refusal, and checks the WAL's observed barrier and receipt order. -/
def courtObservation (arrivals : List Nat) : List String × Nat × List Nat :=
  let planned := admitAll court (fun _ => none) (arrivals.map courtMember)
  let accepted := admitted planned
  let durable := accepted.foldl commitOne court
  let cohortFull := cohortFlushes 18446744073709551615 1
    (accepted.map fun member => courtRequest member.payload)
  let answers := [0, 1, 2].map fun id =>
    match planned.find? (fun mv => mv.1.payload = id) with
    | none => "pending"
    | some (_, .accept) => if cohortFull then "full" else "written"
    | some (member, _) =>
      if judge durable (fun _ => none) member = .refuse then "conflict" else "unexpected"
  (answers, if cohortFull then 1 else 0, accepted.map Member.payload)

theorem mixed_court_reports_full_after_fifo_cas :
    courtObservation [2, 1, 0] = (["conflict", "full", "full"], 1, [2, 1]) := by
  decide

theorem refused_strict_request_does_not_promote_other_writers :
    courtObservation [0, 1, 2] = (["written", "conflict", "written"], 0, [0, 2]) := by
  decide

end GroupCommitBounds
