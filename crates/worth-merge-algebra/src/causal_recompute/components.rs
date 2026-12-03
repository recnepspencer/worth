//! Tarjan condensation of the retained dependency graph, in dependency order.

use super::select_affected_outputs;

/// Select changed nodes and all their transitive consumers, with dependencies
/// first. Mutually dependent nodes are selected together, in traversal order.
///
/// Each supplied parent must index a node in `changed`. Time and space are
/// O(nodes + edges), including the condensed dependency rows.
pub fn selected_in_order(changed: &[bool], parents: &[Vec<usize>]) -> Vec<usize> {
    assert_eq!(changed.len(), parents.len());
    let components = Components::build(parents);
    let mut changed_components = Vec::with_capacity(components.members.len());
    let mut dependencies = Vec::with_capacity(components.members.len());
    for (at, members) in components.members.iter().enumerate() {
        changed_components.push(members.iter().any(|&node| changed[node]));
        dependencies.push(
            members
                .iter()
                .flat_map(|&node| &parents[node])
                .map(|&parent| components.membership[parent])
                .filter(|&parent| parent != at)
                .collect(),
        );
    }
    let selected = select_affected_outputs(&changed_components, &dependencies)
        .expect("Tarjan emits dependencies before their consumers");
    components
        .members
        .into_iter()
        .zip(selected)
        .filter(|(_, affected)| *affected)
        .flat_map(|(members, _)| members)
        .collect()
}

struct Components {
    membership: Vec<usize>,
    members: Vec<Vec<usize>>,
}

#[derive(Clone, Copy)]
enum Visit {
    Unseen,
    Active { index: usize, low: usize },
    Assigned,
}

struct Frame<'a> {
    node: usize,
    parents: std::slice::Iter<'a, usize>,
}

struct Tarjan<'a> {
    visits: Vec<Visit>,
    active: Vec<usize>,
    frames: Vec<Frame<'a>>,
    next_index: usize,
}

impl Components {
    fn build(parents: &[Vec<usize>]) -> Self {
        let mut result = Self {
            membership: vec![0; parents.len()],
            members: Vec::new(),
        };
        let mut search = Tarjan {
            visits: vec![Visit::Unseen; parents.len()],
            active: Vec::new(),
            frames: Vec::new(),
            next_index: 0,
        };
        for root in 0..parents.len() {
            if !matches!(search.visits[root], Visit::Unseen) {
                continue;
            }
            search.discover(root, &parents[root]);
            while let Some(frame) = search.frames.last_mut() {
                let node = frame.node;
                if let Some(&parent) = frame.parents.next_back() {
                    match search.visits[parent] {
                        Visit::Unseen => search.discover(parent, &parents[parent]),
                        Visit::Active { index, .. } => search.lower(node, index),
                        Visit::Assigned => {}
                    }
                    continue;
                }
                search.frames.pop();
                let Visit::Active { index, low } = search.visits[node] else {
                    unreachable!("only active nodes have DFS frames");
                };
                if index == low {
                    result.finish_component(&mut search, node);
                }
                if let Some(outer) = search.frames.last() {
                    search.lower(outer.node, low);
                }
            }
        }
        result
    }

    fn finish_component(&mut self, search: &mut Tarjan<'_>, root: usize) {
        let mut members = Vec::new();
        while let Some(node) = search.active.pop() {
            search.visits[node] = Visit::Assigned;
            self.membership[node] = self.members.len();
            members.push(node);
            if node == root {
                break;
            }
        }
        self.members.push(members);
    }
}

impl<'a> Tarjan<'a> {
    fn discover(&mut self, node: usize, parents: &'a [usize]) {
        let index = self.next_index;
        self.next_index += 1;
        self.visits[node] = Visit::Active { index, low: index };
        self.active.push(node);
        self.frames.push(Frame {
            node,
            parents: parents.iter(),
        });
    }

    fn lower(&mut self, node: usize, index: usize) {
        let Visit::Active { low, .. } = &mut self.visits[node] else {
            unreachable!("only active nodes can lower a DFS index");
        };
        *low = (*low).min(index);
    }
}
