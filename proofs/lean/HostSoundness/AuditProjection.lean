/-!
# An exported history leaves nothing out and names who answered

A home's log holds one record per publication. The audit export reads each
record once and says what it was, who answered for it, every row it wrote and
every effect it asked for. An operator audit, broken glass or a resumed probe,
travels as an effect with a reserved destination, and the export reads it as
what it is or refuses the whole history.

`nothing_is_left_out` is the claim: what was logged can be read back from what
was exported, but for the fields listed below as dropped. `unattributed_iff_nobody_is_named` is the other half: a
publication goes unattributed only when its record names no one.
-/

/- Assumptions & Code-Path Map
System guarantee: `one_publication_for_each_record`, `nothing_is_left_out`,
`unattributed_iff_nobody_is_named`, `a_commit_answers_to_its_own_account`,
`an_elevation_names_who_was_elevated` and `an_unreadable_audit_refuses_the_export`.

Assumptions:
  A1 The log holds every publication, once and in stamp order: the WAL's own
     guarantee, SealedWalReceipt.lean and AuditSequence.lean in
     proofs/lean/store.
  A2 An action cannot address an intent to the reserved destination:
     `commit` in crates/worth-relational/src/commit/stages.rs refuses it as
     forged. So an operator audit in the log is one the home wrote.
  A3 The log names no principal for a branch move, a fork, a deletion or a
     home-only write. They are exported as unattributed because nobody is
     recorded, which docs/build-an-application.md tells an auditor.
     `a_move_records_nobody` states it.
  A4 Neither operator audit's encoding decodes as the other's, so one filed
     under the other's operation refuses the export as malformed and cannot
     be lost in silence.
  A5 An operator audit is read by its operation alone, which names its kind
     and never its subject: `AuditEffect::of`
     (crates/worth-home/src/audit.rs) reads elevations under one operation
     and resumptions under another, whatever effect a resumption resumed.
     Mutant `audit: a resumption filed under the elevation's operation is
     believed`.

Modeled Rust paths:
  - crates/worth-home/src/audit.rs (`audit_publications`, `AuditEffect::of`,
    `AuditEffect::intent`)
  - crates/worth-home/src/probe_resumption.rs (`ProbeResumption::decode`)
  - crates/worth-home/src/break_glass.rs (`BreakGlassAudit::decode`)
  - crates/worth-relational/src/commit/record.rs (`merge_source`)

Unmodeled Rust paths:
  - Logged fields the export drops, so nothing here says an auditor sees them
    (crates/worth-home/src/audit.rs reads past each):
    - a commit's kind, which tells a revert, a pick, a transition and a
      reconciliation from an ordinary commit, and the commit a pick took its
      change from unless the account names it;
    - a commit's undo group, its counter contributions, its derived rows and
      the digest of the rules it was checked against;
    - the commit an undo or redo moved to, and the branch that keeps an undone
      future;
    - the branch a fast-forward or a merge came from, the sharing a branch was
      given, and a fork's source branch, durability and gesture.
  - The blobs a record names must be in the archived range's inventory:
    crates/worth-home/src/audit.rs refuses the export otherwise. It can only
    refuse.
  - How a row key, cell or audit payload is encoded.
  - Which of a landing's rows only took its clock and kept their value
    (`restamped`, crates/worth-relational/src/rows/codec/wire.rs). The export
    lists them with the rest and does not mark them.
  - The signed package the history travels in: `AuditVerifier`
    (crates/worth-devtools/src/audit.rs).

Conformance:
  - `auditVector` is replayed by crates/worth-home/tests/suite/audit_vectors.rs
    against an archive of a real home: every event, every account and every
    readable effect. The refusals are modeled only: no public path writes an
    audit the home cannot read.

Rust witnesses:
  crates/worth-home/tests/suite/audit_vectors.rs::an_archive_exports_every_publication_as_the_lean_model_says
-/

namespace AuditProjection

/-! ## What the log holds -/

structure Write where
  key : Nat
  home : Bool
  after : Option Nat
deriving Repr, DecidableEq

inductive Advance | user | merge | adopt
deriving Repr, DecidableEq

inductive Movement | fastForward (to : Nat) | share | undo | redo
deriving Repr, DecidableEq

/-- What an intent carries, as its first bytes say. -/
inductive Payload
  | blob (id : Nat)
  | resumption (effect generation : Nat)
  | tornResumption
  | elevation (principal : Nat)
  | bytes (content : Nat)
deriving Repr, DecidableEq

structure Intent where
  destination : Nat
  operation : Nat
  payload : Payload
deriving Repr, DecidableEq

inductive Delta
  | commit (branch : Nat) (advance : Advance) (source account : Option Nat)
      (writes home : List Write) (effects : List Intent)
  | move (branch : Nat) (movement : Movement) (home : List Write) (effects : List Intent)
  | fork (branch : Nat) (home : List Write)
  | delete (branch : Nat) (home : List Write)
  | home (writes : List Write) (effects : List Intent)
  | incarnation (number : Nat)
deriving Repr, DecidableEq

structure Record where
  stamp : Nat
  clock : Nat
  delta : Delta
deriving Repr, DecidableEq

/-! ## What an auditor reads -/

inductive Event
  | commit | merge | adopt | fastForward | undo | redo | share | fork | delete | home
  | incarnation (number : Nat)
deriving Repr, DecidableEq

inductive Account | unattributed | recorded (who : Nat) | elevated (who : Nat)
deriving Repr, DecidableEq

inductive Effect
  | elevated (principal : Nat)
  | probeResumed (effect generation : Nat)
  | outbound (intent : Intent)
deriving Repr, DecidableEq

inductive Fault | resumption | elevation | unknown
deriving Repr, DecidableEq

structure Publication where
  stamp : Nat
  clock : Nat
  event : Event
  target : Option Nat
  source : Option Nat
  account : Account
  writes : List Write
  effects : List Effect
deriving Repr, DecidableEq

deriving instance DecidableEq for Except

/-- The destination reserved to operator audits. -/
def auditDestination : Nat := 18446744073709551615

/-- The operation an elevation is filed under. -/
def elevate : Nat := 1

/-- The operation a resumption is filed under, whatever effect it resumed. -/
def resume : Nat := 2

/-- `AuditEffect::of`: an operator audit's operation says which audit it is,
and its payload must be that audit. -/
def read (i : Intent) : Except Fault Effect :=
  if i.destination ≠ auditDestination then .ok (.outbound i) else
  if i.operation = elevate then
    match i.payload with
    | .elevation principal => .ok (.elevated principal)
    | _ => .error .elevation
  else if i.operation = resume then
    match i.payload with
    | .resumption effect generation => .ok (.probeResumed effect generation)
    | _ => .error .resumption
  else .error .unknown

structure Reading where
  event : Event
  target : Option Nat
  source : Option Nat
  own : Option Nat
  rows : List Write
  intents : List Intent
deriving Repr, DecidableEq

/-- The one match over a logged delta. -/
def interpret : Delta → Reading
  | .commit branch advance source account writes home effects =>
    { event := match advance with
        | .user => .commit
        | .merge => .merge
        | .adopt => .adopt,
      target := some branch,
      source := if advance = .merge then source else none,
      own := account,
      rows := writes ++ home,
      intents := effects }
  | .move branch movement home effects =>
    { event := match movement with
        | .fastForward _ => .fastForward
        | .share => .share
        | .undo => .undo
        | .redo => .redo,
      target := some branch,
      source := match movement with
        | .fastForward to => some to
        | .share | .undo | .redo => none,
      own := none,
      rows := home,
      intents := effects }
  | .fork branch home => ⟨.fork, some branch, none, none, home, []⟩
  | .delete branch home => ⟨.delete, some branch, none, none, home, []⟩
  | .home writes effects => ⟨.home, none, none, none, writes, effects⟩
  | .incarnation number => ⟨.incarnation number, none, none, none, [], []⟩

/-- The first elevation answers for a publication nobody else answers for. -/
def accountTo (account : Account) (effect : Effect) : Account :=
  match account, effect with
  | .unattributed, .elevated principal => .elevated principal
  | account, _ => account

def recordedBy : Option Nat → Account
  | some who => .recorded who
  | none => .unattributed

/-- One record of `audit_publications`. -/
def project (r : Record) : Except Fault Publication := do
  let said := interpret r.delta
  let effects ← said.intents.mapM read
  pure
    { stamp := r.stamp, clock := r.clock, event := said.event,
      target := said.target, source := said.source,
      account := effects.foldl accountTo (recordedBy said.own),
      writes := said.rows, effects }

def exported (log : List Record) : Except Fault (List Publication) := log.mapM project

/-! ## What the log says, apart from how the export reads it -/

/-- Every row a delta logged, whichever of its lists holds it. -/
def logged : Delta → List Write
  | .commit _ _ _ _ writes home _ => writes ++ home
  | .move _ _ home _ | .fork _ home | .delete _ home => home
  | .home writes _ => writes
  | .incarnation _ => []

/-- Every intent a delta logged. -/
def asked : Delta → List Intent
  | .commit _ _ _ _ _ _ effects | .move _ _ _ effects | .home _ effects => effects
  | .fork .. | .delete .. | .incarnation _ => []

/-- The account a delta logged. Only a commit has room for one. -/
def ownAccount : Delta → Option Nat
  | .commit _ _ _ account _ _ _ => account
  | .move .. | .fork .. | .delete .. | .home .. | .incarnation _ => none

/-- The intent an exported effect came from. -/
def sent : Effect → Intent
  | .outbound intent => intent
  | .probeResumed effect generation =>
    ⟨auditDestination, resume, .resumption effect generation⟩
  | .elevated principal => ⟨auditDestination, elevate, .elevation principal⟩

def names : Effect → Option Nat
  | .elevated principal => some principal
  | .probeResumed .. | .outbound _ => none

/-! ## One publication for each record -/

theorem mapM_exact {α β ε : Type} (f : α → Except ε β) :
    ∀ (xs : List α) (ys : List β), xs.mapM f = .ok ys ↔ xs.map f = ys.map .ok
  | [], ys => by cases ys <;> simp [pure, Except.pure]
  | x :: xs, ys => by
    have ih := mapM_exact f xs
    rw [List.mapM_cons]
    cases hx : f x with
    | error e => cases ys <;> simp [hx, bind, Except.bind]
    | ok y =>
      cases hrest : xs.mapM f with
      | error e =>
        cases ys with
        | nil => simp [bind, Except.bind]
        | cons z zs =>
          have : xs.map f ≠ zs.map .ok := fun h => by simp [(ih zs).mpr h] at hrest
          simp [hx, bind, Except.bind, this]
      | ok rest =>
        cases ys with
        | nil => simp [bind, Except.bind, pure, Except.pure]
        | cons z zs =>
          have := ih zs
          rw [hrest] at this
          simp only [Except.ok.injEq] at this
          simp [hx, bind, Except.bind, pure, Except.pure, this]

theorem mapM_refuses {α β ε : Type} (f : α → Except ε β) :
    ∀ xs : List α, (∃ e, xs.mapM f = .error e) ↔ ∃ x ∈ xs, ∃ e, f x = .error e
  | [] => by simp [pure, Except.pure]
  | x :: xs => by
    have ih := mapM_refuses f xs
    rw [List.mapM_cons]
    cases hx : f x with
    | error e => simp [hx, bind, Except.bind]
    | ok y =>
      simp only [List.mem_cons, exists_eq_or_imp, hx, reduceCtorEq, exists_false, false_or, ← ih]
      cases xs.mapM f <;> simp [bind, Except.bind, pure, Except.pure]

/-- Publications and records pair off in order, each from its own record. -/
theorem one_publication_for_each_record (log : List Record) (history : List Publication) :
    exported log = .ok history ↔ log.map project = history.map .ok :=
  mapM_exact project log history

theorem project_ok {r : Record} {p : Publication} (h : project r = .ok p) :
    ∃ effects, (interpret r.delta).intents.mapM read = .ok effects ∧
      p = { stamp := r.stamp, clock := r.clock, event := (interpret r.delta).event,
            target := (interpret r.delta).target, source := (interpret r.delta).source,
            account := effects.foldl accountTo (recordedBy (interpret r.delta).own),
            writes := (interpret r.delta).rows, effects } := by
  cases hm : (interpret r.delta).intents.mapM read with
  | error e => simp [project, hm, bind, Except.bind] at h
  | ok effects =>
    simp only [project, hm, bind, Except.bind, pure, Except.pure, Except.ok.injEq] at h
    exact ⟨effects, rfl, h.symm⟩

theorem an_export_keeps_the_order (log : List Record) (history : List Publication)
    (h : exported log = .ok history) :
    history.map (·.stamp) = log.map (·.stamp) ∧ history.length = log.length := by
  have exact := (one_publication_for_each_record log history).mp h
  constructor
  · induction log generalizing history with
    | nil => cases history <;> simp_all
    | cons r log ih =>
      cases history with
      | nil => simp at exact
      | cons p history =>
        simp only [List.map_cons, List.cons.injEq] at exact
        obtain ⟨effects, _, hp⟩ := project_ok exact.1
        have rest := ih history ((one_publication_for_each_record log history).mpr exact.2) exact.2
        simp [rest, hp]
  · simpa using (congrArg List.length exact).symm

/-! ## Nothing is left out -/

theorem read_is_lossless {i : Intent} {e : Effect} (h : read i = .ok e) : sent e = i := by
  obtain ⟨destination, operation, payload⟩ := i
  unfold read at h
  split at h
  · cases h; rfl
  · rename_i hd
    have hd : destination = auditDestination := by simpa using hd
    subst hd
    split at h
    · rename_i he
      subst he
      cases payload <;> cases h <;> rfl
    · split at h
      · rename_i hr
        subst hr
        cases payload <;> cases h <;> rfl
      · cases h

theorem effects_are_lossless {intents : List Intent} {effects : List Effect}
    (h : intents.mapM read = .ok effects) : effects.map sent = intents := by
  have exact := (mapM_exact read intents effects).mp h
  clear h
  induction intents generalizing effects with
  | nil => cases effects <;> simp_all
  | cons i intents ih =>
    cases effects with
    | nil => simp at exact
    | cons e effects =>
      simp only [List.map_cons, List.cons.injEq] at exact
      simp [read_is_lossless exact.1, ih exact.2]

theorem interpret_reads_every_row (d : Delta) : (interpret d).rows = logged d := by
  cases d <;> rfl

theorem interpret_reads_every_intent (d : Delta) : (interpret d).intents = asked d := by
  cases d <;> rfl

theorem interpret_reads_the_account (d : Delta) : (interpret d).own = ownAccount d := by
  cases d <;> rfl

/-- Every row and every intent a record logged is exported once, in order. -/
theorem nothing_is_left_out {r : Record} {p : Publication} (h : project r = .ok p) :
    p.stamp = r.stamp ∧ p.clock = r.clock ∧ p.writes = logged r.delta ∧
      p.effects.map sent = asked r.delta := by
  obtain ⟨effects, hm, rfl⟩ := project_ok h
  refine ⟨rfl, rfl, interpret_reads_every_row _, ?_⟩
  rw [← interpret_reads_every_intent]
  exact effects_are_lossless hm

/-- What the whole log wrote and asked for is what the history says. -/
theorem a_history_holds_all_that_was_logged {log : List Record} {history : List Publication}
    (h : exported log = .ok history) :
    history.flatMap (·.writes) = log.flatMap (logged ·.delta) ∧
      history.flatMap (·.effects.map sent) = log.flatMap (asked ·.delta) := by
  have exact := (one_publication_for_each_record log history).mp h
  clear h
  induction log generalizing history with
  | nil => cases history <;> simp_all
  | cons r log ih =>
    cases history with
    | nil => simp at exact
    | cons p history =>
      simp only [List.map_cons, List.cons.injEq] at exact
      have head := nothing_is_left_out exact.1
      have rest := ih exact.2
      simp only [List.flatMap_cons, head.2.2.1, head.2.2.2, rest.1, rest.2, and_self]

/-! ## Who answered -/

theorem attribution_settles (effects : List Effect) (account : Account)
    (h : account ≠ .unattributed) : effects.foldl accountTo account = account := by
  induction effects with
  | nil => rfl
  | cons e effects ih => cases account <;> simp_all [accountTo]

theorem attribution_is_the_first_named (effects : List Effect) :
    effects.foldl accountTo .unattributed =
      match effects.findSome? names with
      | some who => .elevated who
      | none => .unattributed := by
  induction effects with
  | nil => rfl
  | cons e effects ih =>
    cases e <;> simp [names, accountTo, ih, attribution_settles, List.findSome?_cons]

/-- A publication goes unattributed exactly when its record names no one. -/
theorem unattributed_iff_nobody_is_named {r : Record} {p : Publication}
    (h : project r = .ok p) :
    p.account = .unattributed ↔ ownAccount r.delta = none ∧ ∀ e ∈ p.effects, names e = none := by
  obtain ⟨effects, _, rfl⟩ := project_ok h
  simp only [interpret_reads_the_account]
  cases ownAccount r.delta with
  | some who => simp [recordedBy, attribution_settles]
  | none =>
    simp only [recordedBy, attribution_is_the_first_named, true_and]
    cases hn : effects.findSome? names with
    | none => simpa using hn
    | some who =>
      obtain ⟨e, he, hw⟩ := List.exists_of_findSome?_eq_some hn
      simp only [reduceCtorEq, false_iff]
      intro none
      simp [none e he] at hw

/-- A commit that recorded an account answers to it, whatever else it did. -/
theorem a_commit_answers_to_its_own_account {r : Record} {p : Publication} {who : Nat}
    (h : project r = .ok p) (own : ownAccount r.delta = some who) :
    p.account = .recorded who := by
  obtain ⟨effects, _, rfl⟩ := project_ok h
  simp [interpret_reads_the_account, own, recordedBy, attribution_settles]

/-- The principal an elevation is accounted to is one the record elevated. -/
theorem an_elevation_names_who_was_elevated {r : Record} {p : Publication} {who : Nat}
    (h : project r = .ok p) (elevated : p.account = .elevated who) :
    ownAccount r.delta = none ∧
      ⟨auditDestination, elevate, .elevation who⟩ ∈ asked r.delta := by
  have kept := (nothing_is_left_out h).2.2.2
  obtain ⟨effects, _, rfl⟩ := project_ok h
  simp only [interpret_reads_the_account] at elevated
  cases own : ownAccount r.delta with
  | some other => simp [own, recordedBy, attribution_settles] at elevated
  | none =>
    simp only [own, recordedBy, attribution_is_the_first_named] at elevated
    refine ⟨rfl, ?_⟩
    cases hn : effects.findSome? names with
    | none => simp [hn] at elevated
    | some named =>
      simp only [hn, Account.elevated.injEq] at elevated
      subst elevated
      obtain ⟨e, he, hw⟩ := List.exists_of_findSome?_eq_some hn
      rw [← kept]
      refine List.mem_map.mpr ⟨e, he, ?_⟩
      cases e <;> simp_all [names, sent]

/-- Broken glass is never exported as nobody's doing. -/
theorem an_elevation_is_never_unattributed {r : Record} {p : Publication} {who : Nat}
    (h : project r = .ok p) (broke : .elevated who ∈ p.effects) : p.account ≠ .unattributed := by
  intro unattributed
  have := ((unattributed_iff_nobody_is_named h).mp unattributed).2 _ broke
  simp [names] at this

/-! ## What cannot be read is not passed over -/

/-- An export is refused exactly when some logged operator audit is one this
build cannot read. -/
theorem an_unreadable_audit_refuses_the_export (log : List Record) :
    (∃ fault, exported log = .error fault) ↔
      ∃ r ∈ log, ∃ i ∈ asked r.delta, ∃ fault, read i = .error fault := by
  unfold exported
  rw [mapM_refuses]
  have one (r : Record) : (∃ fault, project r = .error fault) ↔
      ∃ i ∈ asked r.delta, ∃ fault, read i = .error fault := by
    rw [← interpret_reads_every_intent, ← mapM_refuses]
    cases hm : (interpret r.delta).intents.mapM read <;>
      simp [project, hm, bind, Except.bind, pure, Except.pure]
  simp only [one]

/-- Nothing sent to a provider can refuse an export. -/
theorem an_outbound_effect_is_always_readable (i : Intent)
    (h : i.destination ≠ auditDestination) : read i = .ok (.outbound i) := by
  simp [read, h]

/-! ## What happened to the branch -/

/-- A source is named exactly by the two movements that take a branch in. -/
theorem a_source_is_a_branch_taken_in {r : Record} {p : Publication} (h : project r = .ok p)
    (named : p.source.isSome) : p.event = .merge ∨ p.event = .fastForward := by
  obtain ⟨_, _, rfl⟩ := project_ok h
  cases hd : r.delta with
  | commit _ advance => cases advance <;> simp_all [interpret]
  | move _ movement => cases movement <;> simp_all [interpret]
  | fork | delete | home | incarnation => simp_all [interpret]

/-- A merge commit names the head it merged. -/
theorem a_merge_names_its_source {r : Record} {p : Publication} (h : project r = .ok p)
    {branch : Nat} {source account : Option Nat} {writes home : List Write}
    {effects : List Intent}
    (hd : r.delta = .commit branch .merge source account writes home effects) :
    p.event = .merge ∧ p.target = some branch ∧ p.source = source := by
  obtain ⟨_, _, rfl⟩ := project_ok h
  simp [hd, interpret]

/-! ## The scripted history -/

def row (key : Nat) : Write := ⟨key, false, some key⟩

def actor : Nat := 40
def responder : Nat := 70

/-- Two effects carried inline, and one whose payload is a blob. A commit
bound to a principal may not send the blob. -/
def inline : Intent := ⟨3, 1, .bytes 5⟩
def later : Intent := ⟨3, 2, .bytes 5⟩
def stored : Intent := ⟨3, 3, .blob 9⟩
def glass : Intent := ⟨auditDestination, elevate, .elevation responder⟩
def resumed : Intent := ⟨auditDestination, resume, .resumption 9 1⟩

/-- Every kind of publication a home makes, in the order the suite makes them. -/
def story : List Delta :=
  [ .commit 0 .user none (some actor) [row 1] [⟨50, true, some 1⟩] [inline, later],
    .move 0 .undo [⟨50, true, some 2⟩] [],
    .move 0 .redo [] [],
    .commit 0 .user none none [row 5] [] [stored],
    .fork 1 [⟨51, true, some 1⟩],
    .home [⟨55, true, some 1⟩] [],
    .commit 1 .user none none [row 2] [] [],
    .move 0 (.fastForward 5) [] [],
    .commit 1 .user none none [row 3] [] [],
    .commit 0 .user none (some actor) [⟨1, false, none⟩] [] [],
    .commit 0 .merge (some 7) (some actor) [row 3] [] [],
    .delete 1 [⟨51, true, none⟩],
    .move 0 .share [⟨52, true, some 1⟩] [],
    .fork 2 [],
    .home [⟨55, true, some 1⟩] [],
    .commit 2 .user none (some actor) [row 4] [] [],
    .commit 0 .adopt none (some actor) [row 4] [] [],
    .commit 0 .user none none [] [⟨53, true, some 1⟩] [glass],
    .home [⟨54, true, some 1⟩] [resumed],
    .incarnation 2 ]

def records (deltas : List Delta) : List Record :=
  deltas.mapIdx fun place delta => ⟨place + 1, 1000, delta⟩

def eventCode : Event → Nat
  | .commit => 0
  | .merge => 1
  | .adopt => 2
  | .fastForward => 3
  | .undo => 4
  | .redo => 5
  | .share => 6
  | .fork => 7
  | .delete => 8
  | .home => 9
  | .incarnation number => 100 + number

def accountCode : Account → Nat
  | .unattributed => 0
  | .recorded who => 100 + who
  | .elevated who => 200 + who

/-- Nothing is 0, so a missing effect cannot pass for one. -/
def effectCode : Option Effect → Nat
  | none => 0
  | some (.outbound ⟨_, _, .blob _⟩) => 2
  | some (.outbound _) => 1
  | some (.elevated _) => 3
  | some (.probeResumed ..) => 4

/-- Event, whether a source is named, account, and the first two effects. -/
def code (p : Publication) : List Nat :=
  [ eventCode p.event, if p.source.isSome then 1 else 0, accountCode p.account,
    effectCode p.effects[0]?, effectCode p.effects[1]? ]

def auditVector : List Nat := [
    0, 0, 140, 1, 1,
    4, 0, 0, 0, 0,
    5, 0, 0, 0, 0,
    0, 0, 0, 2, 0,
    7, 0, 0, 0, 0,
    9, 0, 0, 0, 0,
    0, 0, 0, 0, 0,
    3, 1, 0, 0, 0,
    0, 0, 0, 0, 0,
    0, 0, 140, 0, 0,
    1, 1, 140, 0, 0,
    8, 0, 0, 0, 0,
    6, 0, 0, 0, 0,
    7, 0, 0, 0, 0,
    9, 0, 0, 0, 0,
    0, 0, 140, 0, 0,
    2, 0, 140, 0, 0,
    0, 0, 270, 3, 0,
    9, 0, 0, 4, 0,
    102, 0, 0, 0, 0 ]

set_option maxRecDepth 4000 in
/-- The script exports, so none of the claims above is about nothing. -/
theorem audit_vector :
    (exported (records story)).map (·.flatMap code) = .ok auditVector := by decide

/-! ## Why each part is there -/

/-- An export of rows alone would show an undo and lose what it cancelled. -/
theorem an_undo_is_told_by_its_home_rows :
    (exported (records story)).map (fun history => history[1]?.map (·.writes)) =
      .ok (some [⟨50, true, some 2⟩]) := by decide

/-- An operation names an audit's kind, never its subject: the resumption of
effect 1, whose number is an elevation's operation, is filed under the
resumption's own and read back as itself. Filed under the elevation's, it
refuses the export rather than passing as an elevation. So the export never
rests on how the home numbers its effects. -/
theorem an_operation_says_which_audit_it_is :
    read (sent (.probeResumed elevate 1)) = .ok (.probeResumed elevate 1) ∧
      read ⟨auditDestination, elevate, .resumption elevate 1⟩ = .error .elevation ∧
      read glass = .ok (.elevated responder) := by decide

/-- Counting only a commit's own account would export broken glass as
nobody's doing. -/
theorem a_commits_own_account_is_not_enough :
    let broke : Record := ⟨1, 1000, .commit 0 .user none none [] [] [glass]⟩
    ownAccount broke.delta = none ∧
      (project broke).map (·.account) = .ok (.elevated responder) := by decide

/-- Passing over an audit no one can read would leave a history that looks
whole. -/
theorem an_unreadable_audit_is_not_an_absent_one :
    let torn : Record := ⟨1, 1000, .home [] [⟨auditDestination, resume, .tornResumption⟩]⟩
    let foreign : Record := ⟨2, 1000, .home [] [⟨auditDestination, 7, .bytes 5⟩]⟩
    exported [torn] = .error .resumption ∧ exported [foreign] = .error .unknown ∧
      exported [⟨3, 1000, .home [] [⟨auditDestination, 1, .blob 5⟩]⟩] = .error .elevation := by
  decide

/-- The log has no room for who moved, forked, deleted or wrote home rows. -/
theorem a_move_records_nobody (branch : Nat) (movement : Movement) (home : List Write)
    (effects : List Intent) :
    ownAccount (.move branch movement home effects) = none ∧
      ownAccount (.fork branch home) = none ∧ ownAccount (.delete branch home) = none ∧
      ownAccount (.home home effects) = none := ⟨rfl, rfl, rfl, rfl⟩

/-- A replayed commit's source is the commit's own, not a branch merged. -/
theorem a_replayed_source_is_not_a_merged_one :
    (project ⟨1, 1000, .commit 0 .user (some 7) (some actor) [row 1] [] []⟩).map (·.source) =
      .ok none := by decide

end AuditProjection
