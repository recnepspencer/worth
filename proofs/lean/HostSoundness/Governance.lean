/-!
# What each way to move a governed branch answers to

A branch's protection names a policy: quality gates over the rows a movement
leaves, and approval rules over what a merge changes. This models each route a
principal moves a branch by, the approval tally that meets a rule, and the
bypass that sets an unmet rule or a refused gate aside on the record.

Every route answers to the gates: `a_refused_gate_is_waived_on_a_commit`. Every
route but one answers to the rules: `a_triggered_rule_is_met_or_waived_on_a_commit`
says a rule the change triggers is met by approvers who count, or set aside by a
principal holding its bypass and named on the commit. The one is a program
transition, which migrates the branch to the program's next version under a
right of its own. It asks no approval and its commit does not say one was
missing: `a_transition_never_names_a_rule`.
-/

/- Assumptions & Code-Path Map
SignedPlan::prepare and ActionRun::admit demand the action even on a
branch bypass. The exact challenge and edits identify the signed proposal.
Tx::spend_fresh_auth and Submission::decide fence the earlier deadline.
The store supplies intact WAL prefixes. Effects project one ticket's
installation, excluding later unrelated moves. Signed.examples exercises
joint, action-only, bypass, stale and stationary cases. Mutants remove
the action, extend the deadline, split the frame or release hidden history.
Session::signed_merge_status observes only the eligible receipt projection.
Storage hardware, identity issuance and the gate bodies are outside this model.
System guarantee: `a_triggered_rule_is_met_or_waived_on_a_commit`,
`a_refused_gate_is_waived_on_a_commit`, `a_policy_with_rules_closes_direct_routes`,
`satisfied_iff_met`, `an_action_is_met_or_waived`, `a_recorded_approver_counted`,
`a_waiver_names_what_stood_unmet`, `the_seal_decides`,
`an_elevation_lapses` and `an_elevation_never_approves`. What a transition does
not answer to: `a_transition_asks_nothing_of_protection_or_rules`,
`a_transition_never_names_a_rule` and `a_transition_lands_an_unmet_rule`.

Assumptions:
  A1 Gates and rules of one policy share one namespace of ids, refused at
     declaration otherwise: `check_policy`
     (crates/worth-query-decl/src/program/policy.rs). Hypothesis `OneNamespace`;
     `a_shared_id_waives_the_wrong_rule` and `a_gate_sharing_an_id_names_a_rule`
     are what its two halves keep out.
  A2 A principal-bound replay, adoption, undo or redo and a principal-bound
     commit all ask for the direct-write right under the protection the policy
     enforces: `BranchPolicyDecl::enforced`
     (crates/worth-schema/src/policy.rs), called by
     crates/worth-relational/src/commit/authorized.rs and
     crates/worth-home/src/rewind.rs. `the_recorded_protection_alone_leaks` is
     the defect of reading the recorded row instead.
  A3 An approver is asked to read every touched row at the target and at the
     source, and is judged active at both: `counting`
     (crates/worth-authz/src/governance/quorum.rs). One fact here, `reads`.
     Which grants give a right is RebacReachability.lean's; denies are folded
     before `holds`.
  A4 A grant that decided a seal and is revoked before the publication refuses
     it: the fence, PostureSoundness.lean. So the facts here are the facts at
     the seal.
  A5 A change unbound to any principal is the embedding program's own act. It
     answers to the gates, not to protection; crates/worth-query-host binds a
     principal to every session. Of the routes a principal takes, only a program
     transition skips protection: its row in
     crates/worth-relational/src/lifecycle/commit_table.rs (`ProgramTransition`)
     is the one that checks a principal and no protection. That is a deliberate
     trust in whoever holds the right the schema declares for it, modeled as
     `migrate`. A keyed run and a fired schedule are the route `commit`.
  A6 Approvals are recorded against one exact plan digest, so a changed source
     or resolution has none: crates/worth-home/src/approval.rs. `approvers`
     is who approved this plan.

Modeled Rust paths:
  - crates/worth-authz/src/governance/quorum.rs (`satisfied`, `thresholds`,
    `assess`, `counting`, `tally`, `require_quorum`)
  - crates/worth-authz/src/kernel/tally.rs (`approval_holds`, `quorum_tally`)
  - crates/worth-relational/src/commit/governed.rs (`with_bypass`,
    `check_policy`, `decide_action_quorum`)
  - crates/worth-home/src/merge_gate.rs (`admit_merge`, `admit_on_head`)
  - crates/worth-home/src/merge_policy.rs (`lands_by_commit`, `triggered`)
  - crates/worth-home/src/rewind.rs (`rewind_admits`)
  - crates/worth-home/src/transition.rs (`with_program_transition`,
    `authorize_transition`)
  - crates/worth-home/src/break_glass.rs (`confined`)

Unmodeled Rust paths:
  - Group-scoped clauses, `AllDistinct` and a branch's stored group
    thresholds: an approver qualifies for a group clause as for an `atLeast`
    clause on approve, and how distinct signers share slots is
    proofs/lean/authz/QuorumAllocation.lean. The identities linked to an
    author are authors here too (`excludes`,
    crates/worth-authz/src/governance/quorum.rs); these facts link none.
  - The merging principal's own rights on both branches and every row, and the
    protection's named distinct approver: crates/worth-authz/src/governance/merge.rs.
  - How a gate computes its verdict, including the rows a change touches
    and the home clock. The model takes the verdict as input. In Rust,
    `check_gate_time` (crates/worth-home/src/gate_disclosure.rs) checks
    again when the publication sample differs from the one at seal or
    preview. Only bypasses already recorded at seal can stand. See
    crates/worth-home/tests/suite/group_publication/time.rs and
    crates/worth-query-open/tests/suite/gate_expiry.rs for clock advances
    between decisions, including a queued write and a staged preview.
  - A tag or a bookmark moves no branch head; the rights it takes are
    crates/worth-home/src/tags.rs's.

Conformance: crates/worth-home/tests/suite/governance_vectors.rs replays
`approvalVector` and `gateVector` through production homes, one home for every
cell; crates/worth-home/tests/suite/governance_vectors/transitions.rs replays
`transitionVector` the same way; courts/dst-court/tests/suite/approval_revocation.rs races a revocation
against the merge its approval would have admitted.

Rust witnesses:
  crates/worth-home/tests/suite/group_publication/time.rs::a_system_commit_waiting_after_seal_must_pass_its_gate_at_the_writers_instant
  crates/worth-query-open/tests/suite/gate_expiry.rs::a_preview_sealed_before_expiry_cannot_publish_at_the_deadline_or_consume_its_key
  crates/worth-home/tests/suite/governance_vectors.rs::every_route_answers_to_an_approval_rule_as_the_lean_model_says
  crates/worth-home/tests/suite/governance_vectors.rs::every_route_answers_to_a_gate_as_the_lean_model_says
  crates/worth-home/tests/suite/governance_vectors/transitions.rs::a_transition_answers_to_its_own_right_and_the_gates_as_the_lean_model_says
  courts/dst-court/tests/suite/approval_revocation.rs::a_quorum_counts_only_approvals_standing_when_it_lands
  crates/worth-query-open/tests/suite/approved_publication/signed_merge.rs::two_teams_release_once
-/

namespace Governance

/-! ## Who holds what, at one instant -/

def approve : Nat := 0
def breakGlass : Nat := 1
/-- Protect, fork and delete, whose effects outlast the right to them. -/
def lasting : List Nat := [approve, breakGlass, 2, 3, 4]

structure Grant where
  who : Nat
  ability : Nat
  starts : Nat := 0
  ends : Option Nat := none
  deriving DecidableEq

structure Facts where
  now : Nat
  grants : List Grant
  active : Nat → Bool
  /-- Reads every row the change touches, at the target and at the source. -/
  reads : Nat → Bool

def Grant.live (g : Grant) (now : Nat) : Bool :=
  decide (g.starts ≤ now) && g.ends.all (decide <| now < ·)

def Facts.holds (f : Facts) (who ability : Nat) : Bool :=
  f.grants.any fun g => g.who == who && g.ability == ability && g.live f.now

/-! ## Approval rules and their tally -/

inductive Quorum where
  | all (clauses : List Quorum)
  | any (clauses : List Quorum)
  | atLeast (count ability : Nat) (apart : Bool)

/-- What the approvals are of, and who gave them. -/
structure Subject where
  lander : Nat
  /-- A merge sets its lander's own approval aside; an action does not. -/
  merge : Bool
  /-- `none` when some carried commit names no author. -/
  authors : Option (List Nat)
  approvers : List Nat

/-- The approvers who count at all. -/
def counted (f : Facts) (s : Subject) : List Nat :=
  s.approvers.filter fun p => !(s.merge && p == s.lander) && f.active p && f.reads p

/-- Whether `p` answers a clause; `none` when that turns on unknown authors. -/
def answers (f : Facts) (s : Subject) (ability : Nat) (apart : Bool) (p : Nat) : Option Bool :=
  if f.holds p ability then
    if apart then s.authors.map fun authors => !authors.contains p else some true
  else some false

def tally (needed : Nat) (verdicts : List (Option Bool)) : Option Bool :=
  if needed ≤ verdicts.count (some true) then some true
  else if verdicts.contains none then none
  else some false

def both : Option Bool → Option Bool → Option Bool
  | some false, _ | _, some false => some false
  | some true, some true => some true
  | _, _ => none

def either : Option Bool → Option Bool → Option Bool
  | some true, _ | _, some true => some true
  | some false, some false => some false
  | _, _ => none

mutual
def satisfied (f : Facts) (s : Subject) : Quorum → Option Bool
  | .all clauses => satisfiedAll f s clauses
  | .any clauses => satisfiedAny f s clauses
  | .atLeast needed ability apart =>
    tally needed ((counted f s).map (answers f s ability apart))

def satisfiedAll (f : Facts) (s : Subject) : List Quorum → Option Bool
  | [] => some true
  | q :: qs => both (satisfied f s q) (satisfiedAll f s qs)

def satisfiedAny (f : Facts) (s : Subject) : List Quorum → Option Bool
  | [] => some false
  | q :: qs => either (satisfied f s q) (satisfiedAny f s qs)
end

/-- What an approval must be to count toward a clause, said once, plainly. -/
structure Qualified (f : Facts) (s : Subject) (ability : Nat) (apart : Bool) (p : Nat) : Prop where
  approved : p ∈ s.approvers
  notLander : s.merge = true → p ≠ s.lander
  active : f.active p = true
  reads : f.reads p = true
  holds : f.holds p ability = true
  notAuthor : apart = true → ∃ authors, s.authors = some authors ∧ p ∉ authors

mutual
def Met (f : Facts) (s : Subject) : Quorum → Prop
  | .all clauses => MetAll f s clauses
  | .any clauses => MetAny f s clauses
  | .atLeast needed ability apart =>
    ∃ who : List Nat, who.Nodup ∧ needed ≤ who.length ∧
      ∀ p ∈ who, Qualified f s ability apart p

def MetAll (f : Facts) (s : Subject) : List Quorum → Prop
  | [] => True
  | q :: qs => Met f s q ∧ MetAll f s qs

def MetAny (f : Facts) (s : Subject) : List Quorum → Prop
  | [] => False
  | q :: qs => Met f s q ∨ MetAny f s qs
end

theorem both_true {a b : Option Bool} : both a b = some true ↔ a = some true ∧ b = some true := by
  rcases a with _ | _ | _ <;> rcases b with _ | _ | _ <;> simp [both]

theorem either_true {a b : Option Bool} :
    either a b = some true ↔ a = some true ∨ b = some true := by
  rcases a with _ | _ | _ <;> rcases b with _ | _ | _ <;> simp [either]

theorem nodup_length_le {a : List Nat} (distinct : a.Nodup) :
    ∀ {b : List Nat}, (∀ x ∈ a, x ∈ b) → a.length ≤ b.length := by
  induction a with
  | nil => intro b _; simp
  | cons x xs ih =>
    intro b inside
    have ⟨fresh, rest⟩ := List.nodup_cons.mp distinct
    have here : x ∈ b := inside x (by simp)
    have fits := ih rest (b := b.erase x) fun y hy =>
      (List.mem_erase_of_ne (by rintro rfl; exact fresh hy)).mpr (inside y (by simp [hy]))
    have room : 0 < b.length := List.length_pos_of_mem here
    simp only [List.length_erase_of_mem here, List.length_cons] at fits ⊢
    omega

theorem tally_true {needed : Nat} {verdicts : List (Option Bool)} :
    tally needed verdicts = some true ↔ needed ≤ verdicts.count (some true) := by
  unfold tally
  split
  · simp [*]
  · split <;> simp [*]

theorem answers_iff {f : Facts} {s : Subject} {ability p : Nat} {apart : Bool} :
    (p ∈ counted f s ∧ answers f s ability apart p = some true) ↔
      Qualified f s ability apart p := by
  constructor
  · rintro ⟨counts, yes⟩
    simp only [counted, List.mem_filter, Bool.and_eq_true, Bool.not_eq_true', Bool.and_eq_false_iff,
      beq_eq_false_iff_ne] at counts
    obtain ⟨approved, ⟨lander, active⟩, reads⟩ := counts
    unfold answers at yes
    split at yes
    · rename_i holds
      refine ⟨approved, fun merging => ?_, active, reads, holds, fun separate => ?_⟩
      · rcases lander with no | ne
        · simp [merging] at no
        · exact ne
      · simp only [separate, ↓reduceIte, Option.map_eq_some_iff, Bool.not_eq_true'] at yes
        obtain ⟨authors, known, out⟩ := yes
        exact ⟨authors, known, by simpa using out⟩
    · simp at yes
  · rintro ⟨approved, lander, active, reads, holds, author⟩
    constructor
    · simp only [counted, List.mem_filter, Bool.and_eq_true, Bool.not_eq_true',
        Bool.and_eq_false_iff, beq_eq_false_iff_ne]
      refine ⟨approved, ⟨?_, active⟩, reads⟩
      cases merging : s.merge
      · exact .inl rfl
      · exact .inr (lander merging)
    · simp only [answers, holds, ↓reduceIte]
      cases apart
      · rfl
      · obtain ⟨authors, known, out⟩ := author rfl
        simp [known, out]

theorem clause_met {f : Facts} {s : Subject} (once : s.approvers.Nodup)
    (needed ability : Nat) (apart : Bool) :
    satisfied f s (.atLeast needed ability apart) = some true ↔
      Met f s (.atLeast needed ability apart) := by
  simp only [satisfied, Met, tally_true]
  let yes := (counted f s).filter fun p => answers f s ability apart p == some true
  have size : ((counted f s).map (answers f s ability apart)).count (some true) = yes.length := by
    rw [List.count, List.countP_map, List.countP_eq_length_filter]; rfl
  rw [size]
  constructor
  · intro enough
    refine ⟨yes, (once.sublist List.filter_sublist).sublist List.filter_sublist, enough, ?_⟩
    intro p hp
    simp only [yes, List.mem_filter, beq_iff_eq] at hp
    exact answers_iff.mp hp
  · rintro ⟨who, distinct, enough, good⟩
    refine Nat.le_trans enough (nodup_length_le distinct fun p hp => ?_)
    simp only [yes, List.mem_filter, beq_iff_eq]
    exact answers_iff.mpr (good p hp)

mutual
/-- The tally says yes exactly when enough different approvers qualify. -/
theorem satisfied_iff_met {f : Facts} {s : Subject} (once : s.approvers.Nodup) :
    ∀ q : Quorum, satisfied f s q = some true ↔ Met f s q
  | .all clauses => by simpa only [satisfied, Met] using satisfied_all_iff once clauses
  | .any clauses => by simpa only [satisfied, Met] using satisfied_any_iff once clauses
  | .atLeast needed ability apart => clause_met once needed ability apart

theorem satisfied_all_iff {f : Facts} {s : Subject} (once : s.approvers.Nodup) :
    ∀ qs : List Quorum, satisfiedAll f s qs = some true ↔ MetAll f s qs
  | [] => by simp [satisfiedAll, MetAll]
  | q :: qs => by
    simp only [satisfiedAll, MetAll, both_true, satisfied_iff_met once q,
      satisfied_all_iff once qs]

theorem satisfied_any_iff {f : Facts} {s : Subject} (once : s.approvers.Nodup) :
    ∀ qs : List Quorum, satisfiedAny f s qs = some true ↔ MetAny f s qs
  | [] => by simp [satisfiedAny, MetAny]
  | q :: qs => by
    simp only [satisfiedAny, MetAny, either_true, satisfied_iff_met once q,
      satisfied_any_iff once qs]
end

/-! ## Policies, and what a movement answers to -/

structure Rule where
  id : Nat
  quorum : Quorum
  bypass : Option Nat := none

structure Gate where
  id : Nat
  bypass : Option Nat := none

structure Policy where
  gates : List Gate
  rules : List Rule

structure Change where
  /-- The rules the rows it carries trigger, by id. -/
  triggers : Nat → Bool
  /-- The gates the rows it leaves fail, by id. -/
  fails : Nat → Bool
  /-- It changed a field only a merge decides. -/
  manual : Bool := false

inductive Refusal where
  | directWrites
  | unmet (rule : Nat)
  | authorsUnknown
  | repeated
  | gate (id : Nat)
  | mayNotMigrate
  | unsettled
  deriving DecidableEq

deriving instance DecidableEq for Except

/-- What a movement did, and what its commit says stood behind it. -/
structure Landing where
  moved : Bool
  commit : Bool
  approvers : List Nat
  bypassed : List Nat
  deriving DecidableEq

structure World where
  /-- The protection row forbids direct writes. -/
  recorded : Bool
  policy : Policy
  change : Change
  facts : Facts
  subject : Subject
  /-- The approval a declared action asks of the commit it makes. -/
  action : Option Rule := none

/-- The protection the policy enforces, whatever was recorded. -/
def closed (w : World) : Bool := w.recorded || !w.policy.rules.isEmpty

def mayBypass (f : Facts) (s : Subject) : Option Nat → Bool
  | none => false
  | some ability => f.active s.lander && f.holds s.lander ability

/-- One pass over the demanded rules: the first that does not hold refuses. -/
def judge (f : Facts) (s : Subject) : List Rule → Except Refusal Unit
  | [] => .ok ()
  | r :: rs => match satisfied f s r.quorum with
    | some true => judge f s rs
    | some false => .error (.unmet r.id)
    | none => .error .authorsUnknown

/-- Judge again without each unmet rule its lander may set aside. Answers the
rules that stood and the ids set aside. -/
def settle (f : Facts) (s : Subject) :
    Nat → List Rule → List Nat → Except Refusal (List Rule × List Nat)
  | 0, _, _ => .error .unsettled
  | fuel + 1, demanded, waived => match judge f s demanded with
    | .ok _ => .ok (demanded, waived)
    | .error (.unmet id) =>
      if mayBypass f s ((demanded.find? (·.id == id)).bind (·.bypass)) then
        settle f s fuel (demanded.filter (·.id != id)) (waived ++ [id])
      else .error (.unmet id)
    | .error other => .error other

mutual
/-- Whether one approver answers some clause of a quorum. -/
def answersSome (f : Facts) (s : Subject) (p : Nat) : Quorum → Bool
  | .all clauses | .any clauses => answersSomeOf f s p clauses
  | .atLeast _ ability apart => answers f s ability apart p == some true

def answersSomeOf (f : Facts) (s : Subject) (p : Nat) : List Quorum → Bool
  | [] => false
  | q :: qs => answersSome f s p q || answersSomeOf f s p qs
end

/-- The approvers a commit records: each who counted toward a rule that stood. -/
def recordedApprovers (f : Facts) (s : Subject) (stood : List Rule) : List Nat :=
  (counted f s).filter fun p => stood.any fun r => answersSome f s p r.quorum

/-- The gates over the rows left. A movement making no commit has nowhere to
record a bypass, so it gets none. -/
def passGates (w : World) (onCommit : Bool) : List Gate → Except Refusal (List Nat)
  | [] => .ok []
  | g :: gs =>
    if w.change.fails g.id then
      if onCommit && mayBypass w.facts w.subject g.bypass then
        (passGates w onCommit gs).map (g.id :: ·)
      else .error (.gate g.id)
    else passGates w onCommit gs

/-- Land a commit answering to `demanded`, then to the policy's gates. -/
def landCommit (w : World) (s : Subject) (demanded : List Rule) : Except Refusal Landing :=
  if s.approvers.Nodup then
    match settle w.facts s (demanded.length + 1) demanded [] with
    | .error e => .error e
    | .ok (stood, waived) => match passGates w true w.policy.gates with
      | .error e => .error e
      | .ok gates => .ok ⟨true, true, recordedApprovers w.facts s stood, waived ++ gates⟩
  else .error .repeated

def demanded (w : World) : List Rule := w.policy.rules.filter (w.change.triggers ·.id)

/-- A merge whose source already holds the head may just move the head, unless
a commit must record what it decided. -/
def landsByCommit (w : World) : Bool := w.change.manual || !(demanded w).isEmpty

/-- A movement that makes no commit: a fast-forward, an undo, a redo. -/
def moveHead (w : World) : Except Refusal Landing :=
  match passGates w false w.policy.gates with
  | .error e => .error e
  | .ok _ => .ok ⟨true, false, [], []⟩

/-- The right the schema declares for moving a branch to the next version. -/
def migrate : Nat := 6

inductive Route where
  | commit | cherryPick | revert | reapply | adopt | rewind | merge | fastForward | transition
  | bookmark
  deriving DecidableEq

def Route.merges : Route → Bool
  | .merge | .fastForward => true
  | _ => false

/-- Whose approvals count, and whether the lander's own does. -/
def judgedAs (route : Route) (w : World) : Subject := { w.subject with merge := route.merges }

/-- The approvals a route's commit answers to. -/
def asked (route : Route) (w : World) : List Rule :=
  if route = .transition then []
  else if route.merges then demanded w else w.action.toList

def land (route : Route) (w : World) : Except Refusal Landing :=
  let byCommit := landCommit w (judgedAs route w) (asked route w)
  match route with
  | .bookmark => .ok ⟨false, false, [], []⟩
  | .merge => byCommit
  | .fastForward => if landsByCommit w then byCommit else moveHead w
  | .rewind => if closed w then .error .directWrites else moveHead w
  | .transition =>
    if w.facts.active w.subject.lander && w.facts.holds w.subject.lander migrate then byCommit
    else .error .mayNotMigrate
  | .commit | .cherryPick | .revert | .reapply | .adopt =>
    if closed w then .error .directWrites else byCommit

/-- A landing is admitted as it opens and judged again, whole, as it seals. -/
def publish (route : Route) (w : World) (opened : Facts) : Except Refusal Landing :=
  match land route { w with facts := opened } with
  | .error e => .error e
  | .ok _ => land route w

/-! ## Breaking glass -/

/-- The longest an elevation lasts: one day, in seconds. -/
def longest : Nat := 86400

/-- Grant `who` rights for `ttl`, if it may break glass and none of them
outlasts the grant. -/
def elevate (f : Facts) (who : Nat) (rights : List Nat) (ttl : Nat) : Option Facts :=
  if f.active who && f.holds who breakGlass && rights.all (fun a => !lasting.contains a) &&
      decide (0 < ttl) && decide (ttl ≤ longest) then
    some { f with grants := f.grants ++ rights.map (⟨who, ·, f.now, some (f.now + ttl)⟩) }
  else none

/-! ## What holds of every route -/

def OneNamespace (w : World) : Prop :=
  (w.policy.gates.map (·.id) ++ w.policy.rules.map (·.id)).Nodup

theorem judge_ok {f : Facts} {s : Subject} {rules : List Rule} (ok : judge f s rules = .ok ()) :
    ∀ r ∈ rules, satisfied f s r.quorum = some true := by
  induction rules with
  | nil => simp
  | cons r rs ih =>
    unfold judge at ok
    split at ok
    · rename_i yes
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact yes
      · exact ih ok x hx
    · simp at ok
    · simp at ok

theorem judge_unmet {f : Facts} {s : Subject} {rules : List Rule} {id : Nat}
    (no : judge f s rules = .error (.unmet id)) :
    ∃ r ∈ rules, r.id = id ∧ satisfied f s r.quorum = some false := by
  induction rules with
  | nil => simp [judge] at no
  | cons r rs ih =>
    unfold judge at no
    split at no
    · obtain ⟨x, hx, rest⟩ := ih no
      exact ⟨x, by simp [hx], rest⟩
    · rename_i fails
      exact ⟨r, by simp, by simpa using no, fails⟩
    · simp at no

/-- A rule set aside by a principal holding its bypass, named in `bypassed`. -/
def Waived (f : Facts) (s : Subject) (bypass : Option Nat) (id : Nat) (bypassed : List Nat) : Prop :=
  id ∈ bypassed ∧ ∃ ability, bypass = some ability ∧ f.holds s.lander ability = true

theorem may_bypass_holds {f : Facts} {s : Subject} {bypass : Option Nat}
    (may : mayBypass f s bypass = true) :
    ∃ ability, bypass = some ability ∧ f.holds s.lander ability = true := by
  cases bypass with
  | none => simp [mayBypass] at may
  | some ability =>
    simp only [mayBypass, Bool.and_eq_true] at may
    exact ⟨ability, rfl, may.2⟩

theorem one_rule_per_id {rules : List Rule} (ids : (rules.map (·.id)).Nodup) {a b : Rule}
    (ha : a ∈ rules) (hb : b ∈ rules) (same : a.id = b.id) : a = b := by
  induction rules with
  | nil => simp at ha
  | cons r rs ih =>
    simp only [List.map_cons, List.nodup_cons, List.mem_map, not_exists, not_and] at ids
    rcases List.mem_cons.mp ha with isA | ha <;> rcases List.mem_cons.mp hb with isB | hb
    · rw [isA, isB]
    · exact absurd (isA ▸ same).symm (ids.1 b hb)
    · exact absurd (isB ▸ same) (ids.1 a ha)
    · exact ih ids.2 ha hb

theorem settle_sound {f : Facts} {s : Subject} :
    ∀ (fuel : Nat) (rules : List Rule) (before : List Nat) {stood : List Rule} {waived : List Nat},
      (rules.map (·.id)).Nodup → settle f s fuel rules before = .ok (stood, waived) →
      (∀ id ∈ before, id ∈ waived) ∧
      (∀ r ∈ rules, satisfied f s r.quorum = some true ∨ Waived f s r.bypass r.id waived) ∧
      (∀ id ∈ waived, id ∈ before ∨
        ∃ r ∈ rules, r.id = id ∧ satisfied f s r.quorum = some false)
  | 0, _, _, _, _ => by simp [settle]
  | fuel + 1, rules, before, stood, waived => by
    intro ids ok
    unfold settle at ok
    split at ok
    · rename_i judged
      simp only [Except.ok.injEq, Prod.mk.injEq] at ok
      obtain ⟨-, rfl⟩ := ok
      exact ⟨fun _ h => h, fun r hr => .inl (judge_ok judged r hr), fun _ h => .inl h⟩
    · rename_i id unmet
      split at ok
      · rename_i may
        obtain ⟨first, inRules, rfl, failed⟩ := judge_unmet unmet
        have found : rules.find? (·.id == first.id) = some first := by
          cases look : rules.find? (·.id == first.id) with
          | none => simpa using List.find?_eq_none.mp look first inRules
          | some other =>
            have same : other.id = first.id := by simpa using List.find?_some look
            rw [one_rule_per_id ids (List.mem_of_find?_eq_some look) inRules same]
        rw [found] at may
        obtain ⟨kept, rest, only⟩ := settle_sound fuel _ _
          (ids.sublist (List.filter_sublist.map _)) ok
        refine ⟨fun x hx => kept x (by simp [hx]), fun r hr => ?_, fun x hx => ?_⟩
        · by_cases same : r.id = first.id
          · rw [one_rule_per_id ids hr inRules same]
            exact .inr ⟨kept _ (by simp), may_bypass_holds (by simpa using may)⟩
          · exact rest r (by simp [hr, same])
        · rcases only x hx with old | ⟨r, hr, at_, no⟩
          · rcases List.mem_append.mp old with old | new
            · exact .inl old
            · exact .inr ⟨first, inRules, by simpa using (List.mem_singleton.mp new).symm, failed⟩
          · exact .inr ⟨r, (List.mem_filter.mp hr).1, at_, no⟩
      · simp at ok
    · simp at ok

theorem judge_settles {f : Facts} {s : Subject} :
    ∀ rules : List Rule, judge f s rules ≠ .error .unsettled
  | [] => by simp [judge]
  | r :: rs => by
    unfold judge
    split
    · exact judge_settles rs
    · simp
    · simp

/-- The loop ends of itself: each pass drops a rule, so it never runs out. -/
theorem settle_settles {f : Facts} {s : Subject} :
    ∀ (fuel : Nat) (rules : List Rule) (before : List Nat), rules.length < fuel →
      settle f s fuel rules before ≠ .error .unsettled
  | 0, _, _, short => by omega
  | fuel + 1, rules, before, short => by
    unfold settle
    split
    · simp
    · rename_i id unmet
      split
      · obtain ⟨first, inRules, rfl, -⟩ := judge_unmet unmet
        refine settle_settles fuel _ _ ?_
        have fewer : (rules.filter (·.id != first.id)).length < rules.length := by
          refine Nat.lt_of_le_of_ne (List.length_filter_le ..) fun same => ?_
          have whole := List.length_filter_eq_length_iff.mp same first inRules
          simp at whole
        omega
      · simp
    · rename_i other _ refused
      intro same
      exact judge_settles rules (by simpa [show other = .unsettled by simpa using same] using refused)

theorem gates_sound {w : World} {onCommit : Bool} :
    ∀ {gates : List Gate} {waived : List Nat}, passGates w onCommit gates = .ok waived →
      (∀ g ∈ gates, w.change.fails g.id = true →
        onCommit = true ∧ Waived w.facts w.subject g.bypass g.id waived) ∧
      (∀ id ∈ waived, ∃ g ∈ gates, g.id = id ∧ w.change.fails id = true)
  | [], waived => by
    intro ok
    simp only [passGates, Except.ok.injEq] at ok
    subst ok; simp
  | g :: gs, waived => by
    intro ok
    unfold passGates at ok
    split at ok
    · rename_i fails
      split at ok
      · rename_i may
        simp only [Bool.and_eq_true] at may
        cases rest : passGates w onCommit gs with
        | error e => simp [rest, Except.map] at ok
        | ok later =>
          simp only [rest, Except.map, Except.ok.injEq] at ok
          subst ok
          obtain ⟨each, only⟩ := gates_sound rest
          refine ⟨fun x hx failed => ?_, fun id hid => ?_⟩
          · rcases List.mem_cons.mp hx with rfl | hx
            · exact ⟨may.1, by simp, may_bypass_holds may.2⟩
            · obtain ⟨on, named, held⟩ := each x hx failed
              exact ⟨on, by simp [named], held⟩
          · rcases List.mem_cons.mp hid with rfl | hid
            · exact ⟨g, by simp, rfl, fails⟩
            · obtain ⟨x, hx, rest⟩ := only id hid
              exact ⟨x, by simp [hx], rest⟩
      · simp at ok
    · rename_i holds
      obtain ⟨each, only⟩ := gates_sound ok
      refine ⟨fun x hx failed => ?_, fun id hid => ?_⟩
      · rcases List.mem_cons.mp hx with rfl | hx
        · exact absurd failed holds
        · exact each x hx failed
      · obtain ⟨x, hx, rest⟩ := only id hid
        exact ⟨x, by simp [hx], rest⟩

/-! ## Every route -/

theorem commit_sound {w : World} {s : Subject} {rules : List Rule} {l : Landing}
    (lander : s.lander = w.subject.lander) (ids : (rules.map (·.id)).Nodup)
    (ok : landCommit w s rules = .ok l) :
    s.approvers.Nodup ∧ l.commit = true ∧
      (∀ r ∈ rules, Met w.facts s r.quorum ∨ Waived w.facts w.subject r.bypass r.id l.bypassed) ∧
      (∀ g ∈ w.policy.gates, w.change.fails g.id = true →
        Waived w.facts w.subject g.bypass g.id l.bypassed) ∧
      (∀ p ∈ l.approvers, p ∈ counted w.facts s) ∧
      (∀ id ∈ l.bypassed,
        (∃ r ∈ rules, r.id = id ∧ satisfied w.facts s r.quorum = some false) ∨
        ∃ g ∈ w.policy.gates, g.id = id ∧ w.change.fails id = true) := by
  unfold landCommit at ok
  split at ok
  · rename_i once
    split at ok
    · simp at ok
    · rename_i stood waived settled
      split at ok
      · simp at ok
      · rename_i gates passed
        simp only [Except.ok.injEq] at ok
        subst ok
        obtain ⟨-, each, only⟩ := settle_sound _ _ _ ids settled
        obtain ⟨gate, gateOnly⟩ := gates_sound passed
        refine ⟨once, rfl, fun r hr => ?_, fun g hg failed => ?_, fun p hp => ?_, fun id hid => ?_⟩
        · rcases each r hr with yes | ⟨named, ability, by_, held⟩
          · exact .inl ((satisfied_iff_met once _).mp yes)
          · exact .inr ⟨by simp [named], ability, by_, lander ▸ held⟩
        · obtain ⟨-, named, held⟩ := gate g hg failed
          exact ⟨by simp [named], held⟩
        · exact (List.mem_filter.mp hp).1
        · rcases List.mem_append.mp hid with rule | gate
          · rcases only id rule with none | some_
            · simp at none
            · exact .inl some_
          · exact .inr (gateOnly id gate)
  · simp at ok

theorem head_sound {w : World} {l : Landing} (ok : moveHead w = .ok l) :
    l = ⟨true, false, [], []⟩ ∧ ∀ g ∈ w.policy.gates, w.change.fails g.id = false := by
  unfold moveHead at ok
  split at ok
  · simp at ok
  · rename_i passed
    refine ⟨by simpa using ok.symm, fun g hg => ?_⟩
    cases failed : w.change.fails g.id
    · rfl
    · simpa using ((gates_sound passed).1 g hg failed).1

theorem demanded_ids {w : World} (names : OneNamespace w) : ((demanded w).map (·.id)).Nodup :=
  (List.nodup_append.mp names).2.1.sublist (List.filter_sublist.map _)

/-- Only a merge carries approvals, so a policy with any rule closes every
other route but a transition, whatever protection was recorded. -/
theorem a_policy_with_rules_closes_direct_routes (w : World) (rules : w.policy.rules ≠ []) :
    ∀ route : Route, route.merges = false → route ≠ .bookmark → route ≠ .transition →
      land route w = .error .directWrites := by
  have shut : closed w = true := by simp [closed, rules]
  intro route; cases route <;> simp [land, shut, Route.merges]

/-- A landing either made the commit its route answers for, or moved at most
the head, past every gate and setting nothing aside. -/
theorem landings {w : World} {route : Route} {l : Landing} (landed : land route w = .ok l) :
    landCommit w (judgedAs route w) (asked route w) = .ok l ∨
      (l.commit = false ∧ l.approvers = [] ∧ l.bypassed = [] ∧
        (l.moved = true → (route = .fastForward → landsByCommit w = false) ∧
          ∀ g ∈ w.policy.gates, w.change.fails g.id = false)) := by
  have viaHead (ok : moveHead w = .ok l) : l.commit = false ∧ l.approvers = [] ∧
      l.bypassed = [] ∧ ∀ g ∈ w.policy.gates, w.change.fails g.id = false := by
    obtain ⟨rfl, gates⟩ := head_sound ok
    exact ⟨rfl, rfl, rfl, gates⟩
  cases route <;> simp only [land] at landed
  case bookmark =>
    simp only [Except.ok.injEq] at landed
    subst landed; exact .inr (by simp)
  case merge => exact .inl landed
  case fastForward =>
    split at landed
    · exact .inl landed
    · rename_i head
      obtain ⟨commit, who, set, gates⟩ := viaHead landed
      exact .inr ⟨commit, who, set, fun _ => ⟨fun _ => by simpa using head, gates⟩⟩
  case rewind =>
    split at landed
    · simp at landed
    · obtain ⟨commit, who, set, gates⟩ := viaHead landed
      exact .inr ⟨commit, who, set, fun _ => ⟨by simp, gates⟩⟩
  case transition =>
    split at landed
    · exact .inl landed
    · simp at landed
  all_goals
    split at landed
    · simp at landed
    · exact .inl landed

theorem asked_ids {w : World} (names : OneNamespace w) (route : Route) :
    ((asked route w).map (·.id)).Nodup := by
  unfold asked
  split
  · simp
  · split
    · exact demanded_ids names
    · cases w.action <;> simp

/-- **Approvals.** Whichever route but a transition moves the branch, a rule the
change triggers is met by approvers who count now, or set aside by a lander
holding its bypass now and named on the commit. -/
theorem a_triggered_rule_is_met_or_waived_on_a_commit {w : World} (names : OneNamespace w)
    {route : Route} (lands : route ≠ .transition) {l : Landing}
    (landed : land route w = .ok l) (moved : l.moved = true) :
    ∀ r ∈ w.policy.rules, w.change.triggers r.id = true →
      route.merges = true ∧ l.commit = true ∧
        (Met w.facts (judgedAs route w) r.quorum ∨
          Waived w.facts w.subject r.bypass r.id l.bypassed) := by
  intro r hr triggered
  have wanted : r ∈ demanded w := List.mem_filter.mpr ⟨hr, triggered⟩
  have merges : route.merges = true := by
    cases merges : route.merges
    · by_cases mark : route = .bookmark
      · subst mark
        simp only [land, Except.ok.injEq] at landed
        subst landed; simp at moved
      · rw [a_policy_with_rules_closes_direct_routes w (List.ne_nil_of_mem hr) route merges mark
          lands] at landed
        simp at landed
    · rfl
  refine ⟨merges, ?_⟩
  rcases landings landed with ok | ⟨commit, -, -, head⟩
  · obtain ⟨-, commit, each, -⟩ := commit_sound (s := judgedAs route w) rfl (asked_ids names route) ok
    exact ⟨commit, each r (by simpa [asked, merges, lands] using wanted)⟩
  · cases route <;> simp only [Route.merges, Bool.false_eq_true] at merges
    case merge =>
      have := (commit_sound (s := judgedAs .merge w) rfl (asked_ids names .merge)
        (by simpa only [land] using landed)).2.1
      simp [commit] at this
    case fastForward =>
      simpa [landsByCommit, List.ne_nil_of_mem wanted] using (head moved).1 rfl

/-- **Actions.** A commit making a declared action answers to the approval the
action asks, under the same bargain. -/
theorem an_action_is_met_or_waived {w : World} (names : OneNamespace w) {rule : Rule}
    (action : w.action = some rule) {l : Landing} (landed : land .commit w = .ok l) :
    Met w.facts (judgedAs .commit w) rule.quorum ∨
      Waived w.facts w.subject rule.bypass rule.id l.bypassed := by
  simp only [land] at landed
  split at landed
  · simp at landed
  · exact (commit_sound (s := judgedAs .commit w) rfl (asked_ids names .commit) landed).2.2.1 rule
      (by simp [asked, Route.merges, action])

/-- **Gates.** A movement leaving rows a gate refuses lands only as a commit
naming the gate, made by a principal holding its bypass. -/
theorem a_refused_gate_is_waived_on_a_commit {w : World} (names : OneNamespace w)
    {route : Route} {l : Landing} (landed : land route w = .ok l) (moved : l.moved = true) :
    ∀ g ∈ w.policy.gates, w.change.fails g.id = true →
      l.commit = true ∧ Waived w.facts w.subject g.bypass g.id l.bypassed := by
  intro g hg failed
  rcases landings landed with ok | ⟨-, -, -, head⟩
  · obtain ⟨-, commit, -, gates, -⟩ := commit_sound (s := judgedAs route w) rfl (asked_ids names route) ok
    exact ⟨commit, gates g hg failed⟩
  · simpa [failed] using (head moved).2 g hg

/-- **Transitions.** Neither the protection recorded nor any rule of the policy
changes what a transition answers: it asks for its own right and the gates. -/
theorem a_transition_asks_nothing_of_protection_or_rules (w : World) (recorded : Bool)
    (rules : List Rule) (action : Option Rule) :
    land .transition { w with
      recorded := recorded, policy := { w.policy with rules := rules }, action := action } =
      land .transition w := by
  have gates : ∀ gates : List Gate, passGates { w with
      recorded := recorded, policy := { w.policy with rules := rules }, action := action }
        true gates = passGates w true gates := by
    intro gates
    induction gates with
    | nil => rfl
    | cons g gs ih => simp only [passGates, ih]
  simp only [land, landCommit, judgedAs, asked, gates, ite_true]

/-- A transition is made by a principal holding its right now, and what its
commit records of the policy is the gates it waived: no approver, and no rule,
though every rule it triggered stood unasked. -/
theorem a_transition_never_names_a_rule {w : World} (names : OneNamespace w) {l : Landing}
    (landed : land .transition w = .ok l) :
    w.facts.holds w.subject.lander migrate = true ∧ l.commit = true ∧ l.approvers = [] ∧
      ∀ r ∈ w.policy.rules, r.id ∉ l.bypassed := by
  simp only [land] at landed
  split at landed
  · rename_i may
    simp only [Bool.and_eq_true] at may
    obtain ⟨-, commit, -, -, -, only⟩ :=
      commit_sound (s := judgedAs .transition w) rfl (asked_ids names .transition) landed
    refine ⟨may.2, commit, ?_, fun r hr named => ?_⟩
    · simp only [landCommit, asked, ite_true, settle, judge] at landed
      repeat' split at landed
      all_goals simp only [Except.ok.injEq, reduceCtorEq] at landed
      subst landed
      simp_all [recordedApprovers]
    · rcases only r.id named with ⟨_, asks, -⟩ | ⟨g, hg, same, -⟩
      · simp [asked] at asks
      · exact (List.nodup_append.mp names).2.2 _ (List.mem_map_of_mem hg) _
          (List.mem_map_of_mem hr) same
  · simp at landed

/-- **The record.** What a commit names as bypassed is a rule that stood unmet
or a gate that refused, never one that held. -/
theorem a_waiver_names_what_stood_unmet {w : World} (names : OneNamespace w)
    {route : Route} {l : Landing} (landed : land route w = .ok l) :
    ∀ id ∈ l.bypassed,
      (∃ r ∈ asked route w, r.id = id ∧ ¬ Met w.facts (judgedAs route w) r.quorum) ∨
        ∃ g ∈ w.policy.gates, g.id = id ∧ w.change.fails id = true := by
  intro id hid
  rcases landings landed with ok | ⟨-, -, none_, -⟩
  · obtain ⟨once, -, -, -, -, only⟩ := commit_sound (s := judgedAs route w) rfl (asked_ids names route) ok
    rcases only id hid with ⟨r, hr, at_, no⟩ | gate
    · exact .inl ⟨r, hr, at_, fun met => by
        simp [(satisfied_iff_met once _).mpr met] at no⟩
    · exact .inr gate
  · simp [none_] at hid

mutual
theorem an_answer_holds {f : Facts} {s : Subject} {p : Nat} :
    ∀ q : Quorum, answersSome f s p q = true → ∃ ability, f.holds p ability = true
  | .all clauses | .any clauses => fun yes =>
    an_answer_among_holds clauses (by simpa only [answersSome] using yes)
  | .atLeast _ ability apart => fun yes => by
    simp only [answersSome, answers, beq_iff_eq] at yes
    split at yes
    · exact ⟨ability, by assumption⟩
    · simp at yes

theorem an_answer_among_holds {f : Facts} {s : Subject} {p : Nat} :
    ∀ qs : List Quorum, answersSomeOf f s p qs = true → ∃ ability, f.holds p ability = true
  | [] => by simp [answersSomeOf]
  | q :: qs => fun yes => by
    simp only [answersSomeOf, Bool.or_eq_true] at yes
    rcases yes with here | later
    · exact an_answer_holds q here
    · exact an_answer_among_holds qs later
end

/-- Whoever a commit names as an approver approved this plan, is active, reads
everything it changes, holds a right the policy asks for, and did not land the
merge. -/
theorem a_recorded_approver_counted {w : World} {route : Route} {l : Landing}
    (landed : land route w = .ok l) :
    ∀ p ∈ l.approvers, p ∈ w.subject.approvers ∧ w.facts.active p = true ∧
      w.facts.reads p = true ∧ (∃ ability, w.facts.holds p ability = true) ∧
      (route.merges = true → p ≠ w.subject.lander) := by
  intro p hp
  rcases landings landed with ok | ⟨-, none_, -⟩
  · unfold landCommit at ok
    repeat' split at ok
    all_goals simp only [Except.ok.injEq, reduceCtorEq] at ok
    subst ok
    obtain ⟨counts, stood⟩ := List.mem_filter.mp hp
    obtain ⟨r, -, yes⟩ := List.any_eq_true.mp stood
    simp only [counted, List.mem_filter, Bool.and_eq_true, Bool.not_eq_true',
      Bool.and_eq_false_iff, beq_eq_false_iff_ne, judgedAs] at counts
    refine ⟨counts.1, counts.2.1.2, counts.2.2, an_answer_holds _ yes, fun merges => ?_⟩
    simpa [merges] using counts.2.1.1
  · simp [none_] at hp

/-- **Revocation.** What lands is what the facts at the seal admit, so a
principal who lost every right since the landing opened stands behind nothing. -/
theorem the_seal_decides {w : World} {opened : Facts} {route : Route} {l : Landing}
    (published : publish route w opened = .ok l) :
    land route w = .ok l ∧
      ∀ p, (∀ ability, w.facts.holds p ability = false) → p ∉ l.approvers := by
  have landed : land route w = .ok l := by
    unfold publish at published
    split at published
    · simp at published
    · exact published
  refine ⟨landed, fun p lost named => ?_⟩
  obtain ⟨-, -, -, ⟨ability, holds⟩, -⟩ := a_recorded_approver_counted landed p named
  simp [lost ability] at holds

/-! ## Breaking glass adds a right for a while, and never an approval -/

theorem elevated {f g : Facts} {who ttl : Nat} {rights : List Nat}
    (up : elevate f who rights ttl = some g) :
    (∀ a ∈ rights, a ∉ lasting) ∧ ttl ≤ longest ∧
      g = { f with grants := f.grants ++ rights.map (⟨who, ·, f.now, some (f.now + ttl)⟩) } := by
  unfold elevate at up
  split at up
  · rename_i allowed
    simp only [Bool.and_eq_true, List.all_eq_true, decide_eq_true_eq] at allowed
    obtain ⟨⟨⟨-, rights⟩, -⟩, short⟩ := allowed
    exact ⟨fun a ha => by simpa using rights a ha, short, by simpa using up.symm⟩
  · simp at up

/-- A day on, an elevation has given nobody anything. -/
theorem an_elevation_lapses {f g : Facts} {who ttl : Nat} {rights : List Nat}
    (up : elevate f who rights ttl = some g) {later : Nat} (day : f.now + longest ≤ later)
    (p ability : Nat) :
    { g with now := later }.holds p ability = { f with now := later }.holds p ability := by
  obtain ⟨-, short, rfl⟩ := elevated up
  have dead : ¬ later < f.now + ttl := by omega
  simp [Facts.holds, List.any_append, List.any_map, Function.comp_def, Grant.live, dead]

/-- No elevation makes an approver, nor gives a right that outlasts it. -/
theorem an_elevation_never_approves {f g : Facts} {who ttl : Nat} {rights : List Nat}
    (up : elevate f who rights ttl = some g) {ability : Nat} (kept : ability ∈ lasting)
    (p now : Nat) :
    { g with now := now }.holds p ability = { f with now := now }.holds p ability := by
  obtain ⟨small, -, rfl⟩ := elevated up
  have never : ∀ a ∈ rights, (a == ability) = false := fun a ha => by
    simpa using fun same : a = ability => small a ha (same ▸ kept)
  simp only [Facts.holds, List.any_append, List.any_map, Function.comp_def,
    Bool.or_eq_left_iff_imp, List.any_eq_true, Bool.and_eq_true]
  rintro ⟨a, ha, ⟨-, same⟩, -⟩
  simp [never a ha] at same

/-! ## One branch, its people, and every cell of the matrix

Alice (1) lands what she and Dave (4) wrote. Bob (2) and Carol (3) review;
Erin (5) approves what she cannot read; Frank (6) approved and has left. The
rule asks two approvers who are not authors; ability 5 sets it, or the gate,
aside. -/

def override : Nat := 5

def people (held : List (Nat × Nat)) : Facts where
  now := 10
  grants := held.map fun (who, ability) => ⟨who, ability, 0, none⟩
  active := (· != 6)
  reads := (· != 5)

def reviewers : List (Nat × Nat) := [1, 2, 3, 4, 5, 6].map (·, approve)

def twoReviewers : Rule := ⟨11, .atLeast 2 approve true, some override⟩
def noBad : Gate := ⟨1, some override⟩

structure Standing where
  approvers : List Nat
  held : List (Nat × Nat) := reviewers
  authors : Option (List Nat) := some [1, 4]

/-- Who approved, with what standing as the merge lands. -/
def standings : List Standing :=
  [ ⟨[], reviewers, some [1, 4]⟩,
    ⟨[2], reviewers, some [1, 4]⟩,
    ⟨[2, 3], reviewers, some [1, 4]⟩,
    ⟨[2, 1], reviewers, some [4]⟩,
    ⟨[2, 4], reviewers, some [1, 4]⟩,
    ⟨[2, 5], reviewers, some [1, 4]⟩,
    ⟨[2, 6], reviewers, some [1, 4]⟩,
    ⟨[2, 3], reviewers.filter (· != (3, approve)), some [1, 4]⟩,
    ⟨[2, 3], (1, override) :: reviewers, none⟩,
    ⟨[2], (1, override) :: reviewers, some [1, 4]⟩ ]

def world (policy : Policy) (recorded triggered fails : Bool) (s : Standing) : World where
  recorded := recorded
  policy := policy
  change := ⟨fun _ => triggered, fun _ => fails, false⟩
  facts := people s.held
  subject := ⟨1, true, s.authors, s.approvers⟩

def moves : List Route :=
  [.commit, .cherryPick, .revert, .reapply, .adopt, .rewind, .merge, .fastForward]

/-- `0` closed to direct writes, `1` quorum unmet, `2` authors unknown, `3` a
gate refuses, `4` no right to migrate; else `100` for a commit or `200` for a moved head, ten for each
approver recorded and one for each bypass. -/
def code : Except Refusal Landing → Nat
  | .error .directWrites => 0
  | .error (.unmet _) => 1
  | .error .authorsUnknown => 2
  | .error (.gate _) => 3
  | .error .mayNotMigrate => 4
  | .error _ => 9
  | .ok l => (if l.commit then 100 else 200) + 10 * l.approvers.length + l.bypassed.length

def bits : List Bool := [false, true]

/-- Each standing, untriggered then triggered, under a recorded protection open
then closed, by each route. -/
def approvalCells : List Nat :=
  moves.flatMap fun route => bits.flatMap fun recorded => bits.flatMap fun triggered =>
    standings.map fun s => code (land route (world ⟨[], [twoReviewers]⟩ recorded triggered false s))

/-- A gate alone: holding or refusing, its bypass held or not, likewise. -/
def gateCells : List Nat :=
  moves.flatMap fun route => bits.flatMap fun recorded => bits.flatMap fun fails =>
    bits.map fun held =>
      code (land route (world ⟨[noBad], []⟩ recorded false fails
        ⟨[], if held then [(1, override)] else [], some []⟩))

def approvalVector : List Nat :=
  [ 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    100, 100, 100, 100, 100, 100, 100, 100, 100, 100, 1, 1, 120, 1, 1, 1, 1, 1, 2, 101,
    100, 100, 100, 100, 100, 100, 100, 100, 100, 100, 1, 1, 120, 1, 1, 1, 1, 1, 2, 101,
    200, 200, 200, 200, 200, 200, 200, 200, 200, 200, 1, 1, 120, 1, 1, 1, 1, 1, 2, 101,
    200, 200, 200, 200, 200, 200, 200, 200, 200, 200, 1, 1, 120, 1, 1, 1, 1, 1, 2, 101 ]

/-- A gate and a rule together: Alice holding the transition's right or not,
then the rule triggered or not, the gate holding or refusing, and its bypass
held or not. No one approved. -/
def transitionCells : List Nat :=
  bits.flatMap fun may => bits.flatMap fun recorded => bits.flatMap fun triggered =>
    bits.flatMap fun fails => bits.map fun held =>
      code (land .transition (world ⟨[noBad], [twoReviewers]⟩ recorded triggered fails
        ⟨[], (if may then [(1, migrate)] else []) ++ (if held then [(1, override)] else []),
          some [1]⟩))

def transitionVector : List Nat :=
  [ 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4,
    100, 100, 3, 101, 100, 100, 3, 101, 100, 100, 3, 101, 100, 100, 3, 101 ]

def gateVector : List Nat :=
  [ 100, 100, 3, 101, 0, 0, 0, 0,
    100, 100, 3, 101, 0, 0, 0, 0,
    100, 100, 3, 101, 0, 0, 0, 0,
    100, 100, 3, 101, 0, 0, 0, 0,
    100, 100, 3, 101, 0, 0, 0, 0,
    200, 200, 3, 3, 0, 0, 0, 0,
    100, 100, 3, 101, 100, 100, 3, 101,
    200, 200, 3, 3, 200, 200, 3, 3 ]

set_option maxRecDepth 4000 in
theorem approval_vector : approvalCells = approvalVector := by decide

theorem gate_vector : gateCells = gateVector := by decide

theorem transition_vector : transitionCells = transitionVector := by decide

/-! ## Why each part is there -/

def approvedWorld : World := world ⟨[], [twoReviewers]⟩ false true false standings[2]

/-- The recorded row alone lets a commit past the rule it triggers. -/
theorem the_recorded_protection_alone_leaks :
    approvedWorld.recorded = false ∧ land .commit approvedWorld = .error .directWrites ∧
      landCommit approvedWorld approvedWorld.subject [] = .ok ⟨true, true, [], []⟩ := by decide

/-- Moving the head of a triggering change would skip its rule unrecorded. -/
theorem a_bare_fast_forward_leaks :
    let w := world ⟨[], [twoReviewers]⟩ true true false standings[0]
    moveHead w = .ok ⟨true, false, [], []⟩ ∧ land .fastForward w = .error (.unmet 11) := by decide

/-- The change a merge is refused for want of reviewers, a transition lands, and
its commit says nothing of them: whoever holds `migrate` is trusted with it. -/
theorem a_transition_lands_an_unmet_rule :
    let w := world ⟨[], [twoReviewers]⟩ true true false ⟨[], [(1, migrate)], some [1]⟩
    land .merge w = .error (.unmet 11) ∧ land .commit w = .error .directWrites ∧
      land .transition w = .ok ⟨true, true, [], []⟩ := by decide

/-- Were two rules to share an id, the bypass of one would set aside the other,
which no one may. -/
theorem a_shared_id_waives_the_wrong_rule :
    let fixed : Rule := ⟨11, .atLeast 1 approve true, none⟩
    let w := world ⟨[], [twoReviewers, fixed]⟩ true true false
      ⟨[], [(1, override)], some [1]⟩
    ¬ OneNamespace w ∧ land .merge w = .ok ⟨true, true, [], [11]⟩ ∧
      land .merge { w with policy := ⟨[], [fixed]⟩ } = .error (.unmet 11) := by
  unfold OneNamespace; decide

/-- Were a gate to share a rule's id, waiving the gate would read as waiving the
rule: this merge met its rule, and this transition was never asked it. -/
theorem a_gate_sharing_an_id_names_a_rule :
    let gate : Gate := ⟨11, some override⟩
    let w := world ⟨[gate], [twoReviewers]⟩ true true true
      ⟨[2, 3], (1, migrate) :: (1, override) :: reviewers, some [1]⟩
    ¬ OneNamespace w ∧ land .merge w = .ok ⟨true, true, [2, 3], [11]⟩ ∧
      land .transition w = .ok ⟨true, true, [], [11]⟩ := by
  unfold OneNamespace; decide

/-- Approvals counted as the merge opened admit it; at the seal one is gone. -/
theorem approvals_counted_at_the_opening_leak :
    let w := world ⟨[], [twoReviewers]⟩ true true false standings[7]
    land .merge { w with facts := people reviewers } = .ok ⟨true, true, [2, 3], []⟩ ∧
      publish .merge w (people reviewers) = .error (.unmet 11) := by decide

/-- Nobody may set aside a separation that cannot be decided. -/
theorem unknown_authors_are_never_waived :
    let w := world ⟨[], [twoReviewers]⟩ true true false standings[8]
    mayBypass w.facts w.subject (some override) = true ∧
      land .merge w = .error .authorsUnknown := by decide

/-- A lander's own approval counts for an action and not for a merge. -/
theorem only_a_merge_sets_its_lander_aside :
    let own : Rule := ⟨11, .atLeast 1 approve false, none⟩
    let w := { world ⟨[], []⟩ false false false ⟨[1], reviewers, some [1]⟩ with action := some own }
    land .commit w = .ok ⟨true, true, [1], []⟩ ∧
      land .merge { w with policy := ⟨[], [own]⟩, change.triggers := fun _ => true } =
        .error (.unmet 11) := by decide

/-- No clause is never enough; every clause of none is. -/
theorem an_empty_choice_is_never_met (f : Facts) (s : Subject) :
    satisfied f s (.any []) = some false ∧ satisfied f s (.all []) = some true := by
  simp [satisfied, satisfiedAny, satisfiedAll]

/-- Broken glass lands what no approver stood behind, and the commit says so. -/
theorem broken_glass_waives_on_the_record :
    let w := world ⟨[noBad], [twoReviewers]⟩ true true true ⟨[2], [(1, breakGlass)], some [1]⟩
    land .merge w = .error (.unmet 11) ∧
      (elevate w.facts 1 [override] 60).map (fun up => land .merge { w with facts := up }) =
        some (.ok ⟨true, true, [], [11, 1]⟩) ∧
      (elevate w.facts 1 [approve] 60).isNone = true := by decide


namespace Signed

structure Request where
  w : World
  rule : Rule
  route : Route
  digest : Nat
  challenged : Nat
  edits : List Nat
  shown : List Nat
  actionEnd : Nat
  branchEnd : Nat
  used : Bool

def spend (now a b : Nat) (used : Bool) : Option Nat :=
  if !used && now < min a b then some (min a b) else none

theorem shared_nonce_spent_once (now a b d : Nat) (used : Bool)
    (ok : spend now a b used = some d) :
    used = false ∧ now < a ∧ now < b ∧ d = min a b ∧ spend now a b true = none := by
  simp [spend] at *
  exact ⟨ok.1.1, by omega, by omega, ok.2.symm⟩

abbrev joint (r : Request) :=
  let w := r.w
  let s := judgedAs .merge w
  r.route = .merge ∧ r.digest = r.challenged ∧ r.edits = r.shown ∧ s.approvers.Nodup ∧
  spend w.facts.now r.actionEnd r.branchEnd r.used ≠ none ∧
  judge w.facts s [r.rule] = .ok () ∧
  (demanded w |>.map Rule.id).Nodup ∧
  (settle w.facts s ((demanded w).length + 1) (demanded w) []).toOption.isSome = true ∧
  (passGates w true w.policy.gates).toOption.isSome = true

def authorized (r : Request) : Bool := decide (joint r)

def Required (r : Request) : Prop :=
  let w := r.w
  let s := judgedAs .merge w
  joint r ∧ Met w.facts s r.rule.quorum ∧
    ∃ waived, ∀ rule ∈ demanded w, Met w.facts s rule.quorum ∨
      Waived w.facts s rule.bypass rule.id waived

theorem signed_merge_requires_joint_admission (r : Request) (ok : authorized r = true) :
    Required r := by
  have h := of_decide_eq_true ok
  refine ⟨h, ?_, ?_⟩
  have once := h.2.2.2.1
  · exact (satisfied_iff_met once _).mp (judge_ok h.2.2.2.2.2.1 r.rule (by simp))
  · obtain ⟨_, _, _, once, _, _, ids, rules, _⟩ := h
    generalize eq : settle _ _ _ _ _ = result at rules
    cases result with
    | error => contradiction
    | ok pair =>
      obtain ⟨stood, waived⟩ := pair
      refine ⟨waived, ?_⟩
      intro rule mem
      exact ((settle_sound _ _ _ ids eq).2.1 rule mem).imp_left ((satisfied_iff_met once _).mp)

structure Candidate where
  request : Request
  commit : Nat
  records : List Nat
  custody : List Nat
  source : Nat

structure Effects where
  actor : Nat
  records : List Nat
  custody : List Nat
  spends : Nat
  receipt : Nat × Nat
  target : Nat
  pin : Nat
  tag : Nat
  frozen : Nat
  deriving DecidableEq

def expected (c : Candidate) : Effects :=
  ⟨c.request.w.subject.lander, c.records, c.custody, 1, (c.request.digest,c.commit),
   c.commit, c.commit, c.commit, c.source⟩

def accepts (c : Candidate) (e : Effects) : Bool :=
  authorized c.request && decide (e = expected c)

structure State where
  wal : List Effects
  installed : List Effects
  votes : List Nat
  currentTag : Nat
  currentHead : Nat

def install (s : State) : State :=
  match s.wal with
  | [] => {s with installed := []}
  | e :: _ => {s with installed := s.wal, currentTag := e.tag, currentHead := e.target}

inductive Reachable : State → Prop
  | empty : Reachable ⟨[], [], [], 0, 0⟩
  | vote {s} (h : Reachable s) (p : Nat) : Reachable {s with votes := p :: s.votes}
  | append {s} (h : Reachable s) (c : Candidate) (e : Effects)
      (voted : c.request.w.subject.approvers = s.votes)
      (ok : accepts c e = true) (unused : s.wal = []) : Reachable {s with wal := e :: s.wal}
  | reject {s} (h : Reachable s) (c : Candidate) (e : Effects)
      (no : accepts c e = false) : Reachable s
  | recover {s} (h : Reachable s) : Reachable (install s)
  | edit {s} (h : Reachable s) (head tag : Nat) :
      Reachable {s with currentTag := tag, currentHead := head}
  | withhold {s} (h : Reachable s) : Reachable s

def Atomic (s : State) : Prop :=
  (s.installed = [] ∨ s.installed = s.wal) ∧
    (s.wal = [] ∨ ∃ c, Required c.request ∧ s.wal = [expected c])

theorem approved_merge_atomic_recovery (s : State) (path : Reachable s) : Atomic s := by
  induction path with
  | empty => simp [Atomic]
  | vote _ _ ih | edit _ _ _ ih | withhold _ ih | reject _ _ _ _ ih => exact ih
  | append h c e voted ok unused ih =>
    simp only [accepts, Bool.and_eq_true, decide_eq_true_eq] at ok
    exact ⟨Or.inl (ih.1.elim id (·.trans unused)),
      Or.inr ⟨c, signed_merge_requires_joint_admission _ ok.1, by simp [unused, ok.2]⟩⟩
  | @recover s h ih =>
    unfold install
    split
    · exact ⟨Or.inl rfl, ih.2⟩
    · exact ⟨Or.inr rfl, ih.2⟩

def reply (eligible : Bool) (s : State) :=
  if eligible then s.installed.map Effects.receipt else []

theorem signed_release_noninterference (a b : State) (eligible : Bool)
    (visible : eligible = true → a.installed.map Effects.receipt = b.installed.map Effects.receipt) :
    reply eligible a = reply eligible b := by cases eligible <;> simp [reply, visible]

def sample (votes : List Nat) (trigger bypass : Bool) : Request :=
  let held := if bypass then (1, override) :: reviewers else reviewers
  let w := world ⟨[], [twoReviewers]⟩ true trigger false ⟨votes, held, some [1,4]⟩
  ⟨w, ⟨12, .atLeast 1 approve true, none⟩, .merge, 9, 9, [1], [1], 12, 15, false⟩

def signedVectors : List Nat := [0, 1, 1, 0, 0, 1, 0]
theorem examples :
    let good := sample [2,3] true false
    [sample [2] true false, good, sample [2] true true, sample [] true true,
      {good with used := true}, sample [2] false false, {good with route := .bookmark}].map
        (fun r => (authorized r).toNat) = signedVectors := by decide

#print axioms signed_merge_requires_joint_admission
#print axioms shared_nonce_spent_once
#print axioms approved_merge_atomic_recovery
#print axioms signed_release_noninterference
#print axioms examples
end Signed
end Governance
