/-!
The WAL member writer visits the occupied prefix of its inline claim array.
Each visited key is compared in both halves. The verified Rust loop consumes
one unit of fuel per miss, and returns immediately on a hit.

Tag 11 writes a length-delimited binding, then the release sequence. The
binding header is the tag byte, candidate generation, and advance count.
Each advance writes its fixed-width name, generation span, record identity,
and payload digest. Backpatching the length preserves the position of each entry.

The committed overlay adds the byte charge of each newly staged delta. A
checkpoint transfers that charge to its in-flight prefix and restores it on
a proven-no-effect flush. The overlay reads the two charges in constant time.

Scratch release clears the logical payload on every exit. An oversized
backing buffer is dropped and the next lease restores the initial reserve.
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/scratch/claims/mod.rs:18-42 sha256:7acc71efaba0b6d3d71ec859b6f21f61e762d1df8e017b9a4bbeae3edd0f9677
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/scratch.rs:9-11 sha256:f3c3f5cb2ca955d9a5a1716048fcc05098d72b762f679dcd8add5afd8d36cb4e
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/scratch.rs:45-63 sha256:6de2c673bd3c31f3b0ce489244610b275b8ac223fb3940e0c08e2ed683d768fe
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/scratch.rs:84-92 sha256:dad74654029c74b1317c94af0ce578fa16223e89b9a6b81f31b8a3cbefb19a61
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/anchor_advance.rs:7-28 sha256:1e857bc8bfe4b30405b936cdd729de6d61af5b73429c78ac52ed9806c28b1f2f
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/operation.rs:3-4 sha256:e926feb988c1081dab09fc717fe09d07d0c4231e0d2fbf6e8965309ed28b0eb4
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/operation.rs:65-77 sha256:e3090b39fecdbee59536f777c32598955bab9fbf2a249ec789f119856450d4e1
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/cursor.rs:3-6 sha256:dde4e91ddb6fca669b3e36d32ce1b86d158884fd860c7c52e40d45accc00dca6
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/cursor.rs:24-32 sha256:912ffdd5f11ab1026d79c0c098b68fb2e93e51a139d168dce2fa123f551b9c09
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/publication/current_root_owner/committed_overlay/chain.rs:13-57 sha256:08b41a7f634fabf9b7744b130b4949c38e9580413ecf4156ad041983abff7c48

-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/scratch.rs:75-83 sha256:4f69ff8397384ee3c18e1698434fd52f22b28dac529516ced4dcedbad108d382

namespace WalHotPathBounds

abbrev Key := BitVec 128 × BitVec 128

def scan (name : Key) : List Key → Bool × Nat
  | [] => (false, 0)
  | claim :: rest =>
    if claim = name then (true, 1)
    else let next := scan name rest
         (next.1, next.2 + 1)

theorem scan_exact (name : Key) (claims : List Key) :
    (scan name claims).1 = true ↔ name ∈ claims := by
  induction claims with
  | nil => simp [scan]
  | cons claim rest ih =>
    by_cases eq : claim = name
    · simp [scan, eq]
    · have ne : name ≠ claim := Ne.symm eq
      simp [scan, eq, ne, ih]

theorem scan_steps (name : Key) (claims : List Key) :
    (scan name claims).2 ≤ claims.length := by
  induction claims with
  | nil => simp [scan]
  | cons claim rest ih =>
    by_cases eq : claim = name
    · simp [scan, eq]
    · simpa [scan, eq] using Nat.succ_le_succ ih

theorem inline_fuel (name : Key) (claims : List Key) (h : claims.length ≤ 8) :
    (scan name claims).2 ≤ 8 := Nat.le_trans (scan_steps name claims) h

def bindingBytes (anchors : Nat) : Nat := 1 + 8 + 1 + anchors * (32 + 8 + 8 + 24 + 32)

theorem binding_fits (anchors : Nat) (h : anchors ≤ 8) : bindingBytes anchors ≤ 1024 := by
  unfold bindingBytes
  omega

theorem one_binding_entry (anchors : Nat) : bindingBytes (anchors + 1) = bindingBytes anchors + 104 := by
  unfold bindingBytes
  omega

def lengthBytes (n : Nat) : List (BitVec 8) :=
  (List.range 8).map fun i => BitVec.ofNat 8 (n / 256 ^ i)

def backpatch (earlier body : List (BitVec 8)) : List (BitVec 8) :=
  let encoded := earlier ++ List.replicate 8 0 ++ body
  encoded.take earlier.length ++ lengthBytes body.length ++ encoded.drop (earlier.length + 8)

theorem backpatch_matches_length_then_bytes (earlier body : List (BitVec 8)) :
    backpatch earlier body = earlier ++ lengthBytes body.length ++ body := by
  simp [backpatch, List.append_assoc, List.drop_append]

structure ResidentCharge where
  pending : Nat
  taken : Nat

def resident (charge : ResidentCharge) : Nat := charge.pending + charge.taken

def install (charge : ResidentCharge) (frames : List Nat) : ResidentCharge :=
  { charge with pending := charge.pending + frames.sum }

def take (charge : ResidentCharge) : ResidentCharge := ⟨0, charge.pending⟩

def restore (charge : ResidentCharge) : ResidentCharge := ⟨charge.pending + charge.taken, 0⟩

theorem install_charges_only_new_frames (charge : ResidentCharge) (frames : List Nat) :
    resident (install charge frames) = resident charge + frames.sum := by
  simp [resident, install]
  omega

theorem take_keeps_charge (charge : ResidentCharge) (serial : charge.taken = 0) :
    resident (take charge) = resident charge := by
  simp [resident, take, serial]

theorem restore_keeps_charge (charge : ResidentCharge) :
    resident (restore charge) = resident charge := by
  simp [resident, restore]

def releaseCapacity (capacity : Nat) : Nat := if 256 * 1024 < capacity then 0 else capacity

theorem release_bounded (capacity : Nat) : releaseCapacity capacity ≤ 256 * 1024 := by
  unfold releaseCapacity
  split <;> omega

theorem oversized_release_restores_empty_backing (capacity : Nat) (h : 256 * 1024 < capacity) :
    releaseCapacity capacity = 0 := by
  simp [releaseCapacity, h]

def acquireCapacity (capacity : Nat) : Nat := if capacity = 0 then 64 * 1024 else capacity

theorem next_lease_after_oversized_release (capacity : Nat) (h : 256 * 1024 < capacity) :
    acquireCapacity (releaseCapacity capacity) = 64 * 1024 := by
  simp [releaseCapacity, acquireCapacity, h]

theorem inline_claim_vectors :
    scan (1, 2) [(1, 2), (1, 3)] = (true, 1) ∧
      scan (1, 3) [(1, 2), (1, 3)] = (true, 2) ∧
      scan (2, 3) [(1, 2), (1, 3)] = (false, 2) := by decide

end WalHotPathBounds
