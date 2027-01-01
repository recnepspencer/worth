/-!
# Honest, watermarked idempotency

Models keyed runs as the host offers them (`IdempotencyKey`,
`crates/worth-query-host/src/write/keyed.rs`) over the spine's keyed
receipts (`Home::run_with_key`, `Home::retire_keyed_runs`,
`crates/worth-home/src/keyed.rs`) and the effect ledger's
claims, settlements and reconciliation reports
(`crates/worth-relational/src/effects/inbound.rs` `report`,
`crates/worth-relational/src/effects/transition.rs`), over unbounded timestamps.

A receipt row per `(branch, effective key)` binds the principal and request and
records the ledger ids of the effects its run's commit sent. Retiring
raises a durable watermark that never falls and deletes every receipt
issued before it, with the ids it records. A run whose key has no receipt
but was issued before the watermark is answered `IdempotencyUnknown`; an
unbounded key is kept at the instant past every watermark.

`no_double_execution`, `retired_key_is_unknown`: no key ever executes
twice, and a retired windowed key is answered unknown.
`unbounded_never_retired`: an unbounded key's receipt survives every
retirement. `replay_never_resurrects`: a replay reports only the effects of
the run that wrote the live receipt, never a retired run's.
`still_uncertain_never_redispatched`: an effect is dispatched again only
after a `ProvenNotExecuted` report, so a `StillUncertain` one never is.
-/

/- Assumptions & Code-Path Map
System guarantee: replay_exact, splice_position, `no_double_execution`, `retired_key_is_unknown`,
`unbounded_never_retired`, `replay_never_resurrects`,
`still_uncertain_never_redispatched`.

Assumptions:
  Keyed output bytes are opaque after canonical encoding. Tx::decide_key
  returns the stored bytes and derives each ledger position from the receipt
  stamp, first ordinal and count. Splice admits at most 65536 effects per
  position (crates/worth-relational/src/commit/stage.rs). The ordinal proof models this address calculation
  independently of the abstract sequential IDs used by the dispatch model.
  Mutants substitute empty bytes, omit the initial ordinal or replay below
  the watermark. Witness: receipt_vector.
  A1 A run whose key has a receipt replays (same principal and request) or
     conflicts, without running; with no receipt, a key issued before the
     durable watermark is unknown (`Home::run_keyed`,
     crates/worth-home/src/keyed.rs). Mutant: the watermark
     check is dropped.
  A2 Retirement deletes the receipts issued strictly before the raised
     watermark, with the effect ids they record, and the watermark never
     falls (`OpsHome::retire_keyed_runs`). Mutants: the watermark may fall,
     the cutoff is inclusive, the recorded ids outlive the receipt.
  A3 An unbounded key is issued at `i64::MAX`, past every watermark
     (`IdempotencyKey::issued`, crates/worth-query-host/src/write/keyed.rs).
     Mutant: unbounded keys issued at the epoch.
  A4 A claim takes only a pending effect; a settlement only an in-flight
     one; a report follows `report`
     (crates/worth-relational/src/effects/inbound.rs): `Confirmed` completes,
     `ProvenNotExecuted` returns to pending, `StillUncertain` keeps or makes it
     uncertain, a settled state answers or conflicts and is never rewritten.
     Mutant: `StillUncertain` returns it to pending.
  A5 The effective key abstracts the stored namespace. Direct reviews scope
     run_key by reader, query reviews use QueryReviewKey in Plan::resolve.
     Unkeyed runs take ActAsPrincipalOp and never enter the receipt model.
     Environment: one branch, sequential calls, timestamps within `i64`
     (clamped to `MAXT`), an indeterminate commit either landed or not, as
     recovery decides (`lands`). A run is one step because the claim set
     `InFlight` serializes runs of one key. For Session::execute_prepared and
     Session::with_prepared the claim spans both decisions and caller preparation. Home::run_keyed skips
     preparation on a decided key and decides again on the fresh transaction.
     Preparation is outside the model: its value is absent from the request,
     and only a successful head-fenced application records a receipt.
     A run settled as a preview
     (`KeyedRun::staged`) takes its step when `CommitPreview::publish`
     lands: the preview holds the key until then, and publication refuses
     if the receipt or watermark row its key was decided on moved.
  Reachability: `keyed_vector` replays the scripts of
  crates/worth-query-open/tests/suite/keyed_idempotency.rs in the model.

Modeled Rust paths:
  crates/worth-query-host/src/write/keyed.rs: IdempotencyKey, run (a keyed
    `Session::act`, `Session::act_keyed`)
  crates/worth-query-host/src/write/act.rs: run_plan
  crates/worth-query-host/src/write/preview.rs: stage, ProposedWorld::publish,
    ProposedWorld::publish_observed
    (a keyed `Session::with` or `Session::with_prepared`)
  crates/worth-query-host/src/session/prepared.rs: Session::execute_prepared,
    Session::with_prepared
    (same keyed scripts in crates/worth-query-open/tests/suite/lean_vectors/keyed.rs)
  crates/worth-query-ops/src/ops_home/storage.rs: OpsHome::retire_keyed_runs
  crates/worth-query-ops/src/ops_home/effects.rs: OpsHome::drive_effects,
    OpsHome::report_effect
  crates/worth-home/src/publish/driving.rs: reserve, Home::finish_send,
    Home::finish_probe
  crates/worth-home/src/keyed.rs: KeyedRun::staged, Home::run_keyed,
    Home::retire_keyed_runs
  crates/worth-relational/src/keyed.rs: Tx::decide_key, issued_before,
    watermark_of
  crates/worth-relational/src/effects/inbound.rs: report

Unmodeled Rust paths: read-set conflicts re-running an action
  (`DEFAULT_RACE_RETRY_LIMIT`), preconditions bound into the receipt (`expectation_digest`),
  effect posture and destinations, cancellation by undo, the `Accepted`
  state, and crash recovery of in-flight claims (reconciled by key in
  `OpsHome::drive_effects`).

Conformance: `crates/worth-query-open/tests/suite/lean_vectors/keyed.rs`
reads `keyedScript`, `reuseScript`, `keyed_vector` and `reuse_vector` from
this file and replays the scripts through `Session::act_keyed`,
`Session::execute_prepared`, `Session::with` and `Session::with_prepared`.
The staged paths use `ProposedWorld::publish` on a miss and the ordinary
stage also exercises `ProposedWorld::publish_observed`. All five scripts
use `retire_keyed_runs` on a real home.
`crates/worth-query-open/tests/suite/keyed_idempotency.rs` drives the same
behaviours by hand, and HostSessionLifecycle.qnt's trace replays them too.

Rust witnesses:
  crates/worth-query-open/tests/suite/keyed_idempotency.rs::a_retired_windowed_key_is_unknown_and_never_runs_twice
  crates/worth-query-open/tests/suite/keyed_idempotency.rs::a_fresh_windowed_key_at_or_past_the_watermark_runs
  crates/worth-query-open/tests/suite/keyed_idempotency.rs::an_unbounded_key_survives_every_retirement
  crates/worth-query-open/tests/suite/keyed_idempotency.rs::a_key_reused_after_retirement_never_resurrects_the_retired_runs_effects
  crates/worth-query-open/tests/suite/lean_vectors/keyed.rs::the_reuse_script_matches_reuse_vector_at_every_door
  crates/worth-query-open/tests/suite/lean_vectors/keyed.rs::the_keyed_script_matches_keyed_vector_at_every_door
-/

namespace WatermarkIdempotency

/-- `i64::MAX` microseconds: the instant the spine keeps for an unbounded key. -/
def MAXT : Nat := 9223372036854775807

inductive IdempotencyKey where
  | windowed (issued raw : Nat)
  | unbounded (raw : Nat)
  deriving DecidableEq, Repr

def IdempotencyKey.raw : IdempotencyKey → Nat
  | .windowed _ r => r
  | .unbounded r => r

def IdempotencyKey.issued : IdempotencyKey → Nat
  | .windowed i _ => min i MAXT
  | .unbounded _ => MAXT

def IdempotencyKey.isUnbounded : IdempotencyKey → Bool
  | .windowed _ _ => false
  | .unbounded _ => true

structure Receipt where
  principal : Nat
  bound : Nat
  made : List UInt8
  issued : Nat
  deriving DecidableEq, Repr

inductive EffState where
  | pending
  | inflight
  | completed
  | failed
  | uncertain
  deriving DecidableEq, Repr

/-- Ghost: one execution of a keyed run. -/
structure Run where
  raw : Nat
  issued : Nat
  unbounded : Bool
  effects : List Nat
  deriving DecidableEq, Repr

structure Ledger where
  receipts : Nat → Option Receipt
  recorded : Nat → List Nat
  watermark : Option Nat
  effects : Nat → Option EffState
  next : Nat
  runs : List Run
  sends : Nat → Nat
  proven : Nat → Nat

inductive Outcome where
  | executed (ids : List Nat)
  | replayed (ids : List Nat) (made : List UInt8)
  | conflict
  | unknown
  | nothing
  | recorded
  | already
  | conflicting
  | retry
  | refused
  deriving DecidableEq, Repr

def upd {α : Type} (f : Nat → α) (k : Nat) (v : α) : Nat → α := fun x => if x = k then v else f x

def predates (w : Option Nat) (issued : Nat) : Bool :=
  match w with
  | some m => decide (issued < m)
  | none => false

/-- `Home::run_keyed`: principal `p` runs `k` for request `req`, its commit
sending `n` effects; `lands` is whether the commit landed. -/
def run (L : Ledger) (p : Nat) (k : IdempotencyKey) (req n : Nat) (lands : Bool) (made : List UInt8 := []) : Ledger × Outcome :=
  match L.receipts k.raw with
  | some r => (L, if r.principal = p ∧ r.bound = req then .replayed (L.recorded k.raw) r.made else .conflict)
  | none =>
    if predates L.watermark k.issued then (L, .unknown)
    else if lands then
      let ids := List.range' L.next n
      ({ L with
          receipts := upd L.receipts k.raw (some ⟨p, req, made, k.issued⟩),
          recorded := upd L.recorded k.raw (L.recorded k.raw ++ ids),
          effects := fun x => if L.next ≤ x ∧ x < L.next + n then some .pending else L.effects x,
          next := L.next + n,
          runs := ⟨k.raw, k.issued, k.isUnbounded, ids⟩ :: L.runs }, .executed ids)
    else (L, .nothing)

/-- A retry returns exactly the stored identities regardless of the next attempted answer. -/
theorem replay_exact (L : Ledger) (r : Receipt) (k : IdempotencyKey) (n : Nat)
    (attempt : List UInt8) (h : L.receipts k.raw = some r) :
    (run L r.principal k r.bound n true attempt).2 = .replayed (L.recorded k.raw) r.made := by
  simp [run, h]

def receiptPosition (lsn first k : Nat) : Nat := (lsn <<< 16) ||| (first + k)

def spliceIds (lsn count : Nat) : List Nat :=
  (List.range count).map fun ordinal => (lsn <<< 16) ||| ordinal

theorem splice_position (lsn first count k : Nat) (inside : k < count) :
    (spliceIds lsn (first + count))[first + k]? = some (receiptPosition lsn first k) := by
  have h : first + k < first + count := by omega
  rw [List.getElem?_eq_getElem (by simp [spliceIds, h])]
  simp [spliceIds, receiptPosition]

def mark (L : Ledger) (before : Nat) : Nat :=
  match L.watermark with
  | some m => max m (min before MAXT)
  | none => min before MAXT

def gone (L : Ledger) (before raw : Nat) : Bool :=
  match L.receipts raw with
  | some r => decide (r.issued < mark L before)
  | none => false

/-- `OpsHome::retire_keyed_runs`. -/
def retire (L : Ledger) (before : Nat) : Ledger :=
  { L with
    watermark := some (mark L before),
    receipts := fun raw => if gone L before raw = true then none else L.receipts raw,
    recorded := fun raw => if gone L before raw = true then [] else L.recorded raw }

def claim (L : Ledger) (id : Nat) : Ledger × Outcome :=
  if L.effects id = some .pending then
    ({ L with effects := upd L.effects id (some .inflight), sends := upd L.sends id (L.sends id + 1) },
      .recorded)
  else (L, .refused)

inductive Driver where
  | completed
  | failed
  | uncertain
  deriving DecidableEq, Repr

def Driver.state : Driver → EffState
  | .completed => .completed
  | .failed => .failed
  | .uncertain => .uncertain

def settle (L : Ledger) (id : Nat) (o : Driver) : Ledger × Outcome :=
  if L.effects id = some .inflight then ({ L with effects := upd L.effects id (some o.state) }, .recorded)
  else (L, .refused)

inductive Report where
  | confirmed
  | provenNotExecuted
  | stillUncertain
  deriving DecidableEq, Repr

/-- `report` (crates/worth-relational/src/effects/inbound.rs). -/
def reconcile (L : Ledger) (id : Nat) (o : Report) : Ledger × Outcome :=
  match L.effects id, o with
  | some .pending, _ => (L, .retry)
  | some .uncertain, .stillUncertain => (L, .already)
  | some .completed, .confirmed => (L, .already)
  | some .completed, .stillUncertain => (L, .already)
  | some .failed, .provenNotExecuted => (L, .already)
  | some .failed, .stillUncertain => (L, .already)
  | some .completed, _ => (L, .conflicting)
  | some .failed, _ => (L, .conflicting)
  | some _, .confirmed => ({ L with effects := upd L.effects id (some .completed) }, .recorded)
  | some _, .provenNotExecuted =>
    ({ L with effects := upd L.effects id (some .pending), proven := upd L.proven id (L.proven id + 1) },
      .recorded)
  | some _, .stillUncertain => ({ L with effects := upd L.effects id (some .uncertain) }, .recorded)
  | none, _ => (L, .refused)

inductive Op where
  | run (p : Nat) (k : IdempotencyKey) (req n : Nat) (lands : Bool)
  | retire (before : Nat)
  | claim (id : Nat)
  | settle (id : Nat) (o : Driver)
  | reconcile (id : Nat) (o : Report)

def step (L : Ledger) : Op → Ledger × Outcome
  | .run p k req n lands => run L p k req n lands
  | .retire before => (retire L before, .recorded)
  | .claim id => claim L id
  | .settle id o => settle L id o
  | .reconcile id o => reconcile L id o

def empty : Ledger :=
  ⟨fun _ => none, fun _ => [], none, fun _ => none, 0, [], fun _ => 0, fun _ => 0⟩

theorem receipt_vector :
    (run (run empty 1 (.unbounded 2) 3 2 true [7,11]).1 1 (.unbounded 2) 3 2 true).2 =
      .replayed [0,1] [7,11] ∧ receiptPosition 3 5 1 = 196614 := by decide

inductive Reachable : Ledger → Prop where
  | init : Reachable empty
  | step {L : Ledger} (op : Op) : Reachable L → Reachable (step L op).1

def keyOf (y : Run) : Nat × Nat := (y.raw, y.issued)

/-- What every reachable ledger satisfies. -/
structure Good (L : Ledger) : Prop where
  markBound : ∀ m, L.watermark = some m → m ≤ MAXT
  receiptBound : ∀ raw r, L.receipts raw = some r → r.issued ≤ MAXT
  runIssued : ∀ y ∈ L.runs, y.unbounded = true → y.issued = MAXT
  covered : ∀ y ∈ L.runs, (∃ r, L.receipts y.raw = some r ∧ y.issued ≤ r.issued) ∨
    (∃ m, L.watermark = some m ∧ y.issued < m)
  nodup : (L.runs.map keyOf).Nodup
  noReceipt : ∀ raw, L.receipts raw = none → L.recorded raw = []
  owned : ∀ raw r, L.receipts raw = some r →
    ∃ y ∈ L.runs, y.raw = raw ∧ y.issued = r.issued ∧ L.recorded raw = y.effects
  freshIds : ∀ y ∈ L.runs, ∀ id ∈ y.effects, id < L.next
  disjoint : ∀ y ∈ L.runs, ∀ z ∈ L.runs, ∀ id ∈ y.effects, id ∈ z.effects → keyOf y = keyOf z
  unused : ∀ x, L.next ≤ x → L.effects x = none ∧ L.sends x = 0 ∧ L.proven x = 0
  absent : ∀ x, L.effects x = none → L.sends x = 0 ∧ L.proven x = 0
  pendingSends : ∀ x, L.effects x = some .pending → L.sends x = L.proven x
  sentSends : ∀ x st, L.effects x = some st → st ≠ .pending → L.sends x = L.proven x + 1

theorem good_empty : Good empty := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;>
    simp [empty]

theorem issued_bound (k : IdempotencyKey) : k.issued ≤ MAXT := by
  cases k <;> simp [IdempotencyKey.issued, Nat.min_le_right]

theorem unbounded_issued {k : IdempotencyKey} (h : k.isUnbounded = true) : k.issued = MAXT := by
  cases k <;> simp_all [IdempotencyKey.isUnbounded, IdempotencyKey.issued]

theorem mem_range' {x a n : Nat} : x ∈ List.range' a n ↔ a ≤ x ∧ x < a + n := by
  simp [List.mem_range'_1]

theorem good_run {L : Ledger} (g : Good L) (p : Nat) (k : IdempotencyKey) (req n : Nat) (lands : Bool) :
    Good (run L p k req n lands).1 := by
  unfold run
  cases hr : L.receipts k.raw with
  | some r => exact g
  | none =>
    by_cases pre : predates L.watermark k.issued = true
    · simp only [pre, ite_true]; exact g
    · simp only [pre, Bool.false_eq_true, ite_false]
      cases lands with
      | false => exact g
      | true =>
        simp only [ite_true]
        have old_raw : ∀ y ∈ L.runs, y.raw = k.raw → ∃ m, L.watermark = some m ∧ y.issued < m :=
          fun y hy e => (g.covered y hy).resolve_left (fun ⟨r', h', _⟩ => by rw [e, hr] at h'; cases h')
        have older : ∀ y ∈ L.runs, y.raw = k.raw → y.issued < k.issued := by
          intro y hy e
          obtain ⟨m, hm, lt⟩ := old_raw y hy e
          simp [predates, hm] at pre
          omega
        refine ⟨g.markBound, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;> (try dsimp only)
        · intro raw r' h'
          simp only [upd] at h'
          by_cases e : raw = k.raw
          · simp [e] at h'; rw [← h']; exact issued_bound k
          · simp [e] at h'; exact g.receiptBound raw r' h'
        · intro y hy u
          cases hy with
          | head => exact unbounded_issued u
          | tail _ hy => exact g.runIssued y hy u
        · intro y hy
          cases hy with
          | head => exact Or.inl ⟨⟨p, req, [], k.issued⟩, by simp [upd], Nat.le_refl _⟩
          | tail _ hy =>
            rcases g.covered y hy with ⟨r', h', le⟩ | right
            · refine Or.inl ⟨r', ?_, le⟩
              simp only [upd]
              have : y.raw ≠ k.raw := fun e => by rw [e, hr] at h'; cases h'
              simp [this, h']
            · exact Or.inr right
        · refine List.nodup_cons.mpr ⟨fun m => ?_, g.nodup⟩
          obtain ⟨y, hy, e⟩ := List.mem_map.mp m
          simp only [keyOf, Prod.mk.injEq] at e
          have := older y hy e.1
          omega
        · intro raw h'
          simp only [upd] at h' ⊢
          by_cases e : raw = k.raw
          · simp [e] at h'
          · simp [e] at h' ⊢; exact g.noReceipt raw h'
        · intro raw r' h'
          simp only [upd] at h' ⊢
          by_cases e : raw = k.raw
          · simp only [e, ite_true, Option.some.injEq] at h' ⊢
            subst h'
            refine ⟨_, List.mem_cons_self, rfl, rfl, ?_⟩
            rw [g.noReceipt k.raw hr]
            rfl
          · simp only [e, ite_false] at h' ⊢
            obtain ⟨y, hy, a, b, c⟩ := g.owned raw r' h'
            exact ⟨y, List.mem_cons_of_mem _ hy, a, b, c⟩
        · intro y hy id hid
          cases hy with
          | head => have := mem_range'.mp hid; omega
          | tail _ hy => have := g.freshIds y hy id hid; omega
        · intro y hy z hz id hy' hz'
          cases hy with
          | head =>
            cases hz with
            | head => rfl
            | tail _ hz => have := mem_range'.mp hy'; have := g.freshIds z hz id hz'; omega
          | tail _ hy =>
            cases hz with
            | head => have := mem_range'.mp hz'; have := g.freshIds y hy id hy'; omega
            | tail _ hz => exact g.disjoint y hy z hz id hy' hz'
        · intro x hx
          have := g.unused x (by omega)
          refine ⟨?_, this.2⟩
          have : ¬ (L.next ≤ x ∧ x < L.next + n) := by omega
          simp [this, (g.unused x (by omega)).1]
        · intro x hx
          by_cases w : L.next ≤ x ∧ x < L.next + n
          · simp [w] at hx
          · simp only [w, ite_false] at hx; exact g.absent x hx
        · intro x hx
          by_cases w : L.next ≤ x ∧ x < L.next + n
          · have := g.unused x w.1; exact this.2.1.trans this.2.2.symm
          · simp only [w, ite_false] at hx; exact g.pendingSends x hx
        · intro x st hx ne
          by_cases w : L.next ≤ x ∧ x < L.next + n
          · simp only [w, and_self, ite_true, Option.some.injEq] at hx; exact absurd hx.symm ne
          · simp only [w, ite_false] at hx; exact g.sentSends x st hx ne

theorem mark_ge (L : Ledger) (before : Nat) : ∀ m, L.watermark = some m → m ≤ mark L before := by
  intro m h; simp [mark, h]; omega

theorem mark_bound {L : Ledger} (g : Good L) (before : Nat) : mark L before ≤ MAXT := by
  unfold mark
  cases h : L.watermark with
  | none => exact Nat.min_le_right _ _
  | some m => have := g.markBound m h; simp; omega

theorem good_retire {L : Ledger} (g : Good L) (before : Nat) : Good (retire L before) := by
  have kept : ∀ raw r, (retire L before).receipts raw = some r → L.receipts raw = some r := by
    intro raw r h
    simp only [retire] at h
    by_cases e : gone L before raw = true
    · simp [e] at h
    · simp [e] at h; exact h
  refine ⟨?_, fun raw r h => g.receiptBound raw r (kept raw r h), g.runIssued, ?_, g.nodup, ?_, ?_,
    g.freshIds, g.disjoint, g.unused, g.absent, g.pendingSends, g.sentSends⟩
  · intro m h; simp [retire] at h; rw [← h]; exact mark_bound g before
  · intro y hy
    rcases g.covered y hy with ⟨r, h, le⟩ | ⟨m, hm, lt⟩
    · by_cases e : gone L before y.raw = true
      · refine Or.inr ⟨mark L before, rfl, ?_⟩
        simp [gone, h] at e
        omega
      · refine Or.inl ⟨r, ?_, le⟩
        simp [retire, e, h]
    · exact Or.inr ⟨mark L before, rfl, Nat.lt_of_lt_of_le lt (mark_ge L before m hm)⟩
  · intro raw h
    simp only [retire] at h ⊢
    by_cases e : gone L before raw = true
    · simp [e]
    · simp [e] at h ⊢; exact g.noReceipt raw h
  · intro raw r h
    have h0 := kept raw r h
    have e : ¬ gone L before raw = true := by
      intro e; simp [retire, e] at h
    obtain ⟨y, hy, a, b, c⟩ := g.owned raw r h0
    refine ⟨y, hy, a, b, ?_⟩
    simp [retire, e, c]

theorem good_claim {L : Ledger} (g : Good L) (id : Nat) : Good (claim L id).1 := by
  unfold claim
  by_cases p : L.effects id = some .pending
  · simp only [p, ite_true]
    have below : id < L.next := by
      apply Nat.lt_of_not_le; intro le; rw [(g.unused id le).1] at p; cases p
    refine ⟨g.markBound, g.receiptBound, g.runIssued, g.covered, g.nodup, g.noReceipt, g.owned,
      g.freshIds, g.disjoint, ?_, ?_, ?_, ?_⟩ <;> (try dsimp only)
    · intro x hx
      have : x ≠ id := by omega
      simp [upd, this, g.unused x hx]
    · intro x hx
      by_cases e : x = id
      · simp [upd, e] at hx
      · simp [upd, e] at hx ⊢; exact g.absent x hx
    · intro x hx
      by_cases e : x = id
      · simp [upd, e] at hx
      · simp [upd, e] at hx ⊢; exact g.pendingSends x hx
    · intro x st hx ne
      by_cases e : x = id
      · subst e; simp [upd, g.pendingSends x p]
      · simp [upd, e] at hx ⊢; exact g.sentSends x st hx ne
  · simp only [p, ite_false]; exact g

theorem good_set {L : Ledger} (g : Good L) (id : Nat) (st : EffState) (ne : st ≠ .pending)
    (was : ∃ s0, L.effects id = some s0 ∧ s0 ≠ .pending) :
    Good { L with effects := upd L.effects id (some st) } := by
  obtain ⟨s0, h0, n0⟩ := was
  have below : id < L.next := by
    apply Nat.lt_of_not_le; intro le; rw [(g.unused id le).1] at h0; cases h0
  refine ⟨g.markBound, g.receiptBound, g.runIssued, g.covered, g.nodup, g.noReceipt, g.owned,
    g.freshIds, g.disjoint, ?_, ?_, ?_, ?_⟩ <;> (try dsimp only)
  · intro x hx
    have : x ≠ id := by omega
    simp [upd, this, g.unused x hx]
  · intro x hx
    by_cases e : x = id
    · simp [upd, e] at hx
    · simp [upd, e] at hx; exact g.absent x hx
  · intro x hx
    by_cases e : x = id
    · subst e; simp [upd] at hx; exact absurd hx ne
    · simp [upd, e] at hx; exact g.pendingSends x hx
  · intro x s hx n
    by_cases e : x = id
    · subst e; exact g.sentSends x s0 h0 n0
    · simp [upd, e] at hx; exact g.sentSends x s hx n

theorem good_settle {L : Ledger} (g : Good L) (id : Nat) (o : Driver) : Good (settle L id o).1 := by
  unfold settle
  by_cases f : L.effects id = some .inflight
  · simp only [f, ite_true]
    exact good_set g id o.state (by cases o <;> simp [Driver.state]) ⟨_, f, by simp⟩
  · simp only [f, ite_false]; exact g

theorem good_reconcile {L : Ledger} (g : Good L) (id : Nat) (o : Report) :
    Good (reconcile L id o).1 := by
  unfold reconcile
  cases h : L.effects id with
  | none => exact g
  | some st =>
    cases st <;> cases o <;> simp only <;> first
      | exact g
      | exact good_set g id _ (by simp) ⟨_, h, by simp⟩
      | skip
    all_goals
      have below : id < L.next := by
        apply Nat.lt_of_not_le; intro le; rw [(g.unused id le).1] at h; cases h
      refine ⟨g.markBound, g.receiptBound, g.runIssued, g.covered, g.nodup, g.noReceipt, g.owned,
        g.freshIds, g.disjoint, ?_, ?_, ?_, ?_⟩ <;> (try dsimp only)
      · intro x hx
        have : x ≠ id := by omega
        simp [upd, this, g.unused x hx]
      · intro x hx
        by_cases e : x = id
        · simp [upd, e] at hx
        · simp [upd, e] at hx ⊢; exact g.absent x hx
      · intro x hx
        by_cases e : x = id
        · subst e; simp [upd, g.sentSends x _ h (by simp)]
        · simp [upd, e] at hx ⊢; exact g.pendingSends x hx
      · intro x s hx n
        by_cases e : x = id
        · subst e; simp [upd] at hx; exact absurd hx.symm n
        · simp [upd, e] at hx ⊢; exact g.sentSends x s hx n

theorem good_step {L : Ledger} (g : Good L) : ∀ op, Good (step L op).1
  | .run p k req n lands => good_run g p k req n lands
  | .retire before => good_retire g before
  | .claim id => good_claim g id
  | .settle id o => good_settle g id o
  | .reconcile id o => good_reconcile g id o

theorem reachable_good {L : Ledger} (h : Reachable L) : Good L := by
  induction h with
  | init => exact good_empty
  | step op _ ih => exact good_step ih op

/-! ## Guarantees -/

/-- **No double execution.** No key `(raw, issued)` ever executes twice. -/
theorem no_double_execution {L : Ledger} (h : Reachable L) : (L.runs.map keyOf).Nodup :=
  (reachable_good h).nodup

/-- A key that executed and whose receipt is gone is answered unknown. -/
theorem retired_key_is_unknown {L : Ledger} (h : Reachable L) (p : Nat) (k : IdempotencyKey) (req n : Nat)
    (lands : Bool) (ran : ∃ y ∈ L.runs, y.raw = k.raw ∧ y.issued = k.issued)
    (retired : L.receipts k.raw = none) : (run L p k req n lands).2 = .unknown := by
  obtain ⟨y, hy, raw, iss⟩ := ran
  rcases (reachable_good h).covered y hy with ⟨r, hr, _⟩ | ⟨m, hm, lt⟩
  · rw [raw, retired] at hr; cases hr
  · have : predates L.watermark k.issued = true := by simp [predates, hm]; omega
    simp [run, retired, this]

/-- **Unbounded survival.** An unbounded key that ran keeps its receipt
through every retirement. -/
theorem unbounded_never_retired {L : Ledger} (h : Reachable L) (y : Run) (hy : y ∈ L.runs)
    (u : y.unbounded = true) (before : Nat) :
    ∃ r, (retire L before).receipts y.raw = some r ∧ L.receipts y.raw = some r := by
  have g := reachable_good h
  have iss := g.runIssued y hy u
  rcases g.covered y hy with ⟨r, hr, le⟩ | ⟨m, hm, lt⟩
  · refine ⟨r, ?_, hr⟩
    have rb := g.receiptBound _ r hr
    have mb := mark_bound g before
    have : gone L before y.raw = false := by simp [gone, hr]; omega
    simp [retire, this, hr]
  · have := g.markBound m hm; omega

/-- **No resurrection.** A replay reports the effects of the run that wrote
the live receipt, and no effect of any other run of the key. -/
theorem replay_never_resurrects {L : Ledger} (h : Reachable L) (p : Nat) (k : IdempotencyKey) (req n : Nat)
    (lands : Bool) (ids : List Nat) (bytes : List UInt8) (replay : (run L p k req n lands).2 = .replayed ids bytes) :
    ∃ r y, L.receipts k.raw = some r ∧ y ∈ L.runs ∧ keyOf y = (k.raw, r.issued) ∧
      ids = y.effects ∧ ∀ z ∈ L.runs, keyOf z ≠ keyOf y → ∀ id ∈ ids, id ∉ z.effects := by
  have g := reachable_good h
  unfold run at replay
  cases hr : L.receipts k.raw with
  | none =>
    simp only [hr] at replay
    by_cases pre : predates L.watermark k.issued = true
    · simp [pre] at replay
    · cases lands <;> simp [pre] at replay
  | some r =>
    simp only [hr] at replay
    by_cases b : r.principal = p ∧ r.bound = req
    · simp only [b, and_self, ite_true, Outcome.replayed.injEq] at replay
      have replay := replay.1
      obtain ⟨y, hy, a, iss, rec⟩ := g.owned _ r hr
      refine ⟨r, y, rfl, hy, by simp [keyOf, a, iss], by rw [← replay, rec], ?_⟩
      intro z hz ne id hid hz'
      rw [← replay, rec] at hid
      exact ne (g.disjoint z hz y hy id hz' hid)
    · simp [b] at replay

/-- **StillUncertain never re-dispatches.** Every dispatch of an effect after
its first is justified by a `ProvenNotExecuted` report. -/
theorem still_uncertain_never_redispatched {L : Ledger} (h : Reachable L) (x : Nat) :
    L.sends x ≤ L.proven x + 1 := by
  have g := reachable_good h
  cases e : L.effects x with
  | none => have := g.absent x e; omega
  | some st =>
    by_cases p : st = .pending
    · subst p; have := g.pendingSends x e; omega
    · have := g.sentSends x st e p; omega

/-- An uncertain effect is never claimed, and a `StillUncertain` report
leaves it uncertain. -/
theorem uncertain_stays (L : Ledger) (x : Nat) (u : L.effects x = some .uncertain) :
    (claim L x).2 = .refused ∧ (reconcile L x .stillUncertain).1.effects x = some .uncertain := by
  simp [claim, reconcile, u]

/-! ## Conformance scripts
(crates/worth-query-open/tests/suite/keyed_idempotency.rs) -/

def outcomes (L : Ledger) : List Op → List Outcome
  | [] => []
  | op :: rest => (step L op).2 :: outcomes (step L op).1 rest

/-- A windowed key issued at 1 s runs, replays, is retired 60 s later with a
30 s retention, and is then unknown; an unbounded key runs, survives a
retirement of everything, and replays. -/
def keyedScript : List Op :=
  [.run 1 (.windowed 1000000 1) 2 0 true, .run 1 (.windowed 1000000 1) 2 0 true,
   .retire 31000000, .run 1 (.windowed 1000000 1) 2 0 true,
   .run 1 (.unbounded 6) 2 0 true, .retire 3601000000, .run 1 (.unbounded 6) 2 0 true]

def tag : Outcome → Nat
  | .executed _ => 1
  | .replayed _ _ => 2
  | .unknown => 3
  | .recorded => 4
  | _ => 0

theorem keyed_vector : (outcomes empty keyedScript).map tag = [1, 2, 4, 3, 1, 4, 2] := by decide

/-- A key reused after retirement by another principal sends nothing; its
replay reports nothing of the retired run's effect. -/
def reuseScript : List Op :=
  [.run 1 (.windowed 1000000 5) 3 1 true, .retire 31000000,
   .run 2 (.windowed 61000000 5) 3 0 true, .run 2 (.windowed 61000000 5) 3 0 true]

theorem reuse_vector : outcomes empty reuseScript =
    [.executed [0], .recorded, .executed [], .replayed [] []] := by decide

end WatermarkIdempotency
