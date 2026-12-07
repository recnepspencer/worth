-- proof-mirror: crates/worth-signal/src/logic/transaction/runtime/state/volatile_input/observation.rs:57-88 sha256:a0af17b105febf8f18bc6d4c3d64a6f039f2beafb2c5b79ee089316713f16ddd
-- proof-mirror: crates/worth-signal/src/logic/transaction/runtime/state/volatile_input.rs:202-211 sha256:7cd67a94956d575935f975e3ef45549bb78a669d6a966126cc4e5f2c14625a9d
-- proof-mirror: crates/worth-signal/src/branch/owner_services/branch_cell_state/observed_channels.rs:45-50 sha256:c028d9958fddf697527cd4226d7f6740087abfc7b9880dddc7799b55709634c4
-- proof-mirror: crates/worth-signal/src/branch/owner_services/branch_cell_state/observed_channels.rs:139-151 sha256:3ac936c1c07ea064cabc923c4476164952de3b310369a430ba82fd75623c0f32
-- proof-mirror: crates/worth-signal/src/branch/owner_services/branch_cell_state/observed_channels.rs:252-263 sha256:6ff2b2b38abf0f6b39bbd4fac9380592234fda6ba57d60b0d7ae293475b8499a
import Std

namespace SignalVolatileObservation

inductive Observation where
  | absent
  | fresh (payload observedAt : Nat)
  | stale (payload expiredAt : Nat)
  deriving DecidableEq

def Observation.payload : Observation → Option Nat
  | .absent => none
  | .fresh value _ | .stale value _ => some value

def publish (current next : Observation) : Option Bool :=
  if current = next then none else some (decide (current.payload ≠ next.payload))

def expire (payload due target : Nat) : Option Observation :=
  if due > target then none else some (.stale payload due)

def admitSlot (capacity allocated : Nat) (existing : Bool) : Option Nat :=
  if existing then some allocated
  else if allocated < capacity then some (allocated + 1)
  else none

theorem duplicate_skips_publication (sample : Observation) :
    publish sample sample = none := by
  simp [publish]

theorem refresh_only_changes_timestamp (value first later : Nat) (advances : first < later) :
    publish (.fresh value first) (.fresh value later) = some false := by
  simp [publish, Observation.payload, Nat.ne_of_lt advances]

theorem before_deadline_stays_fresh (value due target : Nat) (early : target < due) :
    expire value due target = none := by
  simp [expire, early]

theorem expiry_keeps_the_scheduled_tick (value due target : Nat) (ready : due ≤ target) :
    expire value due target = some (.stale value due) := by
  simp [expire, Nat.not_lt.mpr ready]

theorem expiry_changes_freshness_with_equal_payload (value observedAt expiredAt : Nat) :
    publish (.fresh value observedAt) (.stale value expiredAt) = some false := by
  simp [publish, Observation.payload]

theorem full_channel_refuses_new_key (capacity : Nat) :
    admitSlot capacity capacity false = none := by
  simp [admitSlot]

theorem full_channel_accepts_refresh (capacity : Nat) :
    admitSlot capacity capacity true = some capacity := by
  simp [admitSlot]

theorem admitted_slot_stays_bounded (capacity allocated next : Nat) (existing : Bool)
    (bounded : allocated ≤ capacity) (accepted : admitSlot capacity allocated existing = some next) :
    next ≤ capacity := by
  cases existing with
  | true =>
    simp [admitSlot] at accepted
    omega
  | false =>
    by_cases available : allocated < capacity
    · simp [admitSlot, available] at accepted
      omega
    · simp [admitSlot, available] at accepted

end SignalVolatileObservation
