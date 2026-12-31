/- Assumptions & Code-Path Map

System guarantees are visible_family_is_complete, parts_share_one_verdict,
manifestExact and staged_family_on_main. The vector exercises failure and success.

Modeled Rust paths
* FamilyManifest::seal and FamilyManifest::commitment
  (crates/worth-jobs/src/family/mod.rs) commit the sorted coordinates from
  JobBlobs::publish_family (crates/worth-jobs/src/family_custody.rs).
  The model uses the fixed-width preimage words, with a digest as one symbol.
  Omitting a key breaks injectivity.
* merge_coordinates, visible and rely (crates/worth-jobs/src/kernel/mod.rs)
  check exact sorted keys, attachment count and verified bytes. The early
  publication mutant drops the attachment gate. ReadPin::part projects standing
  only from the owner. The independent verdict mutant judges by the child.
* JobHost::admit_result (crates/worth-jobs/src/admit.rs) and quarantine
  (crates/worth-jobs/src/job_quarantine.rs) commit one draft on the branch
  selected by StagingQuarantine.landing. A governed Intakes::land
  (crates/worth-jobs/src/staging/land.rs) transfers that draft to the origin.

Assumptions and unmodeled Rust paths
* Input sizes, wire offsets and directory decoding are handled by
  crates/worth-jobs/src/family/pack.rs and the inline Verus kernel.
  SHA-256 collision resistance and fixed-width serialization are outside
  this model. Rust checks the real commitment and owner reads.
* Durability is one WAL transaction. The Rust suite exercises power failure
  and partial writes against real media. This model assumes an authorized
  merge transfers the committed image. It does not implement storage,
  authentication or conflict resolution.

Rust witnesses:
  crates/worth-jobs/tests/suite/output_families/manifest.rs::lean_family_vector_matches_atomic_publication_membership_and_shared_retirement
  courts/dst-court/tests/suite/job_admission_dst/output_families/recovery.rs::every_publication_cut_recovers_every_pack_or_none_and_collects_orphans
  crates/worth-jobs/tests/suite/output_families/publication.rs::staged_limits_apply_after_unpack_and_survive_landing
-/
import StagingQuarantine

namespace AnswerFamily

structure Entry where
  key : Nat
  digest : Nat
  bytes : Nat
  deriving DecidableEq

def words : List Entry → List Nat
  | [] => []
  | e :: rest => e.key :: e.digest :: e.bytes :: words rest

theorem manifestExact (a b : List Entry) : words a = words b ↔ a = b := by
  induction a generalizing b with
  | nil => cases b <;> simp [words]
  | cons e rest ih =>
    cases b with
    | nil => simp [words]
    | cons f tail =>
      cases e
      cases f
      simp [words, ih, and_assoc]

structure Image where
  manifest : List Nat
  parts : List Entry
  deriving DecidableEq

def publish (expected : List Nat) (directory attached : List Entry) (durable : Bool) : Option Image :=
  if durable ∧ expected ≠ [] ∧ expected.Pairwise (· < ·) ∧
     directory.map Entry.key = expected ∧ attached = directory then
    some ⟨words directory, attached⟩
  else none

theorem visible_family_is_complete (keys : List Nat) (dir rows : List Entry) (done : Bool) (i : Image)
    (seen : publish keys dir rows done = some i) :
    done = true ∧ i.parts.map Entry.key = keys ∧ keys.Pairwise (· < ·) ∧
    i.manifest = words i.parts ∧ i.parts = dir := by
  unfold publish at seen
  split at seen
  · rename_i h
    obtain ⟨d, _, sorted, exact, rfl⟩ := h
    cases seen
    exact ⟨d, exact, sorted, rfl, rfl⟩
  · contradiction

def standing (active : Bool) (_part : Entry) : Bool := active

theorem parts_share_one_verdict (active : Bool) (a b : Entry) :
    standing active a = active ∧ standing active b = active := by
  simp [standing]

open StagingQuarantine

def mainImage (intake : Nat) (merged : Bool) (draft : Option Image) : Option Image :=
  if landing true intake = main ∨ merged then draft else none

theorem staged_family_on_main (grants : List Grant) (agent intake : Nat)
    (checked : quarantined grants agent = true) (forked : intake ≠ main)
    (keys : List Nat) (dir rows : List Entry) (done merged : Bool) (i : Image)
    (seen : mainImage intake merged (publish keys dir rows done) = some i) :
    merged = true ∧ i.parts = dir ∧ i.manifest = words i.parts := by
  have away := (quarantined_job_cannot_touch_main grants agent intake checked forked).1
  cases merged
  · simp [mainImage, away] at seen
  · simp [mainImage] at seen
    obtain ⟨_, _, _, exact, complete⟩ := visible_family_is_complete _ _ _ _ _ seen
    exact ⟨rfl, complete, exact⟩

def reliance (active : Bool) (required verified : Nat) : Bool :=
  active && decide (0 < required ∧ verified = required)

theorem reliance_needs_every_blob (active : Bool) (required verified : Nat)
    (ok : reliance active required verified = true) :
    active = true ∧ 0 < required ∧ verified = required := by
  simpa [reliance] using ok

def left : Entry := ⟨1, 101, 8⟩
def right : Entry := ⟨2, 102, 8⟩
def pair := [left, right]
def bit (b : Bool) : UInt8 := if b then 1 else 0

def observations : List UInt8 := [
  bit (publish [1,2] pair [left] true).isSome,
  bit (publish [1,3] pair pair true).isSome,
  bit (publish [1,2] pair pair true).isSome,
  bit (decide (words pair ≠ words [left])),
  bit (decide (words pair ≠ words [left, {right with key := 3}])),
  bit (standing true left), bit (standing true right),
  bit (standing false left), bit (standing false right),
  bit (reliance true 2 2), bit (reliance true 2 1)]

def familyVector : Array UInt8 := #[0, 0, 1, 1, 1, 1, 1, 0, 0, 1, 0]

theorem family_vector : observations = familyVector.toList := by decide

end AnswerFamily
