/-
Why a webhook event a provider sends late, at or below the sequence its
subject already admitted, never replaces the newer state.
-/

/- Assumptions & Code-Path Map
System guarantee: once a subject's cursor holds sequence `s`, a delivery
at or below `s` changes neither the cursor nor the domain state it
admitted (`external_seq_prevents_clobber`), a delivery above it lands
(`a_newer_event_lands`), and the cursor never falls
(`the_cursor_never_falls`).

Assumptions:
  A1 An admission commit reads its subject's cursor and its delivery in
     the commit that admits it: `opened` in
     crates/worth-jobs/src/admission.rs, which answers stale for a
     sequence at or below `ExternalCursor::last_seq`
     (crates/worth-jobs/src/inbox.rs). Mutants: `>=` for `>` (a replay of
     the admitted sequence admitted again), the guard dropped.
  A2 An owed delivery writes its domain state and moves its cursor to its
     sequence in that one commit, and a stale one only marks itself
     superseded: `book` and `supersede` in
     crates/worth-jobs/src/admission.rs.
  A3 Commits on one subject's cursor are serialized by the commit that
     reads it (the tracked read of review seam 5); concurrency is not
     modelled further.
  A4 The policy is `OutOfOrderPolicy::IgnoreStale`
     (crates/worth-jobs/src/webhook.rs).
  Reachability: `out_of_order_delivery_is_reachable` admits event 2,
  supersedes a late event 1 and a replay of 2 with another body, then
  admits event 3.

Modeled Rust paths: crates/worth-jobs/src/admission.rs,
  crates/worth-jobs/src/inbox.rs, crates/worth-jobs/src/webhook.rs.

Unmodeled Rust paths: signature verification and the two-stage inbox in
  crates/worth-jobs/src/ingress.rs; the certification kit's
  `OutOfOrderWebhookMonotonic` check runs the real platform
  (courts/dst-court/tests/suite/plugin_certification.rs).
-/

namespace MonotonicIngress

/-- One subject: the sequence its cursor holds and the state it admitted. -/
structure State where
  cursor : Option Nat
  body : Option Nat
  deriving DecidableEq, Repr

/-- One delivery: its sequence and the state it carries. -/
structure Event where
  seq : Nat
  body : Nat
  deriving DecidableEq, Repr

/-- Whether a delivery at `seq` is stale against cursor `seen`. -/
def stale (seen : Option Nat) (seq : Nat) : Bool :=
  match seen with
  | none => false
  | some last => decide (seq ≤ last)

/-- An admission commit of `event`. -/
def deliver (state : State) (event : Event) : State :=
  if stale state.cursor event.seq then state
  else { cursor := some event.seq, body := some event.body }

theorem external_seq_prevents_clobber (state : State) (event : Event) (last : Nat)
    (held : state.cursor = some last) (older : event.seq ≤ last) :
    deliver state event = state := by
  simp [deliver, stale, held, older]

theorem a_newer_event_lands (state : State) (event : Event) (last : Nat)
    (held : state.cursor = some last) (newer : last < event.seq) :
    deliver state event = { cursor := some event.seq, body := some event.body } := by
  have : ¬ event.seq ≤ last := Nat.not_le.mpr newer
  simp [deliver, stale, held, this]

theorem the_cursor_never_falls (state : State) (event : Event) (last : Nat)
    (held : state.cursor = some last) :
    ∃ next, (deliver state event).cursor = some next ∧ last ≤ next := by
  by_cases older : event.seq ≤ last
  · exact ⟨last, by simp [deliver, stale, held, older]⟩
  · exact ⟨event.seq, by simp [deliver, stale, held, older], by omega⟩

def fresh : State := { cursor := none, body := none }

theorem out_of_order_delivery_is_reachable :
    deliver fresh ⟨2, 20⟩ = ⟨some 2, some 20⟩ ∧
    deliver (deliver fresh ⟨2, 20⟩) ⟨1, 10⟩ = ⟨some 2, some 20⟩ ∧
    deliver (deliver fresh ⟨2, 20⟩) ⟨2, 21⟩ = ⟨some 2, some 20⟩ ∧
    deliver (deliver fresh ⟨2, 20⟩) ⟨3, 30⟩ = ⟨some 3, some 30⟩ := by
  decide

end MonotonicIngress
