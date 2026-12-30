/- Assumptions & Code-Path Map
System guarantee: group_range_eq_source relates a successful measured read
to exactly the live source rows, after any sequence of published actions.

Modeled Rust paths in crates/worth-relational/src and assumptions:
* crates/worth-relational/src/commit/seal.rs::seal,
  crates/worth-relational/src/commit/feed.rs::feed_indexes and
  crates/worth-relational/src/commit/stage.rs::stage_commit supply complete
  before/after images of touched identities. The old head partitions into old and
  kept. Both sides are unique by full entity id
  (crates/worth-relational/src/indexes/group.rs::ReductionSlot::update) and the new head
  fits u64. These are explicit inputs, including on replay of a WAL suffix.
  A missing image violates the partition. The stale-key and value-only
  mutants attack ReductionSlot::update after collection. Removing all old keys
  includes the overwrite implicit in a same-key Put. Untouched identities
  are disjoint. Filter and append denote PTree::edit_batch up to order.
* Root reuse abstracts equal output, memo writes and placement changes.
  Other authored fields, physical order and stamps are invisible here.
  Whole snapshot selection selects an already reachable head.
* crates/worth-relational/src/indexes/wire.rs::SlotWire::Reduction,
  crates/worth-relational/src/pages/codec.rs::{put_tree,take_tree},
  crates/worth-relational/src/schema/reduction.rs::{unwire,validate_length}
  and
  crates/worth-relational/src/indexes/mod.rs::IndexSet::check_slots. One slot after
  arity and kind checking. Nat names the digest (including position and unit),
  assumed collision free. The binding mutant accepts a different digest. Only empty
  trees omit the link. Authenticated links restore exactly the saved entries and
  shape. Envelope checks alone cannot detect substitutions within the permitted sum
  range.
* GroupTree states the tree and scalar assumptions. GroupVectors exercises
  build, feed, reuse, replay and retained pins against production.
Unmodeled Rust paths: physical row collection and sorting, raw byte framing,
digest construction, other slot kinds, media authentication, atomic root
selection and resolution of field winners. GroupPin treats authorization.

Rust witnesses:
  crates/worth-home/tests/suite/formal_vectors/groups.rs::cold_group_replay_replaces_the_old_bucket_and_price_once
-/
import GroupTree

namespace GroupSum

def valid (rs : List Row) : Prop :=
  (rs.map Row.memberId).Nodup ∧ rs.length < 2^64

def survives (old : List Entry) (e : Entry) : Bool :=
  decide (e.1 ∉ old.map Prod.fst)

def update (xs old fresh : List Entry) : List Entry :=
  if old = fresh then xs else xs.filter (survives old) ++ fresh

theorem cancellation (old kept : List Row)
    (apart : ∀ a ∈ old, ∀ b ∈ kept, a.memberId ≠ b.memberId) :
    ((old ++ kept).map project).filter (survives (old.map project)) = kept.map project := by
  rw [List.map_append, List.filter_append]
  have removed : (old.map project).filter (survives (old.map project)) = [] := by
    apply List.filter_eq_nil_iff.mpr
    intro e he
    have mem : e.1 ∈ (old.map project).map Prod.fst := List.mem_map.mpr ⟨e, he, rfl⟩
    simp only [survives, decide_eq_true_eq]
    exact fun absent => absent mem
  rw [removed, List.nil_append]
  apply List.filter_eq_self.mpr
  intro e he
  obtain ⟨b, hb, rfl⟩ := List.mem_map.mp he
  unfold survives
  rw [decide_eq_true_eq]
  intro mem
  obtain ⟨v, hv, same⟩ := List.mem_map.mp mem
  obtain ⟨a, ha, rfl⟩ := List.mem_map.mp hv
  exact apart a ha b hb (congrArg (fun k : Key => k.2.2) same)

theorem batch_replacement (xs : List Entry) (old kept fresh : List Row)
    (before : xs.Perm ((old ++ kept).map project))
    (unique : ((old ++ kept).map Row.memberId).Nodup) :
    (update xs (old.map project) (fresh.map project)).Perm ((fresh ++ kept).map project) := by
  rw [List.map_append] at unique
  have apart := (List.nodup_append.mp unique).2.2
  unfold update
  split
  next eq => rw [List.map_append, ← eq, ← List.map_append]; exact before
  next =>
    have cancel := before.filter (survives (old.map project))
    rw [cancellation old kept (fun a ha b hb =>
      apart _ (List.mem_map.mpr ⟨a, ha, rfl⟩) _ (List.mem_map.mpr ⟨b, hb, rfl⟩))] at cancel
    rw [List.map_append]
    exact (cancel.append_right _).trans List.perm_append_comm

structure Head where
  rows : List Row
  entries : List Entry
  shape : Shape
  cache : Option Measure

def pack (rs : List Row) (xs : List Entry) (s : Shape) : Head :=
  ⟨rs, xs, s, fold (fun _ => true) s xs⟩

def build (rs : List Row) (s : Shape) : Head := pack rs (rs.map project) s

def feed (h : Head) (old kept fresh : List Row) (s : Shape) : Head :=
  pack (fresh ++ kept) (update h.entries (old.map project) (fresh.map project)) s

def reuse (h : Head) (scope memo : Row → Nat) : Head :=
  { h with rows := h.rows.map fun r => { r with scope := scope r, memo := memo r } }

structure ValidHead (h : Head) : Prop where
  live : valid h.rows
  contents : h.entries.Perm (h.rows.map project)
  cached : h.cache = some (exactSum h.entries)

theorem packed_valid (rs : List Row) (xs : List Entry) (s : Shape)
    (live : valid rs) (contents : xs.Perm (rs.map project)) : ValidHead (pack rs xs s) := by
  refine ⟨live, contents, ?_⟩
  have bound : xs.length < 2^64 := by rw [contents.length_eq, List.length_map]; exact live.2
  simp [pack, fold_exact _ _ _ bound, (List.filter_eq_self (p := fun _ : Entry => true) (l := xs)).mpr (by simp)]

theorem feed_valid (h : Head) (old kept fresh : List Row) (s : Shape)
    (prior : ValidHead h) (partition : h.rows.Perm (old ++ kept))
    (live : valid (fresh ++ kept)) : ValidHead (feed h old kept fresh s) := by
  apply packed_valid _ _ _ live
  exact batch_replacement _ _ _ _ (prior.contents.trans (partition.map project))
    ((partition.map Row.memberId).nodup_iff.mp prior.live.1)

theorem reuse_valid (h : Head) (scope memo : Row → Nat) (prior : ValidHead h) :
    ValidHead (reuse h scope memo) := by
  refine ⟨?_, ?_, prior.cached⟩
  · simpa [valid, reuse, List.map_map, Function.comp_def] using prior.live
  · simp only [reuse, List.map_map]
    exact prior.contents

-- Outer Option is failure. The inner Option is the root tag on the wire.
abbrev Root := Option (Nat × Measure)

def wire (h : Head) : Option Root :=
  if h.entries.isEmpty then some none
  else h.cache.map fun m => some (h.entries.length, m)

def decode (expected stored : Nat) (root : Root) : Option Measure :=
  if stored = expected then
    match root with
    | none => some (0, 0)
    | some (len, m) =>
      if 0 < m.1 ∧ m.1 = len ∧ fits m ∧ envelope m then some m else none
  else none

theorem decode_nonempty (expected stored len : Nat) (m : Measure) :
    decode expected stored (some (len, m)) = some m ↔
    stored = expected ∧ 0 < m.1 ∧ m.1 = len ∧ fits m ∧ envelope m := by
  simp [decode]

theorem foreign_slot (expected stored : Nat) (root : Root) (wrong : stored ≠ expected) :
    decode expected stored root = none := by simp [decode, wrong]

def reopen (expected stored : Nat) (h : Head) : Option Head :=
  ((wire h).bind (decode expected stored)).map fun m => { h with cache := some m }

theorem wire_round_trip (d : Nat) (h : Head) (ok : ValidHead h) :
    reopen d d h = some h := by
  have bound : h.entries.length < 2^64 := by
    rw [ok.contents.length_eq, List.length_map]; exact ok.live.2
  have cache := ok.cached
  have read : (wire h).bind (decode d d) = h.cache := by
    rw [wire, cache]
    split
    next emp =>
      rw [List.isEmpty_iff.mp emp]
      simp [decode, exactSum]
    next nonempty =>
      apply (decode_nonempty d d _ _).mpr
      exact ⟨rfl, List.length_pos_iff.mpr (by simpa using nonempty), rfl,
        fits_of_length _ bound, signed_envelope _⟩
  unfold reopen
  rw [read, cache, Option.map_some]
  simp [← cache]

inductive Reachable : Head → Prop where
  | first (rs s) (ok : valid rs) : Reachable (build rs s)
  | incremental {h} (prior : Reachable h) (old kept fresh s)
      (partition : h.rows.Perm (old ++ kept)) (ok : valid (fresh ++ kept)) :
      Reachable (feed h old kept fresh s)
  | shared {h} (prior : Reachable h) (scope memo) : Reachable (reuse h scope memo)
  | replay {h next} (prior : Reachable h) (d : Nat) (loaded : reopen d d h = some next) :
      Reachable next

theorem reachable_valid (h : Head) (history : Reachable h) : ValidHead h := by
  induction history with
  | first rs s ok => exact packed_valid _ _ _ ok (.refl _)
  | incremental _ old kept fresh s part ok ih => exact feed_valid _ old kept fresh s ih part ok
  | shared _ scope memo ih => exact reuse_valid _ scope memo ih
  | replay _ d loaded ih =>
    rw [wire_round_trip d _ ih, Option.some.injEq] at loaded
    exact loaded ▸ ih

def range (h : Head) (o : Id) (b : Int) : Option Measure :=
  if h.entries.all (inside o b) then h.cache else fold (inside o b) h.shape h.entries

theorem group_range_eq_source (h : Head) (history : Reachable h) (o : Id) (b : Int) :
    range h o b = some (source h.rows o b) := by
  have ok := reachable_valid h history
  have bound : h.entries.length < 2^64 := by
    rw [ok.contents.length_eq, List.length_map]; exact ok.live.2
  have query : range h o b = fold (inside o b) h.shape h.entries := by
    unfold range
    split
    next all =>
      rw [ok.cached, fold_exact _ _ _ bound, List.filter_eq_self.mpr (List.all_eq_true.mp all)]
    next => rfl
  rw [query, shape_independent _ _ .page _ _ ok.contents bound,
      fold_exact _ _ _ (by simpa using ok.live.2), single_projection]

end GroupSum
