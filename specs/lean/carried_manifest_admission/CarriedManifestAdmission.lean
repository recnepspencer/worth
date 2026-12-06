/-
A WAL-first commit carries the routing, segment-membership and free-space
membership blocks it staged into the next commit's reads of them, and that carried admission is
observationally the fresh resident validation it replaces.

Mirrors (worth-store/src/physical_runtime)
  integrity/resident_admission/carried_manifest.rs
                       `from_staged`                    -> `fromStaged`
                       `admit`                          -> `admitCarried`, `admitHeld`
                       `RoutingBlocks::binds`,
                       `MembershipBlocks::binds`,
                       `FreeSpaceBlocks::binds`         -> `binds`
  record_serving/access/manifest_routing/reader.rs
                       `read_block_with_len`,
                       `carried_block`                  -> `read`
  record_serving/access/segment_membership.rs
                       `read_block_with_len`            -> `read`
  record_serving/planning/free_space_routing/reader.rs
                       `read_block_with_len`            -> `read`
  record_serving/publication/director/committed_staging.rs
                       `stage_root_frames`, carry       -> `fromStaged`, `SlotStep`
  record_serving/residency/carried_manifest_slot.rs
                       `replace`, `snapshot`            -> `Slot`


Model.

* Oracle. Fresh validation of a resident frame `r` read through reference
  `ref` under tree `t` (`validate_root_routing_block`,
  `validate_segment_membership_block`, `validate_free_space_membership_block`,
  then `project_block`) checks the frame
  seal (`sealed`: the header and payload CRC32C, kind and format
  `decode_durable_frame` verifies), projects the payload (`project`, the pure
  projection a memo-reusing read also runs), and binds the scope: the
  whole-frame checksum (`checksum`, `durable_artifact_checksum`) is the
  reference's checksum (`refCk`), the block's tree identity is `t`, and the
  block's reference under that checksum is `ref` (generation, block, level,
  first and last key). Nothing is assumed about any oracle function.
* Proof carriage. A carry holds a frame's artifact name and the exact bytes
  staging retained (staging proved the resident copy equal to them,
  `RetainedCopyProof`). Those bytes are what the format encoder produced, and
  the encoder seals what it encodes: `Staged.encoded` states that `sealed`
  holds of them. This is the codec's own contract (encode then validate is
  intact), the one hypothesis the theorems carry; the Rust court
  `tests/carried_manifest_admission.rs` checks it against the production encoder and
  integrity validator on the bytes a real successor root stages.
* Admission. A carried frame admits a resident frame only when the artifact
  the reference names is the carried artifact, every resident byte equals the
  carried bytes, the incarnation is live, and the scope binding holds; it then
  returns the carried bytes' projection. Everything else is refused and the
  read takes fresh validation unchanged.
* Equivalence. For every slot of encoded carries (or none), a read admits
  exactly what fresh validation admits (`read_eq_fresh`), after any history of
  settles (`every_read_fresh`); stale carries change nothing
  (`stale_carry_harmless`).
* Decoded reuse. The first admission of a carried frame holds its decoded
  block with the scope it was bound under; a later read of the same scope
  returns it (`admitHeld`) and equals a recomputed admission
  (`held_eq_admit`), so the decoded share never changes an answer.
* Bound. `fromStaged` keeps only routing and membership frames and carries
  nothing when their bytes exceed the cap (`fromStaged_bounded`).
* Cost. Reading one block `n ≥ 1` times in a commit costs fresh validation
  three CRC32C passes and `n` projections (`freshRun`); a carried block costs
  one CRC32C pass and one projection (`carriedRun`), whatever `n`
  (`carried_saves`).
-/
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/integrity/resident_admission/carried_manifest.rs:62-90 sha256:47eac1e99b1b2c873090d7f9c57b999406da81cf4043d5a197373137762e68c1
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/integrity/resident_admission/carried_manifest.rs:131-171 sha256:5f6602d142e57b141b91e80240b077e23d685cc4978900f08d00d942c5f61fcd
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/integrity/resident_admission/carried_manifest.rs:222-231 sha256:0c0372d3aaa4351f693b76fdc89c6f39c41db9bd5450c401d1dc19a32fb163f4
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/integrity/resident_admission/carried_manifest.rs:273-282 sha256:67ccdbd6442ed9753ec4c9037b0113f06668af146b6c8dbc366099b183d8f2d4
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/integrity/resident_admission/carried_manifest.rs:324-333 sha256:42dc0b90da52ca01fd37e6ecc0e32b3da5693b5005f882f9769cd84fb63a449b
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/manifest_routing/reader.rs:126-128 sha256:24e944596a651d7885c0a2acbd3502bdb8bb3d8956a9510374830ce7a47413f5
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/manifest_routing/reader.rs:186-200 sha256:fb9b445722eae6a2cc23f7ada45a25d7497405f5ff4b9479b4e86fa5b2126782
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/segment_membership.rs:156-166 sha256:3f75e926dd72dc81ed0530a23a597a84c926492615388d8f0613ac8b1b8174e2
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/planning/free_space_routing/reader.rs:262-272 sha256:de940608255c794d5451131b95fe4829de3f071c4aac7a7da8ac694526f8208c
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/residency/carried_manifest_slot.rs:1-28 sha256:f19db7f582aaf80bf080220037cb84b918989f167a65e40c2449401c854ff11d
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/committed_staging.rs:50-76 sha256:7467bedd4d6a9d77e2d25c7059884c78df7b9a7c2c0fa1dba2cd8a0ce82f4cea
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/committed_staging.rs:174-263 sha256:19514f06f981cd54865c5bca7ea041f58c8506a3e29031abacffcc6925d113d0

namespace CarriedManifestAdmission

structure Oracle (Bytes Ref Ck Tree Blk : Type) where
  sealed   : Bytes → Bool
  checksum : Bytes → Ck
  project  : Bytes → Ref → Option Blk
  refCk    : Ref → Ck
  tree     : Blk → Tree
  refOf    : Blk → Ck → Ref

variable {Art Bytes Ref Ck Tree Blk : Type}
  [DecidableEq Art] [DecidableEq Bytes] [DecidableEq Ref] [DecidableEq Ck] [DecidableEq Tree]

/-- The scope binding fresh validation checks after the frame seal. -/
def binds (o : Oracle Bytes Ref Ck Tree Blk) (r : Bytes) (t : Tree) (ref : Ref) (b : Blk) :
    Bool :=
  decide (o.checksum r = o.refCk ref ∧ o.tree b = t ∧ o.refOf b (o.checksum r) = ref)

/-- Fresh resident validation, then the block projection. -/
def fresh (o : Oracle Bytes Ref Ck Tree Blk) (live : Bool) (r : Bytes) (t : Tree) (ref : Ref) :
    Option Blk :=
  if live = true ∧ o.sealed r = true then
    match o.project r ref with
    | some b => if binds o r t ref b = true then some b else none
    | none => none
  else none

/-! ## Carried frames (`CarriedManifestFrames`) -/

structure Carry (Art Bytes : Type) where
  artifact : Art
  bytes    : Bytes

def Carry.Encoded (o : Oracle Bytes Ref Ck Tree Blk) (k : Carry Art Bytes) : Prop :=
  o.sealed k.bytes = true

/-- `admitCarried`: same artifact, every byte equal, live incarnation, then the
carried bytes' projection under the scope binding. -/
def admitCarried (o : Oracle Bytes Ref Ck Tree Blk) (artOf : Ref → Art) (k : Carry Art Bytes)
    (live : Bool) (r : Bytes) (t : Tree) (ref : Ref) : Option Blk :=
  if artOf ref = k.artifact ∧ k.bytes = r ∧ live = true then
    match o.project k.bytes ref with
    | some b => if binds o k.bytes t ref b = true then some b else none
    | none => none
  else none

/-- The first carried frame naming the reference's artifact. -/
def find (artOf : Ref → Art) (ref : Ref) : List (Carry Art Bytes) → Option (Carry Art Bytes)
  | [] => none
  | k :: ks => if k.artifact = artOf ref then some k else find artOf ref ks

/-- `read_block_with_len`: the carried admission, else fresh validation. -/
def read (o : Oracle Bytes Ref Ck Tree Blk) (artOf : Ref → Art)
    (slot : Option (List (Carry Art Bytes))) (live : Bool) (r : Bytes) (t : Tree) (ref : Ref) :
    Option Blk :=
  match (slot.bind (find artOf ref)).bind (fun k => admitCarried o artOf k live r t ref) with
  | some b => some b
  | none => fresh o live r t ref

theorem admit_sound (o : Oracle Bytes Ref Ck Tree Blk) (artOf : Ref → Art)
    (k : Carry Art Bytes) (hk : k.Encoded o) {live : Bool} {r : Bytes} {t : Tree} {ref : Ref}
    {b : Blk} (h : admitCarried o artOf k live r t ref = some b) : fresh o live r t ref = some b := by
  unfold admitCarried at h
  split at h
  · rename_i heq
    obtain ⟨_, hb, hl⟩ := heq
    subst hb hl
    unfold Carry.Encoded at hk
    simpa [fresh, hk] using h
  · cases h

theorem refuses_other_bytes (o : Oracle Bytes Ref Ck Tree Blk) (artOf : Ref → Art)
    (k : Carry Art Bytes) (live : Bool) (r : Bytes) (t : Tree) (ref : Ref) (h : k.bytes ≠ r) :
    admitCarried o artOf k live r t ref = none := by
  simp [admitCarried, h]

theorem refuses_other_artifact (o : Oracle Bytes Ref Ck Tree Blk) (artOf : Ref → Art)
    (k : Carry Art Bytes) (live : Bool) (r : Bytes) (t : Tree) (ref : Ref)
    (h : artOf ref ≠ k.artifact) : admitCarried o artOf k live r t ref = none := by
  simp [admitCarried, h]

theorem refuses_dead_incarnation (o : Oracle Bytes Ref Ck Tree Blk) (artOf : Ref → Art)
    (k : Carry Art Bytes) (r : Bytes) (t : Tree) (ref : Ref) :
    admitCarried o artOf k false r t ref = none := by
  simp [admitCarried]

/-- A reference whose checksum is not the carried bytes' is refused. -/
theorem refuses_other_checksum (o : Oracle Bytes Ref Ck Tree Blk) (artOf : Ref → Art)
    (k : Carry Art Bytes) (live : Bool) (r : Bytes) (t : Tree) (ref : Ref)
    (h : o.checksum k.bytes ≠ o.refCk ref) : admitCarried o artOf k live r t ref = none := by
  unfold admitCarried
  split
  · split <;> simp_all [binds]
  · rfl

/-- A block of another tree, or one whose generation, number, level or key
range is not the reference's, is refused. -/
theorem refuses_other_scope (o : Oracle Bytes Ref Ck Tree Blk) (artOf : Ref → Art)
    (k : Carry Art Bytes) (live : Bool) (r : Bytes) (t : Tree) (ref : Ref)
    (h : ∀ b, o.project k.bytes ref = some b →
      o.tree b ≠ t ∨ o.refOf b (o.checksum k.bytes) ≠ ref) :
    admitCarried o artOf k live r t ref = none := by
  unfold admitCarried
  split
  · split
    · rename_i b hb
      rcases h b hb with h' | h' <;> simp [binds, h']
    · rfl
  · rfl

omit [DecidableEq Bytes] [DecidableEq Ref] [DecidableEq Ck] [DecidableEq Tree] in
theorem find_mem (artOf : Ref → Art) (ref : Ref) :
    ∀ (ks : List (Carry Art Bytes)) {k : Carry Art Bytes}, find artOf ref ks = some k → k ∈ ks
  | [], _, h => by cases h
  | k' :: ks, k, h => by
    unfold find at h
    split at h
    · cases h; exact List.mem_cons_self ..
    · exact List.mem_cons_of_mem _ (find_mem artOf ref ks h)

/-! ## Equivalence with fresh validation -/

def SlotEncoded (o : Oracle Bytes Ref Ck Tree Blk) (slot : Option (List (Carry Art Bytes))) :
    Prop :=
  ∀ ks, slot = some ks → ∀ k ∈ ks, k.Encoded o

theorem read_eq_fresh (o : Oracle Bytes Ref Ck Tree Blk) (artOf : Ref → Art)
    (slot : Option (List (Carry Art Bytes))) (hslot : SlotEncoded o slot)
    (live : Bool) (r : Bytes) (t : Tree) (ref : Ref) :
    read o artOf slot live r t ref = fresh o live r t ref := by
  unfold read
  cases slot with
  | none => rfl
  | some ks =>
    cases hf : find artOf ref ks with
    | none => simp [Option.bind, hf]
    | some k =>
      cases ha : admitCarried o artOf k live r t ref with
      | none => simp [Option.bind, hf, ha]
      | some b =>
        simp only [Option.bind, hf, ha]
        exact (admit_sound o artOf k (hslot ks rfl k (find_mem artOf ref ks hf)) ha).symm

/-- A damaged or unsealed frame fresh validation refuses stays refused. -/
theorem unsealed_refused (o : Oracle Bytes Ref Ck Tree Blk) (artOf : Ref → Art)
    (slot : Option (List (Carry Art Bytes))) (hslot : SlotEncoded o slot)
    (live : Bool) (r : Bytes) (t : Tree) (ref : Ref) (hs : o.sealed r = false) :
    read o artOf slot live r t ref = none := by
  rw [read_eq_fresh o artOf slot hslot]
  simp [fresh, hs]

theorem stale_carry_harmless (o : Oracle Bytes Ref Ck Tree Blk) (artOf : Ref → Art)
    (s s' : Option (List (Carry Art Bytes))) (hs : SlotEncoded o s) (hs' : SlotEncoded o s')
    (live : Bool) (r : Bytes) (t : Tree) (ref : Ref) :
    read o artOf s live r t ref = read o artOf s' live r t ref := by
  rw [read_eq_fresh o artOf s hs, read_eq_fresh o artOf s' hs']

/-! ## Decoded reuse (the held block) -/

/-- What the first admission of a carried frame holds. -/
structure Held (Tree Ref Blk : Type) where
  tree  : Tree
  ref   : Ref
  block : Blk

/-- `admitCarried` with a held block: the same scope returns it, any other scope
admits afresh. Byte equality, artifact and liveness are always rechecked. -/
def admitHeld (o : Oracle Bytes Ref Ck Tree Blk) (artOf : Ref → Art) (k : Carry Art Bytes)
    (held : Option (Held Tree Ref Blk)) (live : Bool) (r : Bytes) (t : Tree) (ref : Ref) :
    Option Blk :=
  if artOf ref = k.artifact ∧ k.bytes = r ∧ live = true then
    match held with
    | some h => if h.tree = t ∧ h.ref = ref then some h.block else admitCarried o artOf k live r t ref
    | none => admitCarried o artOf k live r t ref
  else none

/-- A held block is one an earlier admission of the same carry returned. -/
def HeldFrom (o : Oracle Bytes Ref Ck Tree Blk) (artOf : Ref → Art) (k : Carry Art Bytes)
    (held : Option (Held Tree Ref Blk)) : Prop :=
  ∀ h, held = some h → ∃ live r, admitCarried o artOf k live r h.tree h.ref = some h.block

theorem admit_independent_of_input (o : Oracle Bytes Ref Ck Tree Blk) (artOf : Ref → Art)
    (k : Carry Art Bytes) {live live' : Bool} {r r' : Bytes} {t : Tree} {ref : Ref} {b : Blk}
    (h : admitCarried o artOf k live r t ref = some b)
    (h' : artOf ref = k.artifact ∧ k.bytes = r' ∧ live' = true) :
    admitCarried o artOf k live' r' t ref = some b := by
  unfold admitCarried at h ⊢
  split at h
  · split
    · exact h
    · rename_i hn; exact absurd h' hn
  · cases h

theorem held_eq_admit (o : Oracle Bytes Ref Ck Tree Blk) (artOf : Ref → Art)
    (k : Carry Art Bytes) (held : Option (Held Tree Ref Blk)) (hh : HeldFrom o artOf k held)
    (live : Bool) (r : Bytes) (t : Tree) (ref : Ref) :
    admitHeld o artOf k held live r t ref = admitCarried o artOf k live r t ref := by
  unfold admitHeld
  split
  · rename_i hgate
    cases held with
    | none => rfl
    | some h =>
      simp only
      split
      · rename_i hscope
        obtain ⟨ht, hr⟩ := hscope
        obtain ⟨live₀, r₀, h₀⟩ := hh h rfl
        rw [ht, hr] at h₀
        exact (admit_independent_of_input o artOf k h₀ hgate).symm
      · rfl
  · rename_i hgate
    unfold admitCarried
    simp [hgate]

/-! ## Construction (`from_staged`) and the slot -/

omit [DecidableEq Bytes] [DecidableEq Ref] [DecidableEq Ck] [DecidableEq Tree] in
/-- Staged manifest frames: the exact bytes staging retained, encoder-sealed. -/
structure Staged (o : Oracle Bytes Ref Ck Tree Blk) (Art : Type) where
  artifact : Art
  bytes    : Bytes
  carried  : Bool
  encoded  : o.sealed bytes = true

/-- The routing and membership frames among a commit's staged frames. -/
def kept {o : Oracle Bytes Ref Ck Tree Blk} (staged : List (Staged o Art)) :
    List (Carry Art Bytes) :=
  (staged.filter (·.carried)).map (fun f => ⟨f.artifact, f.bytes⟩)

/-- Routing and membership frames, or nothing past `cap` bytes. -/
def fromStaged {o : Oracle Bytes Ref Ck Tree Blk} (size : Bytes → Nat) (cap : Nat)
    (staged : List (Staged o Art)) : Option (List (Carry Art Bytes)) :=
  if ((kept staged).map (fun k => size k.bytes)).sum ≤ cap ∧ kept staged ≠ [] then
    some (kept staged)
  else none

omit [DecidableEq Art] [DecidableEq Bytes] [DecidableEq Ref] [DecidableEq Ck] [DecidableEq Tree] in
theorem fromStaged_encoded {o : Oracle Bytes Ref Ck Tree Blk} (size : Bytes → Nat) (cap : Nat)
    (staged : List (Staged o Art)) : SlotEncoded o (fromStaged size cap staged) := by
  intro ks hks k hk
  unfold fromStaged at hks
  split at hks
  · cases hks
    simp only [kept, List.mem_map, List.mem_filter] at hk
    obtain ⟨f, _, rfl⟩ := hk
    exact f.encoded
  · cases hks

omit [DecidableEq Art] [DecidableEq Bytes] [DecidableEq Ref] [DecidableEq Ck] [DecidableEq Tree] in
theorem fromStaged_bounded {o : Oracle Bytes Ref Ck Tree Blk} (size : Bytes → Nat) (cap : Nat)
    (staged : List (Staged o Art)) (ks : List (Carry Art Bytes))
    (h : fromStaged size cap staged = some ks) : (ks.map (fun k => size k.bytes)).sum ≤ cap := by
  unfold fromStaged at h
  split at h
  · rename_i hc; cases h; exact hc.1
  · cases h

/-- Each successful commit replaces the slot with its carry, or clears it. -/
def Slot.run {o : Oracle Bytes Ref Ck Tree Blk} (size : Bytes → Nat) (cap : Nat) :
    List (List (Staged o Art)) → Option (List (Carry Art Bytes)) → Option (List (Carry Art Bytes))
  | [], s => s
  | commit :: commits, _ => Slot.run size cap commits (fromStaged size cap commit)

omit [DecidableEq Art] [DecidableEq Bytes] [DecidableEq Ref] [DecidableEq Ck] [DecidableEq Tree] in
theorem slot_encoded {o : Oracle Bytes Ref Ck Tree Blk} (size : Bytes → Nat) (cap : Nat) :
    ∀ (commits : List (List (Staged o Art))) (s : Option (List (Carry Art Bytes))),
      SlotEncoded o s → SlotEncoded o (Slot.run size cap commits s)
  | [], _, hs => hs
  | c :: cs, _, _ => slot_encoded size cap cs _ (fromStaged_encoded size cap c)

theorem every_read_fresh (o : Oracle Bytes Ref Ck Tree Blk) (artOf : Ref → Art)
    (size : Bytes → Nat) (cap : Nat) (commits : List (List (Staged o Art)))
    (live : Bool) (r : Bytes) (t : Tree) (ref : Ref) :
    read o artOf (Slot.run size cap commits none) live r t ref = fresh o live r t ref :=
  read_eq_fresh o artOf _ (slot_encoded size cap commits none (fun _ h => by cases h)) live r t ref

/-! ## Cost -/

structure Cost where
  crc      : Nat
  projects : Nat
deriving DecidableEq, Repr

/-- Fresh: the first read validates (two frame passes, the checksum and a
projection); each later read reuses the memo and projects again. -/
def freshRun (n : Nat) : Cost := ⟨3, n⟩

/-- Carried: the first read pays the checksum and one projection; later
reads return the held block. -/
def carriedRun (_n : Nat) : Cost := ⟨1, 1⟩

theorem carried_saves (n : Nat) (hn : 1 ≤ n) :
    (carriedRun n).crc + 2 = (freshRun n).crc ∧
      (carriedRun n).projects + (n - 1) = (freshRun n).projects := by
  simp [carriedRun, freshRun]; omega

/-- A commit reads the root and tail leaf of both trees: twelve CRC32C passes
fresh against four carried, however many records it appends. -/
theorem commit_crc_saving (blocks reads : Nat) :
    blocks * (freshRun reads).crc = blocks * (carriedRun reads).crc + 2 * blocks := by
  simp [freshRun, carriedRun]; omega

end CarriedManifestAdmission
