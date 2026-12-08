/-
A WAL-first commit carries the inline page it staged into the next commit's
tail load, and that carried admission is observationally the fresh resident
validation it replaces.

Mirrors (worth-store/src/physical_runtime)
  integrity/resident_admission/carried_page.rs
                       `from_last_inline_page`          -> `lastInline`
                       `admit_exact`                    -> `admitExact`
  integrity/resident_admission/page.rs
                       `project_page` (fresh: SHA-256)  -> `fresh`
                       `project_inline_page`            -> `Oracle.project`
  record_serving/work_semantics/integrity_admission.rs
                       `admit_carried_inline_page`      -> `admitExact`
  record_serving/planning/published_tail_page.rs
                       `materialize_admitted_tail`      -> `tail`, `image`
  record_serving/publication/director/committed_staging.rs
                       `stage_wal_durable_data` capture -> `lastInline`
  record_serving/residency/carried_inline_page_slot.rs
                       `replace`, `take`                -> `Slot`

-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/integrity/resident_admission/carried_page.rs:38-57 sha256:f65a981eb3ee50aff7293a0200feafa12c4c52d58fc43ccbd9bf291141db4634
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/integrity/resident_admission/carried_page.rs:62-80 sha256:f1a26c0cccb1f5be312a723feba12c1662f856d54cb079333c2746eed5e47fde
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/integrity/resident_admission/page.rs:81-89 sha256:879b3c97eccf1a0e6ea7e6bc9b297e36d5712aa6ca195725d9c1e051710993ec
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/integrity/resident_admission/page.rs:141-187 sha256:aa38420ffede030d58fcb39076debad4cece4e19ea225ac2b7693731912d4d66
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/work_semantics/integrity_admission.rs:94-103 sha256:fd46e0b41a8a387ac0fab233ef1eadba874b980721c89230461169547705d604
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/planning/published_tail_page.rs:104-129 sha256:3d4248761ec07710ebf5083e9c6c8824057a44a73a4eb2483b0bbec25dbad4b3
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/planning/published_tail_page.rs:141-145 sha256:bfcc7ef7a32f1a523edae785e6b93edfa26a83381f3bddf9d82ab60108d77fa1
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_staging.rs:135-144 sha256:96a410a97b81ff9901570e8a5a285d5d80fcf5a478f7bb532ab4c6822e927a88
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/residency/carried_inline_page_slot.rs:15-21 sha256:163beb05120192fbdc164f8591792ea90eb9f8408931235e90be717216c0fb03

Model.

* Oracle. `valid r p c` is everything fresh resident admission checks on a
  resident frame `r` at page `p` and coordinate `c`: the durable checksum
  (its CRC32C passes), the inline-page structure `inspect_inline_page`
  decodes, page identity and source incarnation. `project` is the pure
  `project_inline_page`, which may still refuse; `sha` is SHA-256. Nothing
  is assumed about any of them: every theorem holds for every oracle.
* Proof carriage. A carry exists only from a WAL-bound data frame
  (`Bound`): data admission ran `inspect_inline_page` and the page-identity
  check on its bytes, the WAL stamp verified and resealed them (so their
  checksum holds), and the basis digest is SHA-256 of exactly the bound
  bytes. So a carried page is `Proved`: `valid` holds of its own bytes, page
  and coordinate, and its digest is their SHA-256 (`lastInline_proved`).
* Admission. A carry admits a resident frame only for a live incarnation
  and only when page, coordinate and every byte are equal; it then projects
  its own bytes with its own digest. Any other bytes (a flipped bit, a
  truncated or cold reload that differs), page generation, coordinate or a
  dead incarnation are refused (`refuses_*`) and the frame takes ordinary
  fresh admission.
* Equivalence. For every proved carry (or none), the tail load's admission
  equals fresh admission on every input (`tail_eq_fresh`): same projection
  when the frame is valid, refusal when it is not (`invalid_refused`). A
  stale carry, one another load took first, or one for a page since
  rewritten changes nothing (`stale_carry_harmless`); the slot only ever
  holds proved carries (`slot_proved`). The copied-forward image is the
  resident bytes (`image_exact`).
* Cost. A fresh tail admission pays `crcPasses` CRC32C passes and one
  SHA-256 over the page; a carried hit pays neither, and copies the page
  once at capture instead of once at load (`hit_cost`, `run_cost`,
  `copies_unchanged`). One tail page per commit, so the saving does not
  scale with records per commit (`cost_record_independent`).
-/

namespace CarriedTailAdmission

/-! ## Oracle and fresh admission (`project_page`) -/

structure Oracle (Bytes Page Coord Digest Proj : Type) where
  valid   : Bytes → Page → Coord → Bool
  sha     : Bytes → Digest
  project : Bytes → Page → Coord → Digest → Option Proj

variable {Bytes Page Coord Digest Proj : Type}
  [DecidableEq Bytes] [DecidableEq Page] [DecidableEq Coord]

/-- Fresh resident admission: validate (checksum, structure, identity, live
incarnation), then project the resident bytes with their computed SHA-256. -/
def fresh (o : Oracle Bytes Page Coord Digest Proj) (live : Bool)
    (r : Bytes) (p : Page) (c : Coord) : Option Proj :=
  if live = true ∧ o.valid r p c = true then o.project r p c (o.sha r) else none

/-! ## Carried pages (`CarriedInlinePageAdmission`) -/

structure Carry (Bytes Page Coord Digest : Type) where
  page   : Page
  coord  : Coord
  bytes  : Bytes
  digest : Digest

/-- What admission and the WAL stamp established for a carried page. -/
def Carry.Proved (o : Oracle Bytes Page Coord Digest Proj)
    (k : Carry Bytes Page Coord Digest) : Prop :=
  o.valid k.bytes k.page k.coord = true ∧ k.digest = o.sha k.bytes

/-- `admit_exact`: equality of page, coordinate and bytes, then a live
incarnation, then the carried page's own projection with its own digest. -/
def admitExact (o : Oracle Bytes Page Coord Digest Proj)
    (k : Carry Bytes Page Coord Digest) (live : Bool)
    (r : Bytes) (p : Page) (c : Coord) : Option Proj :=
  if k.page = p ∧ k.coord = c ∧ k.bytes = r ∧ live = true then
    o.project k.bytes p c k.digest
  else none

/-- `materialize_admitted_tail`: take the carry, admit exactly, else fall
back to fresh admission. -/
def tail (o : Oracle Bytes Page Coord Digest Proj)
    (slot : Option (Carry Bytes Page Coord Digest)) (live : Bool)
    (r : Bytes) (p : Page) (c : Coord) : Option Proj :=
  match slot.bind (fun k => admitExact o k live r p c) with
  | some x => some x
  | none   => fresh o live r p c

/-! ## Soundness and refusal -/

theorem admitExact_sound (o : Oracle Bytes Page Coord Digest Proj)
    (k : Carry Bytes Page Coord Digest) (hk : k.Proved o)
    {live : Bool} {r : Bytes} {p : Page} {c : Coord} {x : Proj}
    (h : admitExact o k live r p c = some x) : fresh o live r p c = some x := by
  unfold admitExact at h
  split at h
  · rename_i heq
    obtain ⟨hp, hc, hb, hl⟩ := heq
    obtain ⟨hv, hd⟩ := hk
    subst hp hc hb hl
    simp [fresh, hv, ← hd, h]
  · cases h

theorem refuses_other_bytes (o : Oracle Bytes Page Coord Digest Proj)
    (k : Carry Bytes Page Coord Digest) (live : Bool) (r : Bytes) (p : Page) (c : Coord)
    (h : k.bytes ≠ r) : admitExact o k live r p c = none := by
  simp [admitExact, h]

theorem refuses_other_page (o : Oracle Bytes Page Coord Digest Proj)
    (k : Carry Bytes Page Coord Digest) (live : Bool) (r : Bytes) (p : Page) (c : Coord)
    (h : k.page ≠ p) : admitExact o k live r p c = none := by
  simp [admitExact, h]

theorem refuses_other_coordinate (o : Oracle Bytes Page Coord Digest Proj)
    (k : Carry Bytes Page Coord Digest) (live : Bool) (r : Bytes) (p : Page) (c : Coord)
    (h : k.coord ≠ c) : admitExact o k live r p c = none := by
  simp [admitExact, h]

theorem refuses_dead_incarnation (o : Oracle Bytes Page Coord Digest Proj)
    (k : Carry Bytes Page Coord Digest) (r : Bytes) (p : Page) (c : Coord) :
    admitExact o k false r p c = none := by
  simp [admitExact]

/-- The copied-forward image is the resident frame's bytes. -/
theorem image_exact (o : Oracle Bytes Page Coord Digest Proj)
    (k : Carry Bytes Page Coord Digest) {live : Bool} {r : Bytes} {p : Page} {c : Coord}
    {x : Proj} (h : admitExact o k live r p c = some x) : k.bytes = r := by
  unfold admitExact at h
  split at h
  · rename_i heq
    exact heq.2.2.1
  · cases h

/-! ## Equivalence with fresh admission -/

theorem tail_eq_fresh (o : Oracle Bytes Page Coord Digest Proj)
    (slot : Option (Carry Bytes Page Coord Digest))
    (hslot : ∀ k, slot = some k → k.Proved o)
    (live : Bool) (r : Bytes) (p : Page) (c : Coord) :
    tail o slot live r p c = fresh o live r p c := by
  cases slot with
  | none => rfl
  | some k =>
    unfold tail
    cases h : admitExact o k live r p c with
    | none => simp [Option.bind, h]
    | some x =>
      simp only [Option.bind, h]
      exact (admitExact_sound o k (hslot k rfl) h).symm

/-- A frame fresh validation refuses (a damaged cold read) is refused. -/
theorem invalid_refused (o : Oracle Bytes Page Coord Digest Proj)
    (slot : Option (Carry Bytes Page Coord Digest))
    (hslot : ∀ k, slot = some k → k.Proved o)
    (live : Bool) (r : Bytes) (p : Page) (c : Coord) (hv : o.valid r p c = false) :
    tail o slot live r p c = none := by
  rw [tail_eq_fresh o slot hslot]
  simp [fresh, hv]

/-- Whichever proved carry the slot holds, however old, the load admits
exactly what fresh admission admits. -/
theorem stale_carry_harmless (o : Oracle Bytes Page Coord Digest Proj)
    (k k' : Carry Bytes Page Coord Digest) (hk : k.Proved o) (hk' : k'.Proved o)
    (live : Bool) (r : Bytes) (p : Page) (c : Coord) :
    tail o (some k) live r p c = tail o (some k') live r p c := by
  rw [tail_eq_fresh o (some k) (fun _ h => by cases h; exact hk),
      tail_eq_fresh o (some k') (fun _ h => by cases h; exact hk')]

/-! ## Construction from WAL-bound frames (`from_last_inline_page`) -/

omit [DecidableEq Bytes] [DecidableEq Page] [DecidableEq Coord]

inductive Subject (Page : Type) where
  | inlinePage (page : Page)
  | extentChunk
deriving DecidableEq

/-- A WAL-bound data frame: admitted, stamped, its digest that of its bytes. -/
structure Bound (o : Oracle Bytes Page Coord Digest Proj) where
  subject  : Subject Page
  coord    : Coord
  bytes    : Bytes
  digest   : Digest
  admitted : ∀ p, subject = .inlinePage p → o.valid bytes p coord = true
  stamped  : digest = o.sha bytes

def Bound.carry? {o : Oracle Bytes Page Coord Digest Proj} (f : Bound o) :
    Option (Carry Bytes Page Coord Digest) :=
  match f.subject with
  | .inlinePage p => some ⟨p, f.coord, f.bytes, f.digest⟩
  | .extentChunk  => none

/-- The last inline page of a member's frames. -/
def lastInline {o : Oracle Bytes Page Coord Digest Proj} :
    List (Bound o) → Option (Carry Bytes Page Coord Digest)
  | []      => none
  | f :: fs =>
    match lastInline fs with
    | some k => some k
    | none   => f.carry?

theorem carry?_proved {o : Oracle Bytes Page Coord Digest Proj} (f : Bound o)
    {k : Carry Bytes Page Coord Digest} (h : f.carry? = some k) : k.Proved o := by
  unfold Bound.carry? at h
  split at h
  · rename_i p hs
    cases h
    exact ⟨f.admitted p hs, f.stamped⟩
  · cases h

theorem lastInline_proved {o : Oracle Bytes Page Coord Digest Proj} :
    ∀ (fs : List (Bound o)) {k : Carry Bytes Page Coord Digest},
      lastInline fs = some k → k.Proved o
  | [], _, h => by cases h
  | f :: fs, k, h => by
    unfold lastInline at h
    split at h
    · rename_i k' hk'
      cases h
      exact lastInline_proved fs hk'
    · exact carry?_proved f h

/-- Extent-only members carry nothing. -/
theorem extents_carry_nothing {o : Oracle Bytes Page Coord Digest Proj} :
    ∀ (fs : List (Bound o)), (∀ f ∈ fs, f.subject = .extentChunk) → lastInline fs = none
  | [], _ => rfl
  | f :: fs, h => by
    have hf : f.carry? = none := by
      unfold Bound.carry?
      rw [h f (List.mem_cons_self ..)]
    have ht := extents_carry_nothing fs (fun g hg => h g (List.mem_cons_of_mem _ hg))
    simp [lastInline, ht, hf]

/-! ## The slot (`CarriedInlinePageSlot`) -/

/-- One commit's effect on the slot: a settled member replaces its carry
(or leaves the slot when it carried nothing); a tail load takes it. -/
inductive SlotStep (o : Oracle Bytes Page Coord Digest Proj) where
  | settle (frames : List (Bound o))
  | take

def SlotStep.apply {o : Oracle Bytes Page Coord Digest Proj} :
    SlotStep o → Option (Carry Bytes Page Coord Digest) → Option (Carry Bytes Page Coord Digest)
  | .settle fs, s => match lastInline fs with
    | some k => some k
    | none   => s
  | .take, _ => none

def Slot.run {o : Oracle Bytes Page Coord Digest Proj} :
    List (SlotStep o) → Option (Carry Bytes Page Coord Digest) →
      Option (Carry Bytes Page Coord Digest)
  | [], s => s
  | step :: steps, s => Slot.run steps (step.apply s)

theorem slot_proved {o : Oracle Bytes Page Coord Digest Proj} :
    ∀ (steps : List (SlotStep o)) (s : Option (Carry Bytes Page Coord Digest)),
      (∀ k, s = some k → k.Proved o) →
      ∀ k, Slot.run steps s = some k → k.Proved o
  | [], _, hs, k, h => hs k h
  | step :: steps, s, hs, k, h => by
    refine slot_proved steps (step.apply s) ?_ k h
    intro k' hk'
    cases step with
    | take => cases hk'
    | settle fs =>
      simp only [SlotStep.apply] at hk'
      cases hl : lastInline fs with
      | some k'' =>
        rw [hl] at hk'
        cases hk'
        exact lastInline_proved fs hl
      | none =>
        rw [hl] at hk'
        exact hs k' hk'

variable [DecidableEq Bytes] [DecidableEq Page] [DecidableEq Coord] in
/-- Every tail load after any history of commits and loads, starting from
an empty slot, admits exactly what fresh admission admits. -/
theorem every_load_fresh (o : Oracle Bytes Page Coord Digest Proj)
    (steps : List (SlotStep o)) (live : Bool) (r : Bytes) (p : Page) (c : Coord) :
    tail o (Slot.run steps none) live r p c = fresh o live r p c :=
  tail_eq_fresh o _ (slot_proved steps none (fun _ h => by cases h)) live r p c

/-! ## Cost -/

structure Cost where
  crc    : Nat
  sha    : Nat
  copies : Nat
deriving DecidableEq, Repr

instance : Add Cost := ⟨fun a b => ⟨a.crc + b.crc, a.sha + b.sha, a.copies + b.copies⟩⟩

/-- Fresh tail admission: the checksum passes, one SHA-256, one page copy
for the copied-forward image (`copy_resident_page`). -/
def freshCost (crcPasses : Nat) : Cost := ⟨crcPasses, 1, 1⟩

/-- A carried hit: no checksum, no SHA-256, the one page copy made at
capture (`from_last_inline_page`), none at load. -/
def hitCost : Cost := ⟨0, 0, 1⟩

def loadCost (crcPasses : Nat) (hit : Bool) : Cost :=
  if hit then hitCost else freshCost crcPasses

def runCost (crcPasses : Nat) : List Bool → Cost
  | []      => ⟨0, 0, 0⟩
  | h :: hs => loadCost crcPasses h + runCost crcPasses hs

theorem hit_cost (crcPasses : Nat) :
    loadCost crcPasses true = ⟨0, 0, 1⟩ ∧ loadCost crcPasses false = ⟨crcPasses, 1, 1⟩ :=
  ⟨rfl, rfl⟩

theorem run_cost (crcPasses n : Nat) :
    runCost crcPasses (List.replicate n true) = ⟨0, 0, n⟩ ∧
    runCost crcPasses (List.replicate n false) = ⟨crcPasses * n, n, n⟩ := by
  induction n with
  | zero => exact ⟨rfl, rfl⟩
  | succ n ih =>
    obtain ⟨h1, h2⟩ := ih
    refine ⟨?_, ?_⟩
    · simp only [List.replicate_succ, runCost, h1, loadCost, hitCost]
      show (⟨0 + 0, 0 + 0, 1 + n⟩ : Cost) = ⟨0, 0, n + 1⟩
      congr 1; omega
    · simp only [List.replicate_succ, runCost, h2, loadCost, freshCost]
      show (⟨crcPasses + crcPasses * n, 1 + n, 1 + n⟩ : Cost) = ⟨crcPasses * (n + 1), n + 1, n + 1⟩
      have hm : crcPasses * (n + 1) = crcPasses + crcPasses * n := by
        rw [Nat.mul_succ, Nat.add_comm]
      rw [hm, Nat.add_comm 1 n]

/-- Carrying never adds a page copy: a hit moves the one copy from load to
capture. -/
theorem copies_unchanged (crcPasses : Nat) (hit : Bool) :
    (loadCost crcPasses hit).copies = (freshCost crcPasses).copies := by
  cases hit <;> rfl

/-- The load's cost depends only on whether the carry hit, not on how many
records the commit appended. -/
theorem cost_record_independent (crcPasses records records' : Nat) (hit : Bool)
    (cost : Nat → Bool → Cost) (hcost : ∀ n h, cost n h = loadCost crcPasses h) :
    cost records hit = cost records' hit := by
  rw [hcost, hcost]

end CarriedTailAdmission
