/-
Checkpoint members leave for physical publication as shared handles on the
checkpoint's own byte custody, not as a second request-funded copy.

Mirrors
  workspaces/worth-store/crates/worth-store-relational/src/section/checkpoint/
    members.rs     `bill` -> `sharedBill`, `unfunded_payload` -> `unfunded`;
                   the 16 KiB chunked copy and its table-plus-payload bill
                   this file replaced -> `copyChunked`, `copyingBill`
  workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/
    member.rs                  `written`, `content`, `kept` -> `written`, `content`;
                               a staged member keys and digests as a carried one
    publication/admission.rs   `admit` key check -> `admits`,
                               `content_digest` kind byte -> `kind`
    publication/member_payload.rs
                               `SharedMemberSource::read_next` -> `streamed`

The shared handle carries exactly the bytes the copy carried (`shared_eq_copy`),
so every digest over member bytes is unchanged (`digest_unchanged`), and the
anchored value's content identity ignores custody (`content_digest_unchanged`).
The shared bill never exceeds the copying bill (`shared_le_copying`), charges
nothing for bytes their owner already funds (`funded_charges_table_only`),
still charges every byte no owner funds (`unfunded_charged_in_full`), always
charges the member table (`table_always_charged`), and between owner and
transport every retained byte is billed exactly once
(`every_byte_billed_once`). Admission refuses below that bill with no residual
charge (`refused_below_bill`, `refusal_leaves_ledger`), and a budget strictly
between the two bills admits only the shared transport (`red_to_green`). A
member whose key does not hash its bytes is refused in either custody
(`corrupted_refused`).
-/
-- proof-mirror: workspaces/worth-store/crates/worth-store-relational/src/section/checkpoint/members.rs:99-141 sha256:1803e4eb8413db24e6d7e6b09b3bb0c5b0a8855e4387a50f6b42391600da6cf6
-- proof-mirror: workspaces/worth-store/crates/worth-store-relational/src/section/checkpoint/members.rs:200-221 sha256:ec72a13349d43cc9730111d24533a4eed5a100b6b1678415a7f43388850e5ab6
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/member.rs:108-152 sha256:e8c1d806847ab5018e65ea750e606295da809ca083b03527571dd14eedd7a280
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/admission.rs:32-52 sha256:e783812e24346f4bb65c3e0b9d71c50e2e8d1663e0460ab8f191e092dd6e39b5
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/admission.rs:130-139 sha256:42bb387cc7cdcc84ecc7747c3f802c37b692802fa3ceff7a94039ffb2f284519
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/member_payload.rs:47-59 sha256:12429fb188b6c261c745a71ffbca1ec8a7fc15b107d268db08260d150f3c0810
import Std

namespace CheckpointMemberTransport

/-! ## Bytes: the removed copy versus the shared handle -/

/-- The former transport copied each member in fixed `n`-byte chunks. -/
def chunks (n : Nat) (positive : 0 < n) : List α → List (List α)
  | [] => []
  | x :: xs => (x :: xs).take n :: chunks n positive ((x :: xs).drop n)
termination_by l => l.length
decreasing_by simp; omega

def copyChunked (n : Nat) (positive : 0 < n) (bytes : List α) : List α :=
  (chunks n positive bytes).flatten

theorem copyChunked_eq (n : Nat) (positive : 0 < n) :
    ∀ bytes : List α, copyChunked n positive bytes = bytes
  | [] => by simp [copyChunked, chunks]
  | x :: xs => by
    unfold copyChunked
    rw [chunks, List.flatten_cons]
    have rest := copyChunked_eq n positive ((x :: xs).drop n)
    unfold copyChunked at rest
    rw [rest]
    exact List.take_append_drop n (x :: xs)
termination_by bytes => bytes.length
decreasing_by simp; omega

/-- The shared handle hands publication the checkpoint's bytes themselves. -/
def shared (bytes : List α) : List α := bytes

/-- `SharedMemberSource` yields its bytes front to back in windows of any
positive width; publication concatenates the windows. -/
def streamed (width : Nat) (positive : 0 < width) (bytes : List α) : List α :=
  (chunks width positive bytes).flatten

theorem shared_eq_copy (bytes : List α) : shared bytes = copyChunked 16384 (by decide) bytes :=
  (copyChunked_eq 16384 (by decide) bytes).symm

theorem streamed_eq_shared (width : Nat) (positive : 0 < width) (bytes : List α) :
    streamed width positive bytes = shared bytes :=
  copyChunked_eq width positive bytes

/-- Member keys, record checksums and payload digests are functions of bytes. -/
theorem digest_unchanged (digest : List α → δ) (bytes : List α) :
    digest (streamed 4093 (by decide) (shared bytes))
      = digest (copyChunked 16384 (by decide) bytes) := by
  rw [streamed_eq_shared, shared, shared, copyChunked_eq]

/-! ## Content identity is custody-independent -/

inductive Custody
  | owned
  | sharedHandle
  deriving DecidableEq

inductive Member
  | new (custody : Custody) (key : Nat) (bytes : List Nat) (isolated : Bool)
  | carried (key length : Nat)
  /-- Made durable by a staging session and adopted without a rewrite; see
  `specs/lean/anchored_staged_members`. Kept exactly as a carried member. -/
  | staged (key length : Nat)

/-- `content_digest`'s kind byte. -/
def kind : Member → Nat
  | .new _ _ _ false => 0
  | .carried _ _ => 1
  | .staged _ _ => 1
  | .new _ _ _ true => 2

/-- `content`: the key and length a retry is compared by. -/
def content : Member → Nat × Nat
  | .new _ key bytes _ => (key, bytes.length)
  | .carried key length => (key, length)
  | .staged key length => (key, length)

/-- Every input `content_digest` hashes for one member, in order. -/
def entry (member : Member) : Nat × Nat × Nat :=
  (kind member, content member)

def withCustody (custody : Custody) : Member → Member
  | .new _ key bytes isolated => .new custody key bytes isolated
  | .carried key length => .carried key length
  | .staged key length => .staged key length

theorem entry_custody_independent (custody : Custody) (member : Member) :
    entry (withCustody custody member) = entry member := by
  cases member with
  | new _ key bytes isolated => cases isolated <;> rfl
  | carried => rfl
  | staged => rfl

theorem content_digest_unchanged (digest : List (Nat × Nat × Nat) → δ)
    (custody : Custody) (members : List Member) :
    digest ((members.map (withCustody custody)).map entry) = digest (members.map entry) := by
  congr 1
  induction members with
  | nil => rfl
  | cons member rest ih =>
    simp only [List.map_cons, entry_custody_independent, List.cons.injEq, true_and]
    simpa using ih

/-! ## Admission: a key must hash its bytes, whatever the custody -/

def admits (hash : List Nat → Nat) : Member → Bool
  | .new _ key bytes _ => hash bytes == key
  | .carried _ _ => true
  | .staged _ _ => true

theorem admits_custody_independent (hash : List Nat → Nat) (custody : Custody)
    (member : Member) : admits hash (withCustody custody member) = admits hash member := by
  cases member <;> rfl

theorem corrupted_refused (hash : List Nat → Nat) (custody : Custody) (key : Nat)
    (bytes : List Nat) (isolated : Bool) (damaged : hash bytes ≠ key) :
    admits hash (.new custody key bytes isolated) = false := by
  simp [admits, damaged]

/-! ## The bill -/

/-- One new member's custody: its length and the payload bytes its owner
already billed (`charged_payload_bytes`, zero for external bytes). -/
structure Funding where
  length : Nat
  charged : Nat

/-- `unfunded_payload`: `length.saturating_sub(charged)`. -/
def unfunded (member : Funding) : Nat := member.length - member.charged

/-- The former bill: the member table plus every new member's copied bytes. -/
def copyingBill (table : Nat) (members : List Funding) : Nat :=
  table + (members.map Funding.length).sum

/-- `bill`: the member table plus only the payload no owner funds. -/
def sharedBill (table : Nat) (members : List Funding) : Nat :=
  table + (members.map unfunded).sum

theorem unfunded_le_length (member : Funding) : unfunded member ≤ member.length :=
  Nat.sub_le _ _

theorem sum_map_le (f g : Funding → Nat) (pointwise : ∀ member, f member ≤ g member) :
    ∀ members : List Funding, (members.map f).sum ≤ (members.map g).sum
  | [] => Nat.le_refl 0
  | member :: rest => by
    simp only [List.map_cons, List.sum_cons]
    exact Nat.add_le_add (pointwise member) (sum_map_le f g pointwise rest)

theorem shared_le_copying (table : Nat) (members : List Funding) :
    sharedBill table members ≤ copyingBill table members :=
  Nat.add_le_add_left (sum_map_le _ _ unfunded_le_length members) table

theorem table_always_charged (table : Nat) (members : List Funding) :
    table ≤ sharedBill table members :=
  Nat.le_add_right _ _

/-- No double charge: bytes their owner funds add nothing to the transport. -/
theorem funded_charges_table_only (table : Nat) :
    ∀ members : List Funding, (∀ member ∈ members, member.length ≤ member.charged) →
      sharedBill table members = table
  | [], _ => rfl
  | member :: rest, funded => by
    have head : unfunded member = 0 := Nat.sub_eq_zero_of_le (funded member (by simp))
    have tail := funded_charges_table_only table rest (fun m inRest => funded m (by simp [inRest]))
    simp only [sharedBill, List.map_cons, List.sum_cons, head, Nat.zero_add] at tail ⊢
    exact tail

/-- No under-charge: bytes no owner funds are billed in full, as the copy was. -/
theorem unfunded_charged_in_full (table : Nat) :
    ∀ members : List Funding, (∀ member ∈ members, member.charged = 0) →
      sharedBill table members = copyingBill table members
  | [], _ => rfl
  | member :: rest, external => by
    have head : unfunded member = member.length := by
      simp [unfunded, external member (by simp)]
    have tail := unfunded_charged_in_full table rest
      (fun m inRest => external m (by simp [inRest]))
    simp only [sharedBill, copyingBill, List.map_cons, List.sum_cons, head] at tail ⊢
    omega

/-- Owner charge plus transport charge covers every retained member byte, and
the transport adds nothing where the owner already covers it. -/
theorem every_byte_billed_once (member : Funding) :
    member.length ≤ min member.length member.charged + unfunded member
      ∧ min member.length member.charged + unfunded member = member.length := by
  simp only [unfunded]
  omega

/-- The peak the copy added over the checkpoint: exactly the funded bytes it
billed a second time. -/
theorem peak_reduction (table : Nat) (members : List Funding) :
    copyingBill table members
      = sharedBill table members + (members.map fun m => min m.length m.charged).sum := by
  induction members with
  | nil => simp [copyingBill, sharedBill]
  | cons member rest ih =>
    simp only [copyingBill, sharedBill, List.map_cons, List.sum_cons] at ih ⊢
    have := (every_byte_billed_once member).2
    omega

/-! ## Fail-closed admission -/

/-- `reserve_retained_memory` against `available` bytes: the remaining room,
or a refusal that leaves the ledger unchanged. -/
def reserve (available bill : Nat) : Option Nat :=
  if bill ≤ available then some (available - bill) else none

theorem refused_below_bill (available table : Nat) (members : List Funding)
    (tight : available < sharedBill table members) :
    reserve available (sharedBill table members) = none := by
  simp [reserve, Nat.not_le.mpr tight]

/-- A refusal returns the very ledger it was given: nothing leaks. -/
theorem refusal_leaves_ledger (available bill : Nat) (refused : reserve available bill = none) :
    (reserve available bill).getD available = available := by
  rw [refused]; rfl

theorem red_to_green (available table : Nat) (members : List Funding)
    (fits : sharedBill table members ≤ available)
    (overflows : available < copyingBill table members) :
    reserve available (copyingBill table members) = none
      ∧ reserve available (sharedBill table members)
        = some (available - sharedBill table members) := by
  simp [reserve, Nat.not_le.mpr overflows, fits]

/-- A budget strictly between the bills exists whenever any member is funded. -/
theorem red_to_green_window (table : Nat) (members : List Funding)
    (someFunded : 0 < (members.map fun m => min m.length m.charged).sum) :
    sharedBill table members < copyingBill table members := by
  rw [peak_reduction table members]
  omega

end CheckpointMemberTransport
