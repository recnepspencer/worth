-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/runtime.rs:221-223 sha256:097ebdb513b4ca3886491bf1c56ed66c0e8516e132bdc92ae8329ef3be44f398
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/close.rs:196-208 sha256:bb147d666a31d463d840612e6e2b43b8792e12f857ef24080ea5b992a116c7ea
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/owned_session/snapshot.rs:143-151 sha256:e6b8443dd72edf15323d45f6c17d875fdb183478248ba79ac141ef1074f459ef
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/retained_read_runtime.rs:105-114 sha256:5d434e442bc0615caf217f03901aee6d408265cb8408519aeeb9b3014537afde
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/product_operation/reading.rs:266-285 sha256:ff3aba52c73ebc58fcac9bd3758bd87ac0f1036edb36e6ade8a29ae9025443e6
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/product_operation/reading.rs:208-231 sha256:6dd2cb7a0982a2f4f33b8a92971b2cb6ef5d88fdc7b85ea4eb9cf754ccdf8f4a
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/ordinary_read/reading_scope_path.rs:63-66 sha256:44c775d0503b18c2427bc700444c9da8a6d265a19ce28a6e49430d96f6471729
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/ordinary_read/reading_scope_path.rs:87-108 sha256:75b52a2507d9b2a0fc0b33c8f2a7a5d14421b4ab702b0d4dd09f6805574154da
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/ordinary_read/reading_scope_path.rs:169-174 sha256:be3ca89cce58cdca8227c3bdf9662f949f2018a4ff319fac2cbc5c6a2a9c01a3
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/retained_commit.rs:35-45 sha256:197b9425022c4b09e98463e85e0fad6a0ebdfffecc7bb599e19b777aa0f113a5
-- proof-mirror: crates/worth-runtime-world/src/history/catalog/reservation.rs:299-308 sha256:30578b442302183d628ffa36d21c943dc5f2b2a10826c17956ba4b079a11d7c2
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/execution/pin.rs:83-103 sha256:34afa7f6858b6aab8de161c8b3c5bfd0fe7a113863473b940029346a0b653287
-- proof-mirror: crates/worth-execution/src/authority/lease/serial_backing.rs:13-22 sha256:2ff2b187cfd479a92ae5f2b9a65b8dca908743302658a52f5bc91a5d926cee55
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session.rs:355-377 sha256:ba2013ff6bfa8cbe05250a8c0e1a9e286019b58c0d4a346e91d7af5c11724e06
-- proof-mirror: workspaces/worth-query/crates/worth-query-host/src/session/lease.rs:127-157 sha256:c404ec77cce8d58cd4e6e89d0394fde87b8c228df6f6a1f035d9222cc604370b
/-!
The owned snapshot keeps one strong loan of the serving Home. Rust drops the
observation before its Home loan. Borrowed snapshots already protect the
serving allocation through their lifetime. The close court exercises refusal,
resumption, a second read, release and close against the actual Home.

A reading authorizes at the serving head. Reuse of its admitted read lease
requires equality of the runtime, schema, and complete product observation.
For a different commit, root resolution still runs against the retained basis.
For a related authorization scope, its exact endpoint must also agree.
-/
namespace PinnedHomeReads

structure CloseCustody where
  snapshots : Nat
  calls : Nat

def admitClose (custody : CloseCustody) : Bool :=
  decide (custody.snapshots + custody.calls = 0)

theorem held_snapshot_refuses_close (otherSnapshots calls : Nat) :
    admitClose ⟨otherSnapshots + 1, calls⟩ = false := by
  simp [admitClose]

theorem active_call_refuses_close (snapshots otherCalls : Nat) :
    admitClose ⟨snapshots, otherCalls + 1⟩ = false := by
  simp [admitClose]

theorem drained_custody_allows_close : admitClose ⟨0, 0⟩ = true := rfl

structure ReadBasis where
  runtime : Nat
  schema : Nat
  branch : Nat
  incarnation : Nat
  generation : Nat
  commit : Nat
  componentBasis : Nat
  deriving DecidableEq

def useAdmittedBasis (current retained : ReadBasis) : ReadBasis :=
  if current = retained then current else retained

theorem reuse_keeps_exact_retained_basis (current retained : ReadBasis) :
    useAdmittedBasis current retained = retained := by
  unfold useAdmittedBasis
  split
  · assumption
  · rfl

def retainedScopeMatches (authorized : Nat) : Option Nat → Bool
  | some retained => decide (retained = authorized)
  | none => false

theorem retained_read_cannot_cross_related_scopes (authorized retained : Nat)
    (admitted : retainedScopeMatches authorized (some retained) = true) :
    retained = authorized := by
  simpa [retainedScopeMatches] using admitted

theorem absent_related_scope_is_refused (authorized : Nat) :
    retainedScopeMatches authorized none = false := rfl


/-- The World holds one exact successor on the fresh publication path.
A request that does not publish gives no observation to the caller. -/
inductive PublicationOutcome
  | refused
  | committed (revision : Nat)

def returnedPin : PublicationOutcome → Option Nat
  | .refused => none
  | .committed revision => some revision

theorem refusal_has_no_pin : returnedPin .refused = none := rfl

theorem a_returned_pin_matches_the_publication (revision pin : Nat)
    (returned : returnedPin (.committed revision) = some pin) : revision = pin := by
  exact Option.some.inj returned

/-- Admission under the finite inline policy of one pinned read. Under an
installed process authority, admission continues to use that shared owner. -/
structure ReadBudget where
  limit : Nat
  charged : Nat
  deriving DecidableEq

def ReadBudget.reserve (budget : ReadBudget) (bytes : Nat) : Option ReadBudget :=
  if budget.charged + bytes ≤ budget.limit then
    some { budget with charged := budget.charged + bytes }
  else none

theorem a_reservation_fits_the_original_limit
    (before after : ReadBudget) (bytes : Nat)
    (reserved : before.reserve bytes = some after) :
    after.charged ≤ before.limit := by
  unfold ReadBudget.reserve at reserved
  split at reserved
  · cases reserved
    assumption
  · contradiction

def reserveSecond (pair : ReadBudget × ReadBudget) (bytes : Nat) :
    ReadBudget × Option ReadBudget :=
  (pair.1, pair.2.reserve bytes)

theorem another_reader_keeps_its_own_custody
    (first second : ReadBudget) (bytes : Nat) :
    (reserveSecond (first, second) bytes).1 = first := rfl

end PinnedHomeReads
