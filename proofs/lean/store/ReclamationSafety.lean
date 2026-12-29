/-
Why `worth_store::BlobStore::reclaim_within_budget` never deletes a byte
anything still needs.

One pass walks the stored objects, then the stored chunks. An object is
deleted only when the caller's live set does not name it, it is not young
(committed since the last checkpoint, so no live set can cover it yet) and
the pass budget admits it; every object it keeps, for whatever reason, keeps
its chunks. A chunk is deleted only when no kept object names it, no staging
lease holds it, and the budget admits it. Each decision is the verified
kernel verdict (`plan_reclaim_intent`) followed by the verified budget check
(`budget_admits`); this model states them over chunk and blob identities.

Conformance: `scenarioVector` encodes stores, live sets and budgets with the
counts `worth_store` must report. The worth-store suite
(`crates/worth-store/tests/suite/formal_vectors.rs`) builds each store through the
public API and compares, and `scenario_vector_conforms` proves this model reports
the same counts.
-/

/- Assumptions & Code-Path Map
System guarantee: one collection pass never deletes a live or young object,
a chunk a kept object names, or a chunk a lease holds, and stays within its
budget (`live_objects_survive`, `deleted_objects_were_unreachable`,
`chunks_of_kept_objects_survive`, `leased_chunks_survive`,
`pass_stays_within_budget`).

Assumptions:
  A1 Each deletion is the kernel verdict then the budget check:
     `plan_reclaim_intent` and `budget_admits`
     (crates/worth-store/src/kernel/reclamation.rs) as called by
     `BlobStore::reclaim_within_budget` (crates/worth-store/src/blob/gc.rs).
  A2 Young blobs are those committed since the last checkpoint:
     `BlobWriter::commit` (crates/worth-store/src/blob/writer.rs) and
     `Store::checkpoint` (crates/worth-store/src/checkpoint.rs).
  A3 The caller's live set names every blob it still needs. Proved of the
  set a home traces: `the_live_set_covers_every_version`
  (proofs/lean/store/BlobLiveSet.lean).
  Reachability: `scenarioVector` includes passes that delete and passes
  stopped by the budget; across crashes and leases the Quint model
  proofs/quint/store/BlobStagingGc.qnt witnesses a sweep a lease survives.

Modeled Rust paths: crates/worth-store/src/blob/gc.rs
  (reclaim_within_budget), crates/worth-store/src/kernel/reclamation.rs.

Unmodeled Rust paths: staging, abort, resume and crashes (BlobStagingGc.qnt),
  scrubbing (crates/worth-store/src/blob/scrub.rs), media errors mid-pass.

Rust witnesses:
  crates/worth-store/tests/suite/formal_vectors.rs::blob_collection_matches_the_reclamation_safety_scenarios
-/

namespace ReclamationSafety

structure Blob where
  id : Nat
  chunks : List Nat
  young : Bool
  deriving DecidableEq

structure Scene where
  /-- Stored objects, in the order the pass visits them. -/
  blobs : List Blob
  /-- Stored chunks, in the order the pass visits them. -/
  chunks : List Nat
  /-- The chunks each open or resumable staging lease holds. -/
  leases : List (List Nat)
  live : List Nat
  maxArtifacts : Nat

inductive Verdict where
  | reclaim
  | reachable
  | uncovered
  | obligated
  deriving DecidableEq

/-- `plan_reclaim_intent` on one candidate. -/
def verdict (reached covered owed : Bool) : Verdict :=
  if reached then .reachable else if !covered then .uncovered else if owed then .obligated else .reclaim

/-- How many artifacts the pass deleted, and whether it left admitted ones. -/
structure Pass where
  spent : Nat
  more : Bool

/-- `budget_admits` on the artifact budget. -/
def admits (limit : Nat) (pass : Pass) : Bool := decide (pass.spent + 1 ≤ limit)

structure Objects where
  removed : List Blob
  /-- The chunks every kept object names. -/
  kept : List Nat
  pass : Pass

/-- The object half. -/
def objectsPass (live : List Nat) (limit : Nat) : List Blob → Pass → Objects
  | [], pass => ⟨[], [], pass⟩
  | blob :: rest, pass =>
    if verdict (live.contains blob.id) (!blob.young) false = .reclaim then
      if admits limit pass then
        let out := objectsPass live limit rest ⟨pass.spent + 1, pass.more⟩
        { out with removed := blob :: out.removed }
      else
        let out := objectsPass live limit rest ⟨pass.spent, true⟩
        { out with kept := blob.chunks ++ out.kept }
    else
      let out := objectsPass live limit rest pass
      { out with kept := blob.chunks ++ out.kept }

structure Chunks where
  removed : List Nat
  pass : Pass

/-- The chunk half. -/
def chunksPass (kept owed : List Nat) (limit : Nat) : List Nat → Pass → Chunks
  | [], pass => ⟨[], pass⟩
  | chunk :: rest, pass =>
    if verdict (kept.contains chunk) true (owed.contains chunk) = .reclaim then
      if admits limit pass then
        let out := chunksPass kept owed limit rest ⟨pass.spent + 1, pass.more⟩
        { out with removed := chunk :: out.removed }
      else chunksPass kept owed limit rest ⟨pass.spent, true⟩
    else chunksPass kept owed limit rest pass

structure Report where
  objects : List Nat
  chunks : List Nat
  more : Bool
  deriving DecidableEq

def collect (scene : Scene) : Report :=
  let objects := objectsPass scene.live scene.maxArtifacts scene.blobs ⟨0, false⟩
  let chunks := chunksPass objects.kept scene.leases.flatten scene.maxArtifacts scene.chunks objects.pass
  ⟨objects.removed.map Blob.id, chunks.removed, chunks.pass.more⟩

/-! The object half deletes only unreachable, covered objects, and every
object it keeps keeps its chunks. -/

theorem objectsPass_removes_unreachable (live : List Nat) (limit : Nat) :
    ∀ (blobs : List Blob) (pass : Pass), ∀ b ∈ (objectsPass live limit blobs pass).removed,
      b ∈ blobs ∧ b.id ∉ live ∧ b.young = false := by
  intro blobs
  induction blobs with
  | nil => intro pass b mem; simp [objectsPass] at mem
  | cons blob rest ih =>
    intro pass b mem
    simp only [objectsPass] at mem
    split at mem
    · rename_i reclaimed
      split at mem
      · simp only [List.mem_cons] at mem
        rcases mem with rfl | mem
        · simp only [verdict] at reclaimed
          split at reclaimed <;> simp_all
        · exact ⟨List.mem_cons_of_mem _ (ih _ b mem).1, (ih _ b mem).2⟩
      · exact ⟨List.mem_cons_of_mem _ (ih _ b mem).1, (ih _ b mem).2⟩
    · exact ⟨List.mem_cons_of_mem _ (ih _ b mem).1, (ih _ b mem).2⟩

theorem objectsPass_keeps_chunks (live : List Nat) (limit : Nat) :
    ∀ (blobs : List Blob) (pass : Pass), ∀ b ∈ blobs, b ∉ (objectsPass live limit blobs pass).removed →
      ∀ c ∈ b.chunks, c ∈ (objectsPass live limit blobs pass).kept := by
  intro blobs
  induction blobs with
  | nil => intro pass b mem; simp at mem
  | cons blob rest ih =>
    intro pass b mem kept c chunk
    simp only [List.mem_cons] at mem
    simp only [objectsPass] at kept ⊢
    split at kept <;> rename_i reclaimed <;> simp only [reclaimed, ite_true, ite_false] at ⊢
    · split at kept <;> rename_i room <;> simp only [room, ite_true, ite_false, Bool.false_eq_true] at ⊢
      · simp only [List.mem_cons, not_or] at kept
        rcases mem with rfl | mem
        · exact absurd rfl kept.1
        · exact ih _ b mem kept.2 c chunk
      · simp only [List.mem_append]
        rcases mem with rfl | mem
        · exact Or.inl chunk
        · exact Or.inr (ih _ b mem kept c chunk)
    · simp only [List.mem_append]
      rcases mem with rfl | mem
      · exact Or.inl chunk
      · exact Or.inr (ih _ b mem kept c chunk)

/-! The chunk half deletes only chunks nothing kept names and no lease holds. -/

theorem chunksPass_removes_unowned (kept owed : List Nat) (limit : Nat) :
    ∀ (chunks : List Nat) (pass : Pass), ∀ c ∈ (chunksPass kept owed limit chunks pass).removed,
      c ∈ chunks ∧ c ∉ kept ∧ c ∉ owed := by
  intro chunks
  induction chunks with
  | nil => intro pass c mem; simp [chunksPass] at mem
  | cons chunk rest ih =>
    intro pass c mem
    simp only [chunksPass] at mem
    split at mem
    · rename_i reclaimed
      split at mem
      · simp only [List.mem_cons] at mem
        rcases mem with rfl | mem
        · simp only [verdict] at reclaimed
          split at reclaimed <;> simp_all
        · exact ⟨List.mem_cons_of_mem _ (ih _ c mem).1, (ih _ c mem).2⟩
      · exact ⟨List.mem_cons_of_mem _ (ih _ c mem).1, (ih _ c mem).2⟩
    · exact ⟨List.mem_cons_of_mem _ (ih _ c mem).1, (ih _ c mem).2⟩

/-! Budget: the pass deletes at most `maxArtifacts` artifacts. -/

theorem objectsPass_spends (live : List Nat) (limit : Nat) :
    ∀ (blobs : List Blob) (pass : Pass), pass.spent ≤ limit →
      (objectsPass live limit blobs pass).pass.spent =
          pass.spent + (objectsPass live limit blobs pass).removed.length ∧
        (objectsPass live limit blobs pass).pass.spent ≤ limit := by
  intro blobs
  induction blobs with
  | nil => intro pass within; simp [objectsPass, within]
  | cons blob rest ih =>
    intro pass within
    simp only [objectsPass]
    split
    · split
      · rename_i room
        simp only [admits, decide_eq_true_eq] at room
        have := ih ⟨pass.spent + 1, pass.more⟩ room
        simp only [List.length_cons] at this ⊢
        omega
      · exact ih ⟨pass.spent, true⟩ within
    · exact ih pass within

theorem chunksPass_spends (kept owed : List Nat) (limit : Nat) :
    ∀ (chunks : List Nat) (pass : Pass), pass.spent ≤ limit →
      (chunksPass kept owed limit chunks pass).pass.spent =
          pass.spent + (chunksPass kept owed limit chunks pass).removed.length ∧
        (chunksPass kept owed limit chunks pass).pass.spent ≤ limit := by
  intro chunks
  induction chunks with
  | nil => intro pass within; simp [chunksPass, within]
  | cons chunk rest ih =>
    intro pass within
    simp only [chunksPass]
    split
    · split
      · rename_i room
        simp only [admits, decide_eq_true_eq] at room
        have := ih ⟨pass.spent + 1, pass.more⟩ room
        simp only [List.length_cons] at this ⊢
        omega
      · exact ih ⟨pass.spent, true⟩ within
    · exact ih pass within

/-! The guarantees of one collection pass, on domain inputs. -/

/-- An object the caller still references is never deleted. -/
theorem live_objects_survive (scene : Scene) (b : Blob) (referenced : b.id ∈ scene.live) :
    b.id ∉ (collect scene).objects := by
  simp only [collect, List.mem_map, not_exists, not_and]
  intro removed mem same
  have := (objectsPass_removes_unreachable _ _ _ _ removed mem).2.1
  rw [same] at this
  exact this referenced

/-- Every deleted object was stored, unreferenced and older than the last
checkpoint. -/
theorem deleted_objects_were_unreachable (scene : Scene) :
    ∀ id ∈ (collect scene).objects, ∃ b ∈ scene.blobs, b.id = id ∧ id ∉ scene.live ∧ b.young = false := by
  simp only [collect, List.mem_map]
  rintro id ⟨b, mem, rfl⟩
  obtain ⟨stored, unreferenced, old⟩ := objectsPass_removes_unreachable _ _ _ _ b mem
  exact ⟨b, stored, rfl, unreferenced, old⟩

/-- A chunk of an object the pass kept is never deleted, even when another
deleted object shared it. -/
theorem chunks_of_kept_objects_survive (scene : Scene) (b : Blob) (stored : b ∈ scene.blobs)
    (kept : b.id ∉ (collect scene).objects) : ∀ c ∈ b.chunks, c ∉ (collect scene).chunks := by
  intro c named deleted
  have notRemoved : b ∉ (objectsPass scene.live scene.maxArtifacts scene.blobs ⟨0, false⟩).removed :=
    fun removed => kept (List.mem_map_of_mem removed)
  have keeps := objectsPass_keeps_chunks _ _ _ _ b stored notRemoved c named
  exact (chunksPass_removes_unowned _ _ _ _ _ c deleted).2.1 keeps

/-- A chunk a staging lease holds is never deleted. -/
theorem leased_chunks_survive (scene : Scene) (lease : List Nat) (staged : lease ∈ scene.leases)
    (c : Nat) (held : c ∈ lease) : c ∉ (collect scene).chunks := fun deleted =>
  (chunksPass_removes_unowned _ _ _ _ _ c deleted).2.2 (List.mem_flatten.mpr ⟨lease, staged, held⟩)

/-- One pass deletes at most its artifact budget. -/
theorem pass_stays_within_budget (scene : Scene) :
    (collect scene).objects.length + (collect scene).chunks.length ≤ scene.maxArtifacts := by
  have objects := objectsPass_spends scene.live scene.maxArtifacts scene.blobs ⟨0, false⟩ (Nat.zero_le _)
  have chunks := chunksPass_spends (objectsPass scene.live scene.maxArtifacts scene.blobs ⟨0, false⟩).kept
    scene.leases.flatten scene.maxArtifacts scene.chunks _ objects.2
  simp only [collect, List.length_map]
  omega

/-! Progress: a pass with room for every stored artifact deletes all it may. -/

theorem verdict_reclaims {reached covered owed : Bool} :
    verdict reached covered owed = .reclaim ↔ reached = false ∧ covered = true ∧ owed = false := by
  cases reached <;> cases covered <;> cases owed <;> decide

theorem objectsPass_removes_all (live : List Nat) (limit : Nat) :
    ∀ (blobs : List Blob) (pass : Pass), pass.spent + blobs.length ≤ limit →
      ∀ b ∈ blobs, b.id ∉ live → b.young = false →
        b ∈ (objectsPass live limit blobs pass).removed := by
  intro blobs
  induction blobs with
  | nil => intro pass _ b mem; simp at mem
  | cons blob rest ih =>
    intro pass room b mem dead old
    simp only [List.length_cons] at room
    simp only [objectsPass]
    split
    · split
      · simp only [List.mem_cons]
        rcases List.mem_cons.mp mem with rfl | mem
        · exact .inl rfl
        · exact .inr (ih ⟨pass.spent + 1, pass.more⟩ (by simp only; omega) b mem dead old)
      · rename_i full
        simp only [admits, decide_eq_true_eq] at full
        omega
    · rename_i kept
      rcases List.mem_cons.mp mem with rfl | mem
      · exact absurd (verdict_reclaims.mpr ⟨by simpa using dead, by simp [old], rfl⟩) kept
      · exact ih pass (by omega) b mem dead old

/-- With that room, every chunk the object half keeps is named by an object
it had to keep: a referenced one, or one too young to judge. -/
theorem objectsPass_keeps_only_held (live : List Nat) (limit : Nat) :
    ∀ (blobs : List Blob) (pass : Pass), pass.spent + blobs.length ≤ limit →
      ∀ c ∈ (objectsPass live limit blobs pass).kept,
        ∃ b ∈ blobs, c ∈ b.chunks ∧ (b.id ∈ live ∨ b.young = true) := by
  intro blobs
  induction blobs with
  | nil => intro pass _ c mem; simp [objectsPass] at mem
  | cons blob rest ih =>
    intro pass room c mem
    simp only [List.length_cons] at room
    simp only [objectsPass] at mem
    split at mem
    · split at mem
      · obtain ⟨b, stored, named, held⟩ := ih ⟨pass.spent + 1, pass.more⟩ (by simp only; omega) c mem
        exact ⟨b, List.mem_cons_of_mem _ stored, named, held⟩
      · rename_i full
        simp only [admits, decide_eq_true_eq] at full
        omega
    · rename_i kept
      simp only [List.mem_append] at mem
      rcases mem with named | mem
      · refine ⟨blob, List.mem_cons_self, named, ?_⟩
        cases reached : live.contains blob.id with
        | true => exact .inl (by simpa using reached)
        | false =>
          cases young : blob.young with
          | true => exact .inr rfl
          | false => exact absurd (verdict_reclaims.mpr ⟨reached, by simp [young], rfl⟩) kept
      · obtain ⟨b, stored, named, held⟩ := ih pass (by omega) c mem
        exact ⟨b, List.mem_cons_of_mem _ stored, named, held⟩

theorem objectsPass_removes_at_most (live : List Nat) (limit : Nat) :
    ∀ (blobs : List Blob) (pass : Pass),
      (objectsPass live limit blobs pass).removed.length ≤ blobs.length := by
  intro blobs
  induction blobs with
  | nil => intro pass; simp [objectsPass]
  | cons blob rest ih =>
    intro pass
    simp only [objectsPass]
    split
    · split
      · have := ih ⟨pass.spent + 1, pass.more⟩
        simp only [List.length_cons]
        omega
      · have := ih ⟨pass.spent, true⟩
        simp only [List.length_cons]
        omega
    · have := ih pass
      simp only [List.length_cons]
      omega

theorem chunksPass_removes_all (kept owed : List Nat) (limit : Nat) :
    ∀ (chunks : List Nat) (pass : Pass), pass.spent + chunks.length ≤ limit →
      ∀ c ∈ chunks, c ∉ kept → c ∉ owed → c ∈ (chunksPass kept owed limit chunks pass).removed := by
  intro chunks
  induction chunks with
  | nil => intro pass _ c mem; simp at mem
  | cons chunk rest ih =>
    intro pass room c mem unnamed free
    simp only [List.length_cons] at room
    simp only [chunksPass]
    split
    · split
      · simp only [List.mem_cons]
        rcases List.mem_cons.mp mem with rfl | mem
        · exact .inl rfl
        · exact .inr (ih ⟨pass.spent + 1, pass.more⟩ (by simp only; omega) c mem unnamed free)
      · rename_i full
        simp only [admits, decide_eq_true_eq] at full
        omega
    · rename_i held
      rcases List.mem_cons.mp mem with rfl | mem
      · exact absurd
          (verdict_reclaims.mpr ⟨by simpa using unnamed, rfl, by simpa using free⟩) held
      · exact ih pass (by omega) c mem unnamed free

/-- A pass with room for every stored artifact deletes every object nothing
references that the last checkpoint covers. -/
theorem unreferenced_objects_go_within_budget (scene : Scene)
    (room : scene.blobs.length + scene.chunks.length ≤ scene.maxArtifacts)
    (b : Blob) (stored : b ∈ scene.blobs) (dead : b.id ∉ scene.live) (old : b.young = false) :
    b.id ∈ (collect scene).objects := by
  simp only [collect]
  exact List.mem_map_of_mem
    (objectsPass_removes_all _ _ _ _ (by simp only [Nat.zero_add]; omega) b stored dead old)

/-- And every stored chunk that no kept object names and no lease holds. -/
theorem unowned_chunks_go_within_budget (scene : Scene)
    (room : scene.blobs.length + scene.chunks.length ≤ scene.maxArtifacts)
    (c : Nat) (stored : c ∈ scene.chunks)
    (unshared : ∀ b ∈ scene.blobs, c ∈ b.chunks → b.id ∉ scene.live ∧ b.young = false)
    (free : ∀ lease ∈ scene.leases, c ∉ lease) : c ∈ (collect scene).chunks := by
  have fits : 0 + scene.blobs.length ≤ scene.maxArtifacts := by omega
  have spent := objectsPass_spends scene.live scene.maxArtifacts scene.blobs ⟨0, false⟩
    (Nat.zero_le _)
  have few := objectsPass_removes_at_most scene.live scene.maxArtifacts scene.blobs ⟨0, false⟩
  simp only [Nat.zero_add] at spent
  simp only [collect]
  refine chunksPass_removes_all _ _ _ _ _ (by omega) c stored ?_ ?_
  · intro kept
    obtain ⟨b, held, named, needed⟩ := objectsPass_keeps_only_held _ _ _ _ fits c kept
    obtain ⟨dead, old⟩ := unshared b held named
    rcases needed with live | young
    · exact dead live
    · simp [old] at young
  · intro owed
    obtain ⟨lease, staged, held⟩ := List.mem_flatten.mp owed
    exact free lease staged held

/-! Executable conformance scenarios. -/

/-- `count` blobs, each `live, young, chunk count, chunks…`; ids from `next`. -/
def decodeBlobs : Nat → Nat → List Nat → List (Blob × Bool) × List Nat
  | 0, _, flat => ([], flat)
  | count + 1, next, live :: young :: k :: flat =>
    let (rest, tail) := decodeBlobs count (next + 1) (flat.drop k)
    ((⟨next, flat.take k, young == 1⟩, live == 1) :: rest, tail)
  | _ + 1, _, _ => ([], [])

def decodeLeases : Nat → List Nat → List (List Nat) × List Nat
  | 0, flat => ([], flat)
  | count + 1, k :: flat =>
    let (rest, tail) := decodeLeases count (flat.drop k)
    (flat.take k :: rest, tail)
  | _ + 1, [] => ([], [])

/-- One scenario: blobs, leases, the artifact budget, then the expected
`objects removed, chunks removed, more remaining`. Chunks are stored once
each, as content addressing stores them. -/
def decodeScene (flat : List Nat) : Option (Scene × List Nat × List Nat) :=
  match flat with
  | count :: flat =>
    let (blobs, flat) := decodeBlobs count 1 flat
    match flat with
    | leaseCount :: flat =>
      let (leases, flat) := decodeLeases leaseCount flat
      match flat with
      | limit :: objects :: chunks :: more :: flat =>
        let stored := (blobs.map (·.1.chunks) ++ leases).flatten.eraseDups
        let live := (blobs.filter (·.2)).map (·.1.id)
        some (⟨blobs.map (·.1), stored, leases, live, limit⟩, [objects, chunks, more], flat)
      | _ => none
    | _ => none
  | _ => none

def checkScenes : Nat → List Nat → Bool
  | 0, flat => flat.isEmpty
  | fuel + 1, flat =>
    if flat.isEmpty then true else
    match decodeScene flat with
    | some (scene, expected, rest) =>
      let report := collect scene
      [report.objects.length, report.chunks.length, if report.more then 1 else 0] == expected &&
        checkScenes fuel rest
    | none => false

/-- Blobs `live, young, n, chunks…`; leases `n, chunks…`; budget; expected.
1. Unbounded: A live (1 2), B dead (2 3), C dead (4), D young (5), a lease
   on 6: B and C go; of their chunks only 3 and 4 (2 is A's).
2. One artifact: one dead object goes, nothing else, more remains.
3. Three artifacts: both dead objects and one of their two chunks.
4. A dead object whose only chunk a lease holds: the object goes, the chunk
   stays. -/
def scenarioVector : Array Nat :=
  #[4, 1, 0, 2, 1, 2, 0, 0, 2, 2, 3, 0, 0, 1, 4, 0, 1, 1, 5, 1, 1, 6, 1000, 2, 2, 0,
    4, 1, 0, 2, 1, 2, 0, 0, 2, 2, 3, 0, 0, 1, 4, 0, 1, 1, 5, 1, 1, 6, 1, 1, 0, 1,
    4, 1, 0, 2, 1, 2, 0, 0, 2, 2, 3, 0, 0, 1, 4, 0, 1, 1, 5, 1, 1, 6, 3, 2, 1, 1,
    1, 0, 0, 1, 7, 1, 1, 7, 1000, 1, 0, 0]

theorem scenario_vector_conforms :
    checkScenes scenarioVector.size scenarioVector.toList = true := by decide

end ReclamationSafety
