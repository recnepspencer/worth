-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/read_execution/root_selection/disclosed_paths.rs:26-30 sha256:80dcd475775cb3becd32c35958e4be9cc8f99996e3460eb8dc370d993fd932c3
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/root_path_selection/step.rs:66-72 sha256:2839fadecfd188f2e58297d22b968b515c4fcb413b681db6e15ab2b0dd9cd4b8
-- proof-mirror: crates/worth-relational-branch/src/visibility/materialization/read_records/reader/query_execution/pinned_walk/traversal.rs:160-167 sha256:a9499a151b7e8852425be4cebc88071139f28622612c1f00083710cbdf0d4116
/-! A stored root path traverses the graph induced by its row audience. -/
namespace RowDisclosedPaths

abbrev Edge := Nat × Nat

def admittedEdges (contains : Nat → Bool) (edges : List Edge) : List Edge :=
  edges.filter fun edge => contains edge.1 && contains edge.2

def step (edges : List Edge) (frontier : List Nat) : List Nat :=
  (edges.filter fun edge => frontier.contains edge.1).map Prod.snd

def visit (contains : Nat → Bool) (edges : List Edge) (start : List Nat) (hops : Nat) : List Nat :=
  match hops with
  | 0 => start.filter contains
  | hops + 1 => step (admittedEdges contains edges) (visit contains edges start hops)

theorem every_visited_endpoint_is_disclosed (contains : Nat → Bool)
    (edges : List Edge) (start : List Nat) (hops endpoint : Nat)
    (member : endpoint ∈ visit contains edges start hops) : contains endpoint = true := by
  cases hops with
  | zero => exact (List.mem_filter.mp member).2
  | succ hops =>
    simp only [visit, step, List.mem_map] at member
    obtain ⟨edge, inFiltered, same⟩ := member
    subst endpoint
    exact (Bool.and_eq_true_iff.mp (List.mem_filter.mp (List.mem_filter.mp inFiltered).1).2).2

theorem hidden_edges_leave_every_frontier_unchanged (contains : Nat → Bool)
    (edges hidden : List Edge) (start : List Nat) (hops : Nat)
    (withheld : ∀ edge ∈ hidden, (contains edge.1 && contains edge.2) = false) :
    visit contains (edges ++ hidden) start hops = visit contains edges start hops := by
  have noEdges : admittedEdges contains hidden = [] := by
    induction hidden with
    | nil => rfl
    | cons edge rest ih =>
      have head := withheld edge (by simp)
      have tail := ih (fun value member => withheld value (List.mem_cons_of_mem _ member))
      simpa only [admittedEdges, List.filter_cons, head, Bool.false_eq_true, ite_false] using tail
  have equal : admittedEdges contains (edges ++ hidden) = admittedEdges contains edges := by
    simp only [admittedEdges, List.filter_append] at *
    rw [noEdges, List.append_nil]
  induction hops with
  | zero => rfl
  | succ hops ih => simp [visit, equal, ih]

end RowDisclosedPaths
