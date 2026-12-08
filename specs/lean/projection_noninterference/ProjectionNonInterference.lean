-- proof-mirror: workspaces/worth-net/crates/worth-net/src/projection/differ.rs:31-67 sha256:5ed2af1784f9b299732daf7160c8e1c560ba06d65ed4932cd55d7d30620ba608
-- proof-mirror: workspaces/worth-net/crates/worth-net/src/projection/differ.rs:16-22 sha256:0b1cf183ba72bac6f3c441b0d1c36e12d3ba58f6de7bd4ab4f66c13f76136919
-- proof-mirror: workspaces/worth-net/crates/worth-net/src/projection/stream.rs:206-229 sha256:80cd4f4326896dd010ea1dddf664d601cc7d235cf8a048471d09a6555ab13eaa
-- proof-mirror: workspaces/worth-net/crates/worth-net/src/client/cache.rs:40-49 sha256:1a2534be4e2cbe3479fad24ae67e260acfab94856e774d7b2fe0940e4ebecae1
-- proof-mirror: workspaces/worth-net/crates/worth-net/src/client/cache.rs:203-208 sha256:4a7dbae1b96185190b4ecb809d5497211a3bd03a293a104537168aa0147a3478

import Std

namespace ProjectionNonInterference

inductive Event (World : Type) where
  | commit (world : World)
  | heartbeat
  | revoke

inductive Observation (View : Type) where
  | changed (view : View)
  | heartbeat
  | revoke

inductive Frame (Patch : Type) where
  | delta (peerSeq : Nat) (patch : Patch)
  | heartbeat
  | revoked
  deriving DecidableEq

def observations [DecidableEq View] (disclose : World → View) :
    View → List (Event World) → List (Observation View)
  | _, [] => []
  | current, .commit world :: events =>
      let next := disclose world
      if next = current then observations disclose current events
      else .changed next :: observations disclose next events
  | current, .heartbeat :: events => .heartbeat :: observations disclose current events
  | _, .revoke :: _ => [.revoke]

def wireTranscript [DecidableEq Patch] (disclose : World → View)
    (diff : View → View → Patch) (empty : Patch) :
    View → Nat → List (Event World) → List (Frame Patch)
  | _, _, [] => []
  | current, peerSeq, .commit world :: events =>
      let next := disclose world
      let patch := diff current next
      if patch = empty then wireTranscript disclose diff empty current peerSeq events
      else .delta (peerSeq + 1) patch :: wireTranscript disclose diff empty next (peerSeq + 1) events
  | current, peerSeq, .heartbeat :: events =>
      .heartbeat :: wireTranscript disclose diff empty current peerSeq events
  | _, _, .revoke :: _ => [.revoked]

def framesFromObservations (diff : View → View → Patch) :
    View → Nat → List (Observation View) → List (Frame Patch)
  | _, _, [] => []
  | current, peerSeq, .changed next :: visible =>
      .delta (peerSeq + 1) (diff current next) :: framesFromObservations diff next (peerSeq + 1) visible
  | current, peerSeq, .heartbeat :: visible =>
      .heartbeat :: framesFromObservations diff current peerSeq visible
  | _, _, .revoke :: _ => [.revoked]

theorem transcript_factors_through_observations [DecidableEq View] [DecidableEq Patch]
    (disclose : World → View) (diff : View → View → Patch) (empty : Patch)
    (diffEmpty : ∀ current next, diff current next = empty ↔ next = current)
    (events : List (Event World)) (current : View) (peerSeq : Nat) :
    wireTranscript disclose diff empty current peerSeq events =
      framesFromObservations diff current peerSeq (observations disclose current events) := by
  induction events generalizing current peerSeq with
  | nil => rfl
  | cons event events ih =>
    cases event with
    | commit world =>
      by_cases same : disclose world = current
      · have emptyDiff : diff current current = empty := (diffEmpty current current).2 rfl
        simp [wireTranscript, observations, same, emptyDiff, ih]
      · have changed : diff current (disclose world) ≠ empty :=
          fun equal => same ((diffEmpty current (disclose world)).1 equal)
        simp [wireTranscript, observations, same, changed, framesFromObservations, ih]
    | heartbeat => simp [wireTranscript, observations, framesFromObservations, ih]
    | revoke => rfl

theorem equal_peer_observations_give_equal_transcripts [DecidableEq View] [DecidableEq Patch]
    (disclose : World → View) (diff : View → View → Patch) (empty : Patch)
    (diffEmpty : ∀ current next, diff current next = empty ↔ next = current)
    (current : View) (peerSeq : Nat) (left right : List (Event World))
    (equivalent : observations disclose current left = observations disclose current right) :
    wireTranscript disclose diff empty current peerSeq left =
      wireTranscript disclose diff empty current peerSeq right := by
  rw [transcript_factors_through_observations disclose diff empty diffEmpty left,
      transcript_factors_through_observations disclose diff empty diffEmpty right, equivalent]

theorem equal_peer_observations_give_equal_bytes [DecidableEq View] [DecidableEq Patch]
    (disclose : World → View) (diff : View → View → Patch) (empty : Patch)
    (diffEmpty : ∀ current next, diff current next = empty ↔ next = current)
    (encode : Frame Patch → List UInt8)
    (current : View) (peerSeq : Nat) (left right : List (Event World))
    (equivalent : observations disclose current left = observations disclose current right) :
    (wireTranscript disclose diff empty current peerSeq left).flatMap encode =
      (wireTranscript disclose diff empty current peerSeq right).flatMap encode := by
  rw [equal_peer_observations_give_equal_transcripts disclose diff empty diffEmpty
    current peerSeq left right equivalent]

def leaseAllows (challengedAt ttl now : Nat) : Prop :=
  now < challengedAt + ttl

theorem partition_expires_a_lease_issued_before_revocation
    (challengedAt revokedAt ttl now : Nat)
    (challengePrecedesRevocation : challengedAt ≤ revokedAt)
    (leaseWindowElapsed : revokedAt + ttl ≤ now) :
    ¬ leaseAllows challengedAt ttl now := by
  unfold leaseAllows
  omega

theorem response_at_or_after_deadline_cannot_renew
    (challengedAt receivedAt ttl : Nat) (delayed : challengedAt + ttl ≤ receivedAt) :
    ¬ leaseAllows challengedAt ttl receivedAt := by
  unfold leaseAllows
  omega

end ProjectionNonInterference
