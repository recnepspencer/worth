/-
Warm point read execution: one installed participation identity per runtime.

Mirrors
  workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/
    primary_graph/application_runtime/home_retirement/participation.rs
                                `PrimaryGraphParticipationCustody::new` -> `custody`
    primary_graph/application_query/admission/finish.rs,
    primary_graph/application_query/admission/finish/prepared_permission.rs
                                plan `graph_authority_identity`,
                                `provider_identity`                     -> `planAfter`
                                (the per-read `to_string` copies)       -> `planBefore`
    authorization/application_disclosure/decision/binding.rs
                                `bound` branch and provider             -> `governanceAfter`
                                (the per-read `clone`/`to_string`)      -> `governanceBefore`
                                `matches_session`                       -> `matchesAfter`
  workspaces/worth-query/crates/worth-query-execution-runtime/src/domain_computation/
    provider_session/graph_obligation/session.rs
                                `start` provider                        -> `sessionAfter`
                                (the per-read `to_owned`)               -> `sessionBefore`
    provider_session/graph_obligation/branch_affinity.rs
                                every affinity is `TruthBranchIdentity::relational`

A runtime's graph participation is installed once. Its authority and provider
names are immutable for the runtime's life, so the custody builds one shared
copy of each when it is constructed. Every read's admitted plan, receipt and
graph-work session, and its governance binding, hold those shared names; the
binding holds the session's branch the same way.

Equivalence:
  * `plan_names_equal`, `session_name_equal`, `governance_names_equal`,
    `receipt_names_equal`: each read sees exactly the names the per-read copies
    held, so warm and cold receipts, sessions and bindings are unchanged;
  * `matches_after_iff_before`: on relational branches, which are the only ones
    a graph-work session holds, comparing truth branch identities decides
    exactly what comparing relational branch ids decided;
  * `charge_equal`: shared names are charged their length, which is the
    capacity an exact per-read copy had.

Cost. Each `TimeM` counts heap allocations on the warm read path:
  * `read_allocates_no_names`: a read allocates nothing for these names;
  * `read_saves_five`: the per-read copies cost five allocations a read;
  * `reads_allocate_no_names`, `reads_save_five_each`: over any number of reads
    the shared names stay at zero, independent of rows and reads, while the
    copies grow by five a read; the custody's two allocations happen once.

Mutants:
  * `mutant_foreign_share_changes_receipt`: a custody whose shared name is not
    built from its own participation gives a receipt that differs from the
    copying read;
  * `mutant_no_branch_check_accepts_other_branch`: a binding that drops the
    branch guard accepts a session on another relational branch.
-/

-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_runtime/home_retirement/participation.rs:16-44 sha256:340241644f03893d458918e6875462c47c178b8f083a428c56b95f44ca66ce1d
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/admission/finish.rs:170-171 sha256:37b7f55467e0e103589007e1c205b41eb9588d1845218b62bb8588d85efe88f9
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/admission/finish/prepared_permission.rs:152-153 sha256:37b7f55467e0e103589007e1c205b41eb9588d1845218b62bb8588d85efe88f9
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/authorization/application_disclosure/decision/binding.rs:153-165 sha256:15d784c7e40f162b8c85110c89e8fa82985ab45fddedb0090a44d622ed60a3ed
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/authorization/application_disclosure/decision/binding.rs:218-224 sha256:63337337a97cc95484e2f1b8deddf11d0605622c2fc8e784b74a1a74f8161557
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-runtime/src/domain_computation/provider_session/graph_obligation/session.rs:129-143 sha256:76f2f6465746205d04575a152db4a30ec83d5c4c23065797c6bf7fc80b5ac008
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-runtime/src/domain_computation/provider_session/graph_obligation/branch_affinity.rs:14-36 sha256:b93ce5f298036ac1744c0adc0653bc138273c15c2edc72538ee9a4a56998925e

namespace WarmPointReadExecution

/-- A value with the heap allocations producing it took. -/
structure TimeM (α : Type) where
  val : α
  allocs : Nat

/-! ## Installed participation and its custody -/

/-- The installed graph participation's immutable names. -/
structure Participation where
  authority : String
  provider : String
  deriving DecidableEq, Repr

/-- The runtime's custody: the participation plus one shared copy of each name. -/
structure Custody where
  original : Participation
  sharedAuthority : String
  sharedProvider : String

/-- `PrimaryGraphParticipationCustody::new`: built once per runtime. -/
def custody (p : Participation) : TimeM Custody :=
  ⟨⟨p, p.authority, p.provider⟩, 2⟩

/-! ## Branch coordinates -/

/-- `TruthBranchIdentity`: a relational branch name or the owned-signal branch. -/
inductive Truth where
  | relational (name : String)
  | ownedSignal
  deriving DecidableEq, Repr

/-- `TruthBranchIdentity::branch_id`. -/
def Truth.branchId : Truth → Option String
  | .relational name => some name
  | .ownedSignal => none

/-- Every `WorthQueryGraphWorkBranchAffinity` is built relational. -/
def Relational (t : Truth) : Prop := ∃ name, t = .relational name

/-! ## Per-read names -/

/-- What one read's plan (and so its receipt), session and binding hold. -/
structure ReadNames where
  planAuthority : String
  planProvider : String
  sessionProvider : String
  governanceProvider : String
  governanceBranch : Truth
  deriving DecidableEq, Repr

def planBefore (c : Custody) : TimeM (String × String) :=
  ⟨(c.original.authority, c.original.provider), 2⟩
def planAfter (c : Custody) : TimeM (String × String) :=
  ⟨(c.sharedAuthority, c.sharedProvider), 0⟩

def sessionBefore (c : Custody) : TimeM String := ⟨c.original.provider, 1⟩
def sessionAfter (c : Custody) : TimeM String := ⟨c.sharedProvider, 0⟩

/-- The binding copies the session's branch name and provider. -/
def governanceBefore (session : String) (branch : Truth) : TimeM (String × Truth) :=
  ⟨(session, branch), 2⟩
/-- The binding shares the session's branch and provider. -/
def governanceAfter (session : String) (branch : Truth) : TimeM (String × Truth) :=
  ⟨(session, branch), 0⟩

def assemble (plan : TimeM (String × String)) (session : TimeM String)
    (governance : String → Truth → TimeM (String × Truth)) (branch : Truth) :
    TimeM ReadNames :=
  let g := governance session.val branch
  ⟨⟨plan.val.1, plan.val.2, session.val, g.val.1, g.val.2⟩,
    plan.allocs + session.allocs + g.allocs⟩

/-- One read; `rows` is the home's row count, which no name depends on. -/
def readBefore (c : Custody) (branch : Truth) (_rows : Nat) : TimeM ReadNames :=
  assemble (planBefore c) (sessionBefore c) governanceBefore branch
def readAfter (c : Custody) (branch : Truth) (_rows : Nat) : TimeM ReadNames :=
  assemble (planAfter c) (sessionAfter c) governanceAfter branch

/-- The receipt records the plan's names. -/
def receipt (r : ReadNames) : String × String := (r.planAuthority, r.planProvider)

/-! ## Equivalence -/

theorem plan_names_equal (p : Participation) :
    (planAfter (custody p).val).val = (planBefore (custody p).val).val := rfl

theorem session_name_equal (p : Participation) :
    (sessionAfter (custody p).val).val = (sessionBefore (custody p).val).val := rfl

theorem governance_names_equal (s : String) (b : Truth) :
    (governanceAfter s b).val = (governanceBefore s b).val := rfl

theorem read_names_equal (p : Participation) (b : Truth) (rows : Nat) :
    (readAfter (custody p).val b rows).val = (readBefore (custody p).val b rows).val := rfl

theorem receipt_names_equal (p : Participation) (b : Truth) (rows : Nat) :
    receipt (readAfter (custody p).val b rows).val
      = receipt (readBefore (custody p).val b rows).val := rfl

/-- The warm read names what the cold read names: both are reads of one custody. -/
theorem warm_receipt_eq_cold (p : Participation) (b : Truth) (coldRows warmRows : Nat) :
    receipt (readAfter (custody p).val b warmRows).val
      = receipt (readBefore (custody p).val b coldRows).val := rfl

/-- `matches_session` before: relational branch ids and provider names. -/
def matchesBefore (bound session : String × Truth) : Bool :=
  decide (bound.2.branchId = session.2.branchId) && decide (bound.1 = session.1)

/-- `matches_session` after: truth branch identities and provider names. -/
def matchesAfter (bound session : String × Truth) : Bool :=
  decide (bound.2 = session.2) && decide (bound.1 = session.1)

theorem matches_after_iff_before (bound session : String × Truth)
    (hb : Relational bound.2) (hs : Relational session.2) :
    matchesAfter bound session = matchesBefore bound session := by
  obtain ⟨a, ha⟩ := hb
  obtain ⟨b, hs'⟩ := hs
  obtain ⟨pb, tb⟩ := bound
  obtain ⟨ps, ts⟩ := session
  simp only at ha hs'
  subst ha hs'
  by_cases h : a = b
  · subst h; simp [matchesAfter, matchesBefore, Truth.branchId]
  · have h' : Truth.relational a ≠ Truth.relational b := fun e => h (Truth.relational.inj e)
    simp [matchesAfter, matchesBefore, Truth.branchId, h, h']

/-- Read-work charge: an exact copy's capacity is its length; a share is charged its length. -/
def chargeBefore (s : String) : Nat := s.length
def chargeAfter (s : String) : Nat := s.length

theorem charge_equal (p : Participation) :
    chargeAfter (planAfter (custody p).val).val.1 + chargeAfter (planAfter (custody p).val).val.2
      = chargeBefore (planBefore (custody p).val).val.1
          + chargeBefore (planBefore (custody p).val).val.2 := rfl

/-! ## Cost -/

theorem read_allocates_no_names (c : Custody) (b : Truth) (rows : Nat) :
    (readAfter c b rows).allocs = 0 := rfl

theorem read_saves_five (c : Custody) (b : Truth) (rows : Nat) :
    (readBefore c b rows).allocs = (readAfter c b rows).allocs + 5 := rfl

/-- `n` reads against one custody, each over `rows` rows. -/
def reads (read : Custody → Truth → Nat → TimeM ReadNames) (c : Custody) (b : Truth)
    (rows : Nat) : Nat → Nat
  | 0 => 0
  | n + 1 => reads read c b rows n + (read c b rows).allocs

theorem reads_allocate_no_names (c : Custody) (b : Truth) (rows n : Nat) :
    reads readAfter c b rows n = 0 := by
  induction n with
  | zero => rfl
  | succ n ih => simp [reads, ih, read_allocates_no_names]

theorem reads_save_five_each (c : Custody) (b : Truth) (rows n : Nat) :
    reads readBefore c b rows n = reads readAfter c b rows n + 5 * n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    simp only [reads, ih, read_saves_five, read_allocates_no_names]
    omega

/-- The shared names cost the custody's two allocations once, however many reads follow. -/
theorem installed_once_then_free (p : Participation) (b : Truth) (rows n : Nat) :
    (custody p).allocs + reads readAfter (custody p).val b rows n = 2 := by
  rw [reads_allocate_no_names]; rfl

/-! ## Mutants -/

/-- A custody whose shared provider was taken from another participation. -/
def foreignCustody (p q : Participation) : Custody := ⟨p, p.authority, q.provider⟩

theorem mutant_foreign_share_changes_receipt :
    ∃ p q : Participation, ∃ b : Truth,
      receipt (readAfter (foreignCustody p q) b 0).val
        ≠ receipt (readBefore (foreignCustody p q) b 0).val :=
  ⟨⟨"graph", "provider-a"⟩, ⟨"graph", "provider-b"⟩, .ownedSignal, by decide⟩

/-- `matches_session` without its branch guard. -/
def matchesNoBranch (bound session : String × Truth) : Bool := decide (bound.1 = session.1)

theorem mutant_no_branch_check_accepts_other_branch :
    ∃ bound session : String × Truth,
      Relational bound.2 ∧ Relational session.2 ∧
        matchesNoBranch bound session = true ∧ matchesAfter bound session = false :=
  ⟨("p", .relational "main"), ("p", .relational "fork"),
    ⟨"main", rfl⟩, ⟨"fork", rfl⟩, by decide, by decide⟩

end WarmPointReadExecution
