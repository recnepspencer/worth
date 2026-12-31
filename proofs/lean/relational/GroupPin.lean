/- Assumptions & Code-Path Map
System guarantee: admitted_pin returns the selected source total and every
included row is disclosed. deleted_edge_counterexample keeps the newer edge
but loses the older child's current right.

Modeled Rust paths and premises (crates/worth-relational/src):
* crates/worth-relational/src/constraints/disclosure.rs::check_entity and owner_of
  enforce classLaw on the selected head, including reference equality and
  placement. The edge state projects the incoming range of this owner incarnation
  and via, across ALL buckets. Keys are the same full child identities as in
  GroupTree.
* crates/worth-relational/src/view/mod.rs::ReadView::disclose_commit intersects
  selected and head rights.
  crates/worth-relational/src/schema/group.rs::install checks the open key prefix. This signed instance has open leaves. Class
  inheritance therefore needs an owner grant and the child's actual edge on each
  side. The two grant functions are inputs after owner lookup, including branch
  entry.
* crates/worth-relational/src/view/group.rs::ReadView::reduction has checked head
  origin, same branch, rewind generation, cluster and posture. Only on that forward
  line may we model intervening edge changes as CommitExactness.run. WF and fresh
  stamps are the premises of CommitExactness.summary_exact.
  crates/worth-relational/src/rows/space.rs::range_stamp compares count AND newest.
  The pin mutant skips this comparison.
Unmodeled Rust paths: deriving grants, clock persistence, branch movement
and races at release (GroupPin.qnt). The proof is per successful fence.
GroupVectors binds both outcomes to production reads.

Rust witnesses:
  crates/worth-home/tests/suite/formal_vectors/groups.rs::retained_group_reads_need_the_older_edge_and_current_scope
-/
import CommitExactness
import GroupSum

namespace GroupSum

abbrev Edges := CommitExactness.State
abbrev Changes := List CommitExactness.Op

def stamp (s : Edges) := CommitExactness.summary s 0 (2^128)

def edge (s : Edges) (id : Id) : Prop :=
  id.val ∈ (CommitExactness.slice s 0 (2^128)).map CommitExactness.Row.key

instance (s : Edges) (id : Id) : Decidable (edge s id) := by unfold edge; infer_instance

structure Access where
  selected : Nat
  current : Nat
  wasVisible : Nat → Bool
  nowVisible : Nat → Bool

def owners (a : Access) : Bool :=
  a.wasVisible a.selected && a.nowVisible a.current && a.selected == a.current

def classLaw (h : Head) (o : Id) (a : Access) (s : Edges) : Prop :=
  ∀ r ∈ h.rows, r.owner = o → r.scope = a.selected ∧ edge s r.memberId

def disclosed (a : Access) (old now : Edges) (r : Row) : Prop :=
  a.wasVisible r.scope = true ∧ edge old r.memberId ∧
  a.nowVisible r.scope = true ∧ edge now r.memberId

def admitted (a : Access) (old now : Edges) : Bool :=
  owners a && stamp old == stamp now

theorem class_disclosure (h : Head) (o : Id) (a : Access) (old now : Edges)
    (laws : classLaw h o a old) (visible : owners a = true)
    (r : Row) (live : r ∈ h.rows) (owner : r.owner = o)
    (currentEdge : edge now r.memberId) : disclosed a old now r := by
  obtain ⟨scope, previous⟩ := laws r live owner
  simp only [owners, Bool.and_eq_true, beq_iff_eq] at visible
  exact ⟨scope.symm ▸ visible.1.1, previous, by rw [scope, visible.2]; exact visible.1.2, currentEdge⟩

theorem current_edge (s : Edges) (ops : Changes) (wf : CommitExactness.WF s)
    (same : stamp s = stamp (CommitExactness.run s ops)) (id : Id) (old : edge s id) :
    edge (CommitExactness.run s ops) id := by
  obtain ⟨r, member, key⟩ := List.mem_map.mp old
  have exactEdges := CommitExactness.summary_exact wf ops 0 (2^128) same.symm
  exact List.mem_map.mpr ⟨r, (exactEdges r).mpr member, key⟩

theorem admitted_pin (h : Head) (history : Reachable h) (o : Id) (b : Int)
    (a : Access) (s : Edges) (ops : Changes) (wf : CommitExactness.WF s)
    (laws : classLaw h o a s) (passed : admitted a s (CommitExactness.run s ops) = true) :
    range h o b = some (source h.rows o b) ∧
    ∀ r ∈ h.rows.filter (matchesRow o b), disclosed a s (CommitExactness.run s ops) r := by
  refine ⟨group_range_eq_source h history o b, ?_⟩
  simp only [admitted, Bool.and_eq_true, beq_iff_eq] at passed
  intro r member
  obtain ⟨live, hit⟩ := List.mem_filter.mp member
  have owner := (of_decide_eq_true hit).1
  exact class_disclosure h o a s _ laws passed.1 r live owner
    (current_edge s ops wf passed.2 _ (laws r live owner).2)

def older : Row := ⟨1, 1, 7, 100, 0, 0⟩
def newer : Row := ⟨2, 1, 7, -60, 0, 0⟩
def selectedHead := build [older, newer] (.split 1 .page .page)
def both : Edges := CommitExactness.run ⟨[], 0⟩ [.put 1, .put 2]
def deleted := CommitExactness.run both [.delete 1]
def localAccess : Access := ⟨0, 0, (· == 0), (· == 0)⟩

theorem deleted_edge_counterexample :
    Reachable selectedHead ∧ CommitExactness.WF both ∧ classLaw selectedHead 1 localAccess both ∧
    owners localAccess = true ∧ stamp both = (2, 2) ∧ stamp deleted = (1, 2) ∧
    older ∈ selectedHead.rows.filter (matchesRow 1 7) ∧
    ¬ disclosed localAccess both deleted older ∧ admitted localAccess both deleted = false := by
  refine ⟨.first _ _ (by unfold valid; decide), ?_, ?_, by decide, by decide, by decide,
    by decide, ?_, by decide⟩
  · exact CommitExactness.wf_run (s := ⟨[], 0⟩) ⟨by decide, by simp⟩ [.put 1, .put 2]
  · intro r live _
    simp [selectedHead, build, pack] at live
    rcases live with rfl | rfl <;> decide
  · exact fun h => (by decide : ¬ edge deleted older.memberId) h.2.2.2

end GroupSum
