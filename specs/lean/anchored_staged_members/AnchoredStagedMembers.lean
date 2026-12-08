/-
Staged anchored publication: a value too large to hold at once is made
durable one bounded batch at a time through a Store-owned staging ledger, and the
anchor advance that adopts the chunks stays the single commit point.

Mirrors
  workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/
    staging/session.rs        `begin_staging`, `stage`, `abort` -> `begin`, `stage`, `abort`
    staging/role.rs           `decide_adoption` -> the staged checks of `finalize`
    staging/ledger.rs         `released_except` -> `finalize`'s ledger release
    staging/reclamation.rs    `empty_ledger` -> `reclaim`
    publication/operation/anchor_step.rs
                              the two-advance root step -> `finalize`'s one
                              state update of target and ledger together
    member.rs                 `kept`, `content` -> `Member.record`
  workspaces/worth-store/crates/worth-store-relational/src/section/checkpoint/
    members.rs                `plan`, `bill` -> `resolve`, `transportBill`

The target value changes only through `finalize`, in one step, and no trace of
the other operations (stage, abort, begin, crash) moves it
(`trace_keeps_target`). Every refusal is fail-closed and specific: a session of
another runtime incarnation (`stage_refuses_foreign`), a session the ledger no
longer names (`stage_refuses_superseded`), another anchor or generation
(`finalize_refuses_mismatch`), a target that moved (`finalize_refuses_stale`),
another session's or a forged staged member (`finalize_refuses_forged`), and a
staged member in an ordinary publication (`ordinary_refuses_staged`). A mixed
member set of carried, staged and new members lists and reads exactly the
contents a one-shot publication of all-new members would
(`plan_lists_requested`, `plan_reads_requested`), and bills only the new ones
(`transport_bill_new_only`). Staging with reservations dropped between stages
peaks at one chunk, whatever the chunk count (`dropping_peak_le`), while
holding every chunk peaks at their sum (`holding_peak_ge_sum`). Abort and the
reclaim on the next `begin` (also after a crash) release exactly the ledgered
records and no live member (`abort_releases_exactly`,
`begin_releases_exactly`, `crash_then_begin`), and finalize releases every
ledgered record it does not adopt and none it lists (`finalize_releases`).
The reachability and anchor-locality invariant holds across every operation
(`inv_stage`, `inv_begin`, `inv_abort`, `inv_finalize`, `inv_crash`).
-/
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/operation/progression.rs:127-136 sha256:dae37b773e3b34ee24662d25580281b94781ebfbe61dfd1c921b20d9f679a149
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/staging/session.rs:158-159 sha256:ca41202aef8bfd14e52f3fac57152beae59570263d772fd3e79737705599b50e
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/staging/ledger.rs:28-28 sha256:72f321a47771189ab429ef95b29a2767cdf18b4269e315124a050f38b28e9681
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/staging/session.rs:109-154 sha256:a9cdb33a0cbdcd3642c7b1a01e20194563e9bec451a28f23f6d94b41f166488c
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/staging/session.rs:178-256 sha256:28723d407292f3afc6118e2b97c8f09da1dc2aa42221ce451aa49393adabb984
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/staging/session.rs:259-274 sha256:dbbd64007bafde6546be350d134d7e161a47efcf5b9bcfb76c43c5fa0ed1fd90
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/staging/session.rs:277-298 sha256:2e51919573b0e470706f242b647c5ddab107bb840c1014256327adb0ad483ff2
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/staging/session.rs:307-318 sha256:05bad4269eee765d198c1450599a44de730b44a3c47c12d5884e31058ea72adb
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/staging/role.rs:48-83 sha256:ab05e32fd97915f1adbc92aa4b1c6ead1b4602e434f109623ad999598b0b0454
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/staging/ledger.rs:35-50 sha256:31ce7c87f9ff4ccdca546efb904419d8f53155ebd8cecfbb1162fb40b383fd49
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/staging/ledger.rs:82-130 sha256:5469817c8616161f007aa481ba9ee925896a10cc918675b0276312b3913abd5c
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/staging/ledger.rs:143-166 sha256:f80e7c8ce8a26e14d0484e9846832b8860bc12d5119e7900c20d2f590e6f7c12
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/staging/ledger.rs:174-186 sha256:e137d78d8846c945adfc0641941926684a6dbf3f4916aded0872b2d145ff8ac9
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/staging/reclamation.rs:47-101 sha256:fc4a1af48ad0c59baf0da862de97b3c57453e98a2d017eadb9da774d21b8df01
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/staging/finalize.rs:70-128 sha256:2044b023be84ade324a5a132c8e7bd4563675420790cd20a22b69a75159b62a3
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/current.rs:73-113 sha256:17e11472fc6e44ed14f4e6a8c3dffab3879d9ddd13ae9666d6bda48b93c606b2
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/operation/anchor_step.rs:31-96 sha256:7bbab5a2038264cebab2998598ac46589f56f3a700782425c0acdc23a87972a8
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/member.rs:123-134 sha256:780b04c646417dcee12bb64beaa9b761593ef2b7636892d7aa1dbcbff4356794
-- proof-mirror: workspaces/worth-store/crates/worth-store-relational/src/section/checkpoint/members.rs:143-198 sha256:4be250c7db66d0747a50d9caf61eb193f8bb28ea842f55a01e32159dea976a68
-- proof-mirror: workspaces/worth-store/crates/worth-store-relational/src/section/checkpoint/members.rs:200-221 sha256:ec72a13349d43cc9730111d24533a4eed5a100b6b1678415a7f43388850e5ab6
import Std

namespace AnchoredStagedMembers

/-! ## State -/

/-- `session_descriptor`: the runtime incarnation, the per-runtime session
ordinal, the target anchor and the generation it replaces. The ledger payload
is the SHA-256 of this descriptor; collision resistance makes token equality
descriptor equality, which is what the model compares. -/
structure Session where
  runtime : Nat
  ordinal : Nat
  anchor : Nat
  expected : Nat
  deriving DecidableEq

/-- `AnchoredRecordStagedMember`: the session that staged it and its record. -/
structure Handle where
  session : Session
  record : Nat
  deriving DecidableEq

structure Value where
  generation : Nat
  members : List Nat

/-- The ledger anchor's current value: whose session it names (`none` for
`EMPTY_LEDGER_PAYLOAD`) and the records it lists. -/
structure Ledger where
  owner : Option Session
  members : List Nat

/-- Durable roster behind the staging anchor. A step names its new batch and
the preceding frame, when one exists. `empty (some frame)` is a prior reset. -/
inductive LedgerChain where
  | empty (frame : Option Nat)
  | step (frame : Nat) (batch : List Nat) (prior : LedgerChain)

def LedgerChain.head : LedgerChain → Option Nat
  | .empty frame => frame
  | .step frame _ _ => some frame

def LedgerChain.table : LedgerChain → List Nat
  | .empty _ => []
  | .step _ batch prior => prior.head.toList ++ batch

def LedgerChain.chunks : LedgerChain → List Nat
  | .empty _ => []
  | .step _ batch prior => batch ++ prior.chunks

def LedgerChain.roster : LedgerChain → List Nat
  | .empty frame => frame.toList
  | .step frame batch prior => frame :: (batch ++ prior.roster)

/-- One stage writes at most 256 new locators and one predecessor link. -/
theorem append_table_bound (prior : LedgerChain) (frame : Nat) (batch : List Nat)
    (bounded : batch.length ≤ 256) :
    (LedgerChain.step frame batch prior).table.length ≤ 257 := by
  have predecessor : prior.head.toList.length ≤ 1 := by
    cases prior.head <;> simp
  simp only [LedgerChain.table, List.length_append]
  omega

/-- Copying the previous roster exceeds the bound at the second full stage. -/
theorem flat_append_exceeds_table_bound :
    ((LedgerChain.step 0 (List.range 256) (.empty none)).roster ++
      (List.range 256).map (· + 256)).length > 257 := by
  simp [LedgerChain.roster]

/-- Keeping the predecessor route preserves the entire roster it reaches. -/
theorem append_preserves_reach (prior : LedgerChain) (frame record : Nat) (batch : List Nat)
    (h : record ∈ prior.roster) : record ∈ (LedgerChain.step frame batch prior).roster := by
  simp [LedgerChain.roster, h]

/-- Every input in the same accepted batch is carried by the new frame. -/
theorem append_lists_batch (prior : LedgerChain) (frame record : Nat) (batch : List Nat)
    (h : record ∈ batch) : record ∈ (LedgerChain.step frame batch prior).table := by
  simp [LedgerChain.table, h]

/-- The ledger transition follows the new records in the WAL. The stage
acknowledgement makes that prefix survive a power loss. -/
def stagedRecovery (source : LedgerChain) (ledgerStep : Option LedgerChain)
    (fullBarrier : Bool) : LedgerChain :=
  if fullBarrier then ledgerStep.getD source else source

theorem fully_synced_stage_recovers_batch (prior : LedgerChain) (frame : Nat) (batch : List Nat) :
    (stagedRecovery prior (some (.step frame batch prior)) true).chunks =
      batch ++ prior.chunks := by
  rfl

theorem weak_barrier_can_lose_a_stage :
    (stagedRecovery (.empty none) (some (.step 0 [1] (.empty none))) false).chunks ≠ [1] := by
  decide

theorem chunk_in_roster (chain : LedgerChain) (record : Nat) :
    record ∈ chain.chunks → record ∈ chain.roster := by
  induction chain with
  | empty => simp [LedgerChain.chunks]
  | step frame batch prior ih =>
    simp only [LedgerChain.chunks, LedgerChain.roster, List.mem_cons, List.mem_append]
    intro h
    exact Or.inr (h.imp_right ih)

structure Store where
  runtime : Nat
  target : Value
  ledger : Ledger
  /-- Records with a live route. -/
  routed : List Nat

inductive Refusal
  | foreignSession
  | superseded
  | sessionMismatch
  | generationConflict
  | stagedMemberNotAdmitted
  | carriedMemberNotCurrent
  | notFresh
  deriving DecidableEq

inductive Member
  | carried (record : Nat)
  | staged (handle : Handle)
  | new (record : Nat)

/-- `kept` / the written record: the record a member lists. -/
def Member.record : Member → Nat
  | .carried record => record
  | .staged handle => handle.record
  | .new record => record

structure Publication where
  anchor : Nat
  expected : Nat
  members : List Member

/-- Drops the routes of `released`: physical reclamation of their extents. -/
def release (routed released : List Nat) : List Nat :=
  routed.filter fun record => decide (record ∉ released)

theorem mem_release {record : Nat} {routed released : List Nat} :
    record ∈ release routed released ↔ record ∈ routed ∧ record ∉ released := by
  simp [release]

/-- Clearing the ledger releases precisely the reachable records the final
value did not adopt. This includes predecessor frames. -/
theorem release_chain_roster (chain : LedgerChain) (record : Nat)
    (routed adopted : List Nat) :
    record ∈ release routed (chain.roster.filter fun r => decide (r ∉ adopted)) ↔
      record ∈ routed ∧ (record ∈ chain.roster → record ∈ adopted) := by
  simp [mem_release]

/-! ## Operations -/

/-- `begin_staging`: refuses a moved target, then empties the ledger of
whatever an earlier session left (`empty_ledger`) and names the new session. -/
def begin (st : Store) (session : Session) : Except Refusal Store :=
  if session.runtime ≠ st.runtime then .error .foreignSession
  else if session.expected ≠ st.target.generation then .error .generationConflict
  else .ok { st with
    ledger := { owner := some session, members := [] }
    routed := release st.routed st.ledger.members }

/-- `stage`: the chunk's record is written, then the ledger step lists it. -/
def stage (st : Store) (session : Session) (record : Nat) : Except Refusal (Store × Handle) :=
  if session.runtime ≠ st.runtime then .error .foreignSession
  else if st.ledger.owner ≠ some session then .error .superseded
  else if record ∈ st.routed then .error .notFresh
  else .ok ({ st with
    ledger := { st.ledger with members := record :: st.ledger.members }
    routed := record :: st.routed }, { session, record })

theorem stage_chain_projection {st st' : Store} {session : Session} {record frame : Nat}
    {handle : Handle} {prior : LedgerChain} (old : prior.chunks = st.ledger.members)
    (h : stage st session record = .ok (st', handle)) :
    (LedgerChain.step frame [record] prior).chunks = st'.ledger.members := by
  unfold stage at h
  split at h <;> try contradiction
  split at h <;> try contradiction
  split at h <;> try contradiction
  cases h
  simp [LedgerChain.chunks, old]

/-- `abort` / `empty_ledger`: releases every ledgered record. -/
def abort (st : Store) (session : Session) : Except Refusal Store :=
  if session.runtime ≠ st.runtime then .error .foreignSession
  else if st.ledger.owner ≠ some session then .error .superseded
  else .ok { st with
    ledger := { owner := none, members := [] }
    routed := release st.routed st.ledger.members }

/-- A staged member is admitted only when this session staged it and the
ledger still lists its record (`decide_adoption`). -/
def admitsStaged (st : Store) (session : Session) : Member → Bool
  | .staged handle => handle.session = session ∧ handle.record ∈ st.ledger.members
  | _ => true

def admitsCarried (st : Store) : Member → Bool
  | .carried record => record ∈ st.target.members
  | _ => true

def freshNew (st : Store) : Member → Bool
  | .new record => record ∉ st.routed
  | _ => true

/-- The finalizing publication. Its anchor step advances target and ledger in
one root step: the new target lists every member, the ledger is emptied, and
what neither keeps is released (`released_except` for the ledger, the
displaced members for the target). -/
def finalize (st : Store) (session : Session) (p : Publication) : Except Refusal Store :=
  if p.anchor ≠ session.anchor ∨ p.expected ≠ session.expected then .error .sessionMismatch
  else if session.runtime ≠ st.runtime then .error .foreignSession
  else if p.expected ≠ st.target.generation then .error .generationConflict
  else if st.ledger.owner ≠ some session then .error .superseded
  else if !p.members.all (admitsStaged st session) then .error .stagedMemberNotAdmitted
  else if !p.members.all (admitsCarried st) then .error .carriedMemberNotCurrent
  else if !p.members.all (freshNew st) then .error .notFresh
  else
    let listed := p.members.map Member.record
    let fresh := (p.members.filter fun m => match m with | .new _ => true | _ => false).map
      Member.record
    .ok { st with
      target := { generation := st.target.generation + 1, members := listed }
      ledger := { owner := none, members := [] }
      routed := release (fresh ++ st.routed)
        ((st.target.members ++ st.ledger.members).filter fun r => decide (r ∉ listed)) }

/-- An ordinary publication admits no staged member. -/
def ordinaryAdmits (p : Publication) : Except Refusal Unit :=
  if p.members.any (fun m => match m with | .staged _ => true | _ => false) then
    .error .stagedMemberNotAdmitted
  else .ok ()

/-- A crash or reopen keeps durable state and starts a new runtime
incarnation; in-memory sessions are gone. -/
def crash (st : Store) : Store := { st with runtime := st.runtime + 1 }

/-! ## The single commit point -/

theorem begin_keeps_target {st st' : Store} {s : Session} (h : begin st s = .ok st') :
    st'.target = st.target := by
  unfold begin at h
  split at h; · cases h
  split at h; · cases h
  cases h; rfl

theorem stage_keeps_target {st st' : Store} {s : Session} {r : Nat} {hd : Handle}
    (h : stage st s r = .ok (st', hd)) : st'.target = st.target := by
  unfold stage at h
  split at h; · cases h
  split at h; · cases h
  split at h; · cases h
  cases h; rfl

theorem abort_keeps_target {st st' : Store} {s : Session} (h : abort st s = .ok st') :
    st'.target = st.target := by
  unfold abort at h
  split at h; · cases h
  split at h; · cases h
  cases h; rfl

theorem crash_keeps_target (st : Store) : (crash st).target = st.target := rfl

/-- Every operation but `finalize`. -/
inductive Op
  | beginning (session : Session)
  | staging (session : Session) (record : Nat)
  | aborting (session : Session)
  | crashing

/-- One non-finalizing operation; a refusal keeps the store. -/
def Op.run (st : Store) : Op → Store
  | .beginning s => match begin st s with | .ok st' => st' | .error _ => st
  | .staging s r => match stage st s r with | .ok (st', _) => st' | .error _ => st
  | .aborting s => match abort st s with | .ok st' => st' | .error _ => st
  | .crashing => crash st

theorem run_keeps_target (st : Store) (op : Op) : (op.run st).target = st.target := by
  cases op with
  | beginning s =>
    simp only [Op.run]; split
    · exact begin_keeps_target ‹_›
    · rfl
  | staging s r =>
    simp only [Op.run]; split
    · exact stage_keeps_target ‹_›
    · rfl
  | aborting s =>
    simp only [Op.run]; split
    · exact abort_keeps_target ‹_›
    · rfl
  | crashing => rfl

/-- Staging, aborting, abandoning and crashing in any order leave the prior
value untouched: only the finalizing anchor advance moves it. -/
theorem trace_keeps_target (st : Store) (ops : List Op) :
    (ops.foldl Op.run st).target = st.target := by
  induction ops generalizing st with
  | nil => rfl
  | cons op rest ih => simp only [List.foldl_cons]; rw [ih, run_keeps_target]

/-- The finalizing step advances the target by exactly one generation to
exactly the published members, and empties the ledger in the same step. -/
theorem finalize_commits {st st' : Store} {s : Session} {p : Publication}
    (h : finalize st s p = .ok st') :
    st'.target = { generation := st.target.generation + 1, members := p.members.map Member.record }
      ∧ st'.ledger.members = [] ∧ st'.ledger.owner = none ∧ p.expected = st.target.generation := by
  unfold finalize at h
  split at h; · cases h
  split at h; · cases h
  split at h; · cases h
  split at h; · cases h
  split at h; · cases h
  split at h; · cases h
  split at h; · cases h
  cases h
  refine ⟨rfl, rfl, rfl, ?_⟩
  simpa using ‹¬p.expected ≠ st.target.generation›

/-! ## Fail-closed refusal -/

theorem stage_refuses_foreign (st : Store) (s : Session) (r : Nat) (foreign : s.runtime ≠ st.runtime) :
    stage st s r = .error .foreignSession := by
  simp [stage, foreign]

theorem stage_refuses_superseded (st : Store) (s : Session) (r : Nat)
    (here : s.runtime = st.runtime) (other : st.ledger.owner ≠ some s) :
    stage st s r = .error .superseded := by
  simp [stage, here, other]

theorem abort_refuses_foreign (st : Store) (s : Session) (foreign : s.runtime ≠ st.runtime) :
    abort st s = .error .foreignSession := by
  simp [abort, foreign]

theorem finalize_refuses_mismatch (st : Store) (s : Session) (p : Publication)
    (mismatch : p.anchor ≠ s.anchor ∨ p.expected ≠ s.expected) :
    finalize st s p = .error .sessionMismatch := by
  simp [finalize, mismatch]

theorem finalize_refuses_foreign (st : Store) (s : Session) (p : Publication)
    (same : p.anchor = s.anchor ∧ p.expected = s.expected) (foreign : s.runtime ≠ st.runtime) :
    finalize st s p = .error .foreignSession := by
  simp [finalize, same.1, same.2, foreign]

theorem finalize_refuses_stale (st : Store) (s : Session) (p : Publication)
    (same : p.anchor = s.anchor ∧ p.expected = s.expected) (here : s.runtime = st.runtime)
    (moved : p.expected ≠ st.target.generation) :
    finalize st s p = .error .generationConflict := by
  have moved : s.expected ≠ st.target.generation := same.2 ▸ moved
  simp [finalize, same.1, same.2, here, moved]

/-- Another session's member, or a handle whose record the ledger does not
list (a forged or already-released one), refuses the whole publication. -/
theorem finalize_refuses_forged (st : Store) (s : Session) (p : Publication) (hd : Handle)
    (same : p.anchor = s.anchor ∧ p.expected = s.expected) (here : s.runtime = st.runtime)
    (current : p.expected = st.target.generation) (owned : st.ledger.owner = some s)
    (listed : Member.staged hd ∈ p.members)
    (forged : hd.session ≠ s ∨ hd.record ∉ st.ledger.members) :
    finalize st s p = .error .stagedMemberNotAdmitted := by
  have bad : (p.members.all (admitsStaged st s)) = false := by
    rw [List.all_eq_false]
    refine ⟨_, listed, ?_⟩
    simp only [admitsStaged, decide_eq_true_eq]
    rintro ⟨same, mem⟩
    cases forged with
    | inl other => exact other same
    | inr missing => exact missing mem
  have current : s.expected = st.target.generation := same.2 ▸ current
  simp [finalize, same.1, same.2, here, current, owned, bad]

theorem ordinary_refuses_staged (p : Publication) (hd : Handle) (listed : Member.staged hd ∈ p.members) :
    ordinaryAdmits p = .error .stagedMemberNotAdmitted := by
  have : p.members.any (fun m => match m with | .staged _ => true | _ => false) = true :=
    List.any_eq_true.mpr ⟨_, listed, rfl⟩
  simp [ordinaryAdmits, this]

/-! ## Mixed member resolution -/

/-- How the checkpoint transport places one member of the next value. -/
inductive Resolved
  | carried (key record : Nat)
  | staged (key : Nat) (handle : Handle)
  | new (key : Nat)

def Resolved.key : Resolved → Nat
  | .carried key _ => key
  | .staged key _ => key
  | .new key => key

/-- `plan`: carried where the previous value holds the key, adopted where
this checkpoint's staging session holds it, new otherwise. -/
def resolve (previous : List (Nat × Nat)) (staged : List (Nat × Handle)) (key : Nat) : Resolved :=
  match previous.lookup key with
  | some record => .carried key record
  | none =>
    match staged.lookup key with
    | some handle => .staged key handle
    | none => .new key

theorem resolve_key (previous : List (Nat × Nat)) (staged : List (Nat × Handle)) (key : Nat) :
    (resolve previous staged key).key = key := by
  unfold resolve
  split
  · rfl
  · split <;> rfl

/-- The mixed value lists exactly the requested contents, in order: the same
listing a one-shot publication writing every member new would produce. -/
theorem plan_lists_requested (previous : List (Nat × Nat)) (staged : List (Nat × Handle))
    (keys : List Nat) : (keys.map (resolve previous staged)).map Resolved.key = keys := by
  induction keys with
  | nil => rfl
  | cons key rest ih => simp only [List.map_cons, resolve_key]; simp only [List.map_map] at ih ⊢; exact congrArg _ ih

/-- What one resolved member reads back: a carried or staged record's stored
content, or the bytes a new member writes for its key. -/
def reads (holds : Nat → Nat) : Resolved → Nat
  | .carried _ record => holds record
  | .staged _ handle => holds handle.record
  | .new key => key

/-- Records are content-addressed: every previous and staged record holds the
content its key names. Then every member reads exactly its key's content. -/
theorem plan_reads_requested (holds : Nat → Nat) (previous : List (Nat × Nat))
    (staged : List (Nat × Handle))
    (prevAddressed : ∀ key record, previous.lookup key = some record → holds record = key)
    (stagedAddressed : ∀ key handle, staged.lookup key = some handle → holds handle.record = key)
    (keys : List Nat) : keys.map (reads holds ∘ resolve previous staged) = keys := by
  induction keys with
  | nil => rfl
  | cons key rest ih =>
    simp only [List.map_cons, ih, Function.comp, List.cons.injEq, and_true]
    unfold resolve
    split
    · exact prevAddressed _ _ ‹_›
    · split
      · exact stagedAddressed _ _ ‹_›
      · rfl

/-- A key the previous value holds is carried, even when also staged: the
staged copy is not adopted and finalize releases it. -/
theorem resolve_carries_first (previous : List (Nat × Nat)) (staged : List (Nat × Handle))
    (key record : Nat) (held : previous.lookup key = some record) :
    resolve previous staged key = .carried key record := by
  simp [resolve, held]

/-- What one placed member adds to the bill: a new member's bytes. -/
def newCost (size : Nat → Nat) : Resolved → Nat
  | .new key => size key
  | _ => 0

/-- `bill`: the member table plus the bytes of new members only. -/
def transportBill (table : Nat) (size : Nat → Nat) (plan : List Resolved) : Nat :=
  table + (plan.map (newCost size)).sum

/-- Carried and staged members add nothing: staged bytes left memory when
they were staged, before the final anchor advance. -/
theorem transport_bill_new_only (table : Nat) (size : Nat → Nat) (plan : List Resolved)
    (noneNew : ∀ r ∈ plan, ∀ key, r ≠ .new key) : transportBill table size plan = table := by
  induction plan with
  | nil => simp [transportBill]
  | cons r rest ih =>
    have tail := ih (fun x mem => noneNew x (List.mem_cons_of_mem _ mem))
    have head : newCost size r = 0 := by
      cases r with
      | new key => exact absurd rfl (noneNew _ List.mem_cons_self key)
      | carried => rfl
      | staged => rfl
    simp only [transportBill, List.map_cons, List.sum_cons, head, Nat.zero_add] at tail ⊢
    exact tail

theorem transport_bill_le_one_shot (table : Nat) (size : Nat → Nat) (keys : List Nat)
    (previous : List (Nat × Nat)) (staged : List (Nat × Handle)) :
    transportBill table size (keys.map (resolve previous staged)) ≤ table + (keys.map size).sum := by
  have each : ∀ key, newCost size (resolve previous staged key) ≤ size key := by
    intro key
    unfold resolve
    split
    · exact Nat.zero_le _
    · split
      · exact Nat.zero_le _
      · exact Nat.le_refl _
  unfold transportBill
  apply Nat.add_le_add_left
  induction keys with
  | nil => simp
  | cons key rest ih =>
    simp only [List.map_cons, List.sum_cons] at ih ⊢
    exact Nat.add_le_add (each key) ih

/-! ## Peak memory -/

/-- The request's memory meter: bytes resident and the highest it has been. -/
structure Meter where
  resident : Nat
  peak : Nat

def charge (m : Meter) (bytes : Nat) : Meter :=
  { resident := m.resident + bytes, peak := max m.peak (m.resident + bytes) }

/-- Stages chunks one by one; `dropping` returns each chunk's reservation
once `stage` has made it durable, before the next chunk is serialized. -/
def stageAll (dropping : Bool) : Meter → List Nat → Meter
  | m, [] => m
  | m, chunk :: rest =>
    let charged := charge m chunk
    stageAll dropping (if dropping then { charged with resident := m.resident } else charged) rest

theorem dropping_resident (m : Meter) (chunks : List Nat) :
    (stageAll true m chunks).resident = m.resident := by
  induction chunks generalizing m with
  | nil => rfl
  | cons chunk rest ih => simp only [stageAll, ite_true]; exact ih _

/-- With reservations dropped between stages, the peak is one chunk above
where staging began, however many chunks there are. -/
theorem dropping_peak_le (bound : Nat) (m : Meter) (chunks : List Nat)
    (bounded : ∀ chunk ∈ chunks, chunk ≤ bound) :
    (stageAll true m chunks).peak ≤ max m.peak (m.resident + bound) := by
  induction chunks generalizing m with
  | nil => exact Nat.le_max_left _ _
  | cons chunk rest ih =>
    simp only [stageAll, ite_true]
    have step := ih { charge m chunk with resident := m.resident }
      (fun c mem => bounded c (List.mem_cons_of_mem _ mem))
    have chunkLe := bounded chunk List.mem_cons_self
    simp only [charge] at step
    refine Nat.le_trans step ?_
    apply Nat.max_le.mpr
    refine ⟨Nat.max_le.mpr ⟨Nat.le_max_left _ _, ?_⟩, Nat.le_max_right _ _⟩
    exact Nat.le_trans (Nat.add_le_add_left chunkLe _) (Nat.le_max_right _ _)

theorem holding_resident (m : Meter) (chunks : List Nat) :
    (stageAll false m chunks).resident = m.resident + chunks.sum := by
  induction chunks generalizing m with
  | nil => simp [stageAll]
  | cons chunk rest ih =>
    simp only [stageAll, Bool.false_eq_true, ite_false, ih, charge, List.sum_cons]; omega

theorem holding_peak_ge_resident (m : Meter) (chunks : List Nat) (start : m.resident ≤ m.peak) :
    (stageAll false m chunks).resident ≤ (stageAll false m chunks).peak := by
  induction chunks generalizing m with
  | nil => exact start
  | cons chunk rest ih =>
    simp only [stageAll, Bool.false_eq_true, ite_false]
    exact ih _ (Nat.le_max_right _ _)

/-- Holding every chunk until publication peaks at their sum. -/
theorem holding_peak_ge_sum (chunks : List Nat) :
    chunks.sum ≤ (stageAll false ⟨0, 0⟩ chunks).peak := by
  have := holding_peak_ge_resident ⟨0, 0⟩ chunks (Nat.le_refl 0)
  rw [holding_resident] at this
  simpa using this

/-- The Rust court's shape: sixteen 2 MiB chunks under a 5 MiB ceiling stage
within the ceiling, while holding them would need more than three ceilings. -/
theorem sixteen_chunks_under_ceiling :
    (stageAll true ⟨0, 0⟩ (List.replicate 16 2)).peak ≤ 5
      ∧ 3 * 5 < (stageAll false ⟨0, 0⟩ (List.replicate 16 2)).peak := by
  constructor
  · have := dropping_peak_le 2 ⟨0, 0⟩ (List.replicate 16 2)
      (fun c mem => Nat.le_of_eq (List.eq_of_mem_replicate mem))
    exact Nat.le_trans this (by decide)
  · exact Nat.lt_of_lt_of_le (by decide) (holding_peak_ge_sum (List.replicate 16 2))

/-! ## Reclamation -/

/-- Every listed record is routed, and no record is listed by both the ledger
and the target (anchor locality). -/
def Inv (st : Store) : Prop :=
  (∀ r ∈ st.target.members, r ∈ st.routed)
    ∧ (∀ r ∈ st.ledger.members, r ∈ st.routed)
    ∧ (∀ r ∈ st.ledger.members, r ∉ st.target.members)

/-- Abort releases exactly the ledgered records; every live member keeps its
route. -/
theorem abort_releases_exactly {st st' : Store} {s : Session} (inv : Inv st)
    (h : abort st s = .ok st') :
    (∀ r, (r ∈ st.routed ∧ r ∉ st'.routed) ↔ r ∈ st.ledger.members)
      ∧ (∀ r ∈ st'.target.members, r ∈ st'.routed) ∧ st'.ledger.members = [] := by
  unfold abort at h
  split at h; · cases h
  split at h; · cases h
  cases h
  refine ⟨fun r => ?_, fun r mem => ?_, rfl⟩
  · simp only [mem_release, not_and, Classical.not_not]
    exact ⟨fun ⟨routed, gone⟩ => gone routed, fun mem => ⟨inv.2.1 r mem, fun _ => mem⟩⟩
  · exact mem_release.mpr ⟨inv.1 r mem, fun inLedger => inv.2.2 r inLedger mem⟩

/-- The first `begin` after an abandoned or crashed session releases exactly
what that session ledgered, and no live member. -/
theorem begin_releases_exactly {st st' : Store} {s : Session} (inv : Inv st)
    (h : begin st s = .ok st') :
    (∀ r, (r ∈ st.routed ∧ r ∉ st'.routed) ↔ r ∈ st.ledger.members)
      ∧ (∀ r ∈ st'.target.members, r ∈ st'.routed) ∧ st'.target = st.target
      ∧ st'.ledger.members = [] ∧ st'.ledger.owner = some s := by
  unfold begin at h
  split at h; · cases h
  split at h; · cases h
  cases h
  refine ⟨fun r => ?_, fun r mem => ?_, rfl, rfl, rfl⟩
  · simp only [mem_release, not_and, Classical.not_not]
    exact ⟨fun ⟨routed, gone⟩ => gone routed, fun mem => ⟨inv.2.1 r mem, fun _ => mem⟩⟩
  · exact mem_release.mpr ⟨inv.1 r mem, fun inLedger => inv.2.2 r inLedger mem⟩

/-- After a crash the earlier session is foreign, and the new incarnation's
first `begin` reclaims exactly its orphans while the prior value stands. -/
theorem crash_then_begin {st st' : Store} (old s : Session) (r : Nat) (inv : Inv st)
    (wasCurrent : old.runtime = st.runtime) (h : begin (crash st) s = .ok st') :
    stage (crash st) old r = .error .foreignSession
      ∧ (∀ x, (x ∈ st.routed ∧ x ∉ st'.routed) ↔ x ∈ st.ledger.members)
      ∧ st'.target = st.target := by
  refine ⟨stage_refuses_foreign _ _ _ (by simp [crash, wasCurrent]), ?_⟩
  have ⟨exact, _, target, _⟩ := begin_releases_exactly (st := crash st) inv h
  exact ⟨exact, target⟩

/-- Finalize releases every ledgered record it does not adopt, keeps the
route of every record the new value lists, and leaves the ledger empty. -/
theorem finalize_releases {st st' : Store} {s : Session} {p : Publication} (inv : Inv st)
    (h : finalize st s p = .ok st') :
    (∀ r ∈ st.ledger.members, r ∉ p.members.map Member.record → r ∉ st'.routed)
      ∧ (∀ r ∈ st'.target.members, r ∈ st'.routed) ∧ st'.ledger.members = [] := by
  unfold finalize at h
  split at h; · cases h
  split at h; · cases h
  split at h; · cases h
  split at h; · cases h
  split at h; · cases h
  rename_i stagedOk
  split at h; · cases h
  rename_i carriedOk
  split at h; · cases h
  cases h
  refine ⟨fun r mem dropped inRel => ?_, fun r mem => ?_, rfl⟩
  · exact (mem_release.mp inRel).2
      (List.mem_filter.mpr ⟨List.mem_append_right _ mem, decide_eq_true dropped⟩)
  · have stagedAll : ∀ m ∈ p.members, admitsStaged st s m = true := by
      simpa [List.all_eq_true] using stagedOk
    have carriedAll : ∀ m ∈ p.members, admitsCarried st m = true := by
      simpa [List.all_eq_true] using carriedOk
    refine mem_release.mpr ⟨?_, fun inRel => of_decide_eq_true (List.mem_filter.mp inRel).2 mem⟩
    obtain ⟨m, inMembers, rfl⟩ := List.mem_map.mp mem
    cases m with
    | new record =>
      exact List.mem_append_left _
        (List.mem_map.mpr ⟨.new record, List.mem_filter.mpr ⟨inMembers, rfl⟩, rfl⟩)
    | carried record =>
      have := carriedAll _ inMembers
      simp only [admitsCarried, decide_eq_true_eq] at this
      exact List.mem_append_right _ (inv.1 _ this)
    | staged hd =>
      have := stagedAll _ inMembers
      simp only [admitsStaged, decide_eq_true_eq] at this
      exact List.mem_append_right _ (inv.2.1 _ this.2)

/-! ## The invariant holds across every operation -/

theorem inv_begin {st st' : Store} {s : Session} (inv : Inv st) (h : begin st s = .ok st') :
    Inv st' := by
  have ⟨_, live, _, empty, _⟩ := begin_releases_exactly inv h
  exact ⟨live, by simp [empty], by simp [empty]⟩

theorem inv_abort {st st' : Store} {s : Session} (inv : Inv st) (h : abort st s = .ok st') :
    Inv st' := by
  have ⟨_, live, empty⟩ := abort_releases_exactly inv h
  exact ⟨live, by simp [empty], by simp [empty]⟩

theorem inv_finalize {st st' : Store} {s : Session} {p : Publication} (inv : Inv st)
    (h : finalize st s p = .ok st') : Inv st' := by
  have ⟨_, live, empty⟩ := finalize_releases inv h
  exact ⟨live, by simp [empty], by simp [empty]⟩

theorem inv_stage {st st' : Store} {s : Session} {r : Nat} {hd : Handle} (inv : Inv st)
    (h : stage st s r = .ok (st', hd)) : Inv st' := by
  unfold stage at h
  split at h; · cases h
  split at h; · cases h
  split at h; · cases h
  rename_i fresh
  cases h
  refine ⟨fun x mem => List.mem_cons_of_mem _ (inv.1 x mem), fun x mem => ?_, fun x mem => ?_⟩
  · cases List.mem_cons.mp mem with
    | inl same => exact same ▸ List.mem_cons_self
    | inr old => exact List.mem_cons_of_mem _ (inv.2.1 x old)
  · cases List.mem_cons.mp mem with
    | inl same => exact fun listed => fresh (same ▸ inv.1 x listed)
    | inr old => exact inv.2.2 x old

theorem inv_crash {st : Store} (inv : Inv st) : Inv (crash st) := inv

end AnchoredStagedMembers
