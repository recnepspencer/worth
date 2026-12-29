/-
Why a webhook event a provider sends late, at or below the sequence its
subject already admitted, never replaces the newer state, over any
trace of deliveries.

Conformance: `ingressVector` is whether each delivery of `trace`, one
subject's events out of order and replayed, is admitted (1) or
superseded (0). The worth-jobs suite
(`crates/worth-jobs/tests/suite/formal_vectors.rs`) parses the list from
this file and delivers the same trace to a live mount, and
`ingress_vector` proves the model produces it.
-/

/- Assumptions & Code-Path Map
System guarantee: once a subject's cursor holds sequence `s`, a delivery
at or below `s` changes neither the cursor nor the domain state it
admitted (`external_seq_prevents_clobber`), a delivery above it lands
(`a_newer_event_lands`), and the cursor never falls
(`the_cursor_never_falls`). Over a whole trace the cursor holds the
greatest sequence delivered (`cursor_tracks_the_greatest`), never falls
(`a_trace_never_lowers_the_cursor`), and a delivery at or below it
changes nothing (`late_events_never_clobber`).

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
  admits event 3; `ingressVector` is the production trace.

Modeled Rust paths: crates/worth-jobs/src/admission.rs,
  crates/worth-jobs/src/inbox.rs, crates/worth-jobs/src/webhook.rs.

Unmodeled Rust paths: signature verification and the two-stage inbox in
  crates/worth-jobs/src/ingress.rs; the certification kit's
  `OutOfOrderWebhookMonotonic` check runs the real platform
  (courts/dst-court/tests/suite/plugin_certification.rs).

Rust witnesses:
  crates/worth-jobs/tests/suite/formal_vectors.rs::a_mount_admits_the_lean_models_trace_as_it_does
  courts/dst-court/tests/suite/plugin_certification.rs::the_honest_mirror_plugin_passes_all_thirteen_checks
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

/-- Delivering `events` in order, from `state`. -/
def deliverAll (state : State) (events : List Event) : State :=
  events.foldl deliver state

/-- The greatest of `floor` and every sequence of `events`. -/
def greatest (floor : Nat) (events : List Event) : Nat :=
  events.foldl (fun m e => max m e.seq) floor

theorem cursor_tracks_the_greatest (events : List Event) (last : Nat) (body : Option Nat) :
    (deliverAll ⟨some last, body⟩ events).cursor = some (greatest last events) := by
  induction events generalizing last body with
  | nil => rfl
  | cons e rest ih =>
    simp only [deliverAll, greatest, List.foldl_cons] at ih ⊢
    by_cases older : e.seq ≤ last
    · have held : deliver ⟨some last, body⟩ e = ⟨some last, body⟩ := by
        simp [deliver, stale, older]
      rw [held, show max last e.seq = last by omega]
      exact ih last body
    · have lands : deliver ⟨some last, body⟩ e = ⟨some e.seq, some e.body⟩ := by
        simp [deliver, stale, older]
      rw [lands, show max last e.seq = e.seq by omega]
      exact ih e.seq (some e.body)

theorem greatest_is_at_least (events : List Event) (floor : Nat) :
    floor ≤ greatest floor events := by
  induction events generalizing floor with
  | nil => exact Nat.le_refl _
  | cons e rest ih =>
    simp only [greatest, List.foldl_cons] at ih ⊢
    exact Nat.le_trans (Nat.le_max_left floor e.seq) (ih _)

theorem a_trace_never_lowers_the_cursor (events : List Event) (last : Nat) (body : Option Nat) :
    ∃ next, (deliverAll ⟨some last, body⟩ events).cursor = some next ∧ last ≤ next :=
  ⟨_, cursor_tracks_the_greatest events last body, greatest_is_at_least events last⟩

theorem late_events_never_clobber (events : List Event) (event : Event) (last : Nat)
    (body : Option Nat) (late : event.seq ≤ greatest last events) :
    deliverAll ⟨some last, body⟩ (events ++ [event]) = deliverAll ⟨some last, body⟩ events := by
  simp only [deliverAll, List.foldl_append, List.foldl_cons, List.foldl_nil]
  exact external_seq_prevents_clobber _ event _ (cursor_tracks_the_greatest events last body) late

/-- One subject's deliveries, out of order and replayed. -/
def trace : List Event := [⟨2, 20⟩, ⟨1, 10⟩, ⟨2, 21⟩, ⟨3, 30⟩, ⟨3, 31⟩, ⟨5, 50⟩, ⟨4, 40⟩]

/-- Whether each delivery of `events` from `state` is admitted. -/
def admitted : State → List Event → List UInt8
  | _, [] => []
  | state, e :: rest => (if stale state.cursor e.seq then 0 else 1) :: admitted (deliver state e) rest

/-- Admitted 1, superseded 0, for each delivery of `trace` in order. -/
def ingressVector : Array UInt8 :=
  #[1,0,0,1,0,1,0]

theorem ingress_vector : admitted fresh trace = ingressVector.toList := by
  decide

end MonotonicIngress
