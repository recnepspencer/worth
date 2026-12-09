//! Tarjan condensation of the retained dependency graph, in dependency order.

use super::select_affected_outputs;

/// Select changed nodes and all their transitive consumers, with dependencies
/// first. Mutually dependent nodes are selected together, in traversal order.
///
/// Returns `None` for an invalid roster: `changed` and `parents` differ in
/// length, or a parent indexes no node. Time and space are O(nodes + edges),
/// including the condensed dependency rows.
pub fn selected_in_order(changed: &[bool], parents: &[Vec<usize>]) -> Option<Vec<usize>> {
    if changed.len() != parents.len() {
        return None;
    }
    let components = Components::build(parents)?;
    let mut changed_components = Vec::with_capacity(components.members.len());
    let mut dependencies = Vec::with_capacity(components.members.len());
    for (at, members) in components.members.iter().enumerate() {
        let mut component_changed = false;
        let mut component_dependencies = Vec::new();
        for &node in members {
            component_changed |= *changed.get(node)?;
            for &parent in parents.get(node)? {
                let dependency = *components.membership.get(parent)?;
                if dependency != at {
                    component_dependencies.push(dependency);
                }
            }
        }
        changed_components.push(component_changed);
        dependencies.push(component_dependencies);
    }
    // Tarjan emits dependencies before their consumers, so the condensed
    // roster is always admitted.
    let selected = select_affected_outputs(&changed_components, &dependencies)?;
    Some(
        components
            .members
            .into_iter()
            .zip(selected)
            .filter(|(_, affected)| *affected)
            .flat_map(|(members, _)| members)
            .collect(),
    )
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
    /// The strongly connected components of `parents`, or `None` when a
    /// parent indexes no node.
    fn build(parents: &[Vec<usize>]) -> Option<Self> {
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
        for (root, root_parents) in parents.iter().enumerate() {
            if !matches!(search.visits.get(root), Some(Visit::Unseen)) {
                continue;
            }
            search.discover(root, root_parents)?;
            while let Some(frame) = search.frames.last_mut() {
                let node = frame.node;
                if let Some(&parent) = frame.parents.next_back() {
                    match *search.visits.get(parent)? {
                        Visit::Unseen => search.discover(parent, parents.get(parent)?)?,
                        Visit::Active { index, .. } => search.lower(node, index)?,
                        Visit::Assigned => {}
                    }
                    continue;
                }
                search.frames.pop();
                // Only active nodes have DFS frames.
                let Some(&Visit::Active { index, low }) = search.visits.get(node) else {
                    return None;
                };
                if index == low {
                    result.finish_component(&mut search, node)?;
                }
                if let Some(outer) = search.frames.last() {
                    let outer = outer.node;
                    search.lower(outer, low)?;
                }
            }
        }
        Some(result)
    }

    fn finish_component(&mut self, search: &mut Tarjan<'_>, root: usize) -> Option<()> {
        let mut members = Vec::new();
        while let Some(node) = search.active.pop() {
            *search.visits.get_mut(node)? = Visit::Assigned;
            *self.membership.get_mut(node)? = self.members.len();
            members.push(node);
            if node == root {
                break;
            }
        }
        self.members.push(members);
        Some(())
    }
}

impl<'a> Tarjan<'a> {
    fn discover(&mut self, node: usize, parents: &'a [usize]) -> Option<()> {
        let index = self.next_index;
        *self.visits.get_mut(node)? = Visit::Active { index, low: index };
        self.next_index += 1;
        self.active.push(node);
        self.frames.push(Frame {
            node,
            parents: parents.iter(),
        });
        Some(())
    }

    /// Lowers an active node's link index; only active nodes can lower one.
    fn lower(&mut self, node: usize, index: usize) -> Option<()> {
        let Some(Visit::Active { low, .. }) = self.visits.get_mut(node) else {
            return None;
        };
        *low = (*low).min(index);
        Some(())
    }
}
