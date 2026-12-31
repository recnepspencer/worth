//! Contract mutual identity reachability. A strict edge may never return
//! to its source, even along paths through a different cohort member.
use super::assemble::Catalog;
use crate::Error;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

type Name = &'static str;
type Dependencies = BTreeMap<Name, Vec<(Name, Name)>>;

fn reachable(edges: &Dependencies, start: Name) -> BTreeMap<Name, (Name, Name)> {
    let mut pending = VecDeque::from([start]);
    let mut paths = BTreeMap::new();
    while let Some(node) = pending.pop_front() {
        for &(next, via) in edges.get(node).into_iter().flatten() {
            if next != start && !paths.contains_key(next) {
                paths.insert(next, (node, via));
                pending.push_back(next);
            }
        }
    }
    paths
}

pub(super) fn check(catalog: &Catalog<'_>) -> Result<(), Error> {
    let producers = catalog.parts.producers;
    // A group sees the whole settled membership. Its own current rows
    // would close a value cycle even without explicit identity targets.
    // Departing reads add no edge. A row writer can inherit a strict rank.
    for p in producers.iter().filter(|p| p.group.is_some()) {
        let reads = p.inputs().rows;
        if let Some(row) = p.emitted().find(|name| reads.contains(name)) {
            return Err(Error::invalid(
                p.name(),
                format!("group value cycle through {row}"),
            ));
        }
    }
    if producers.iter().all(|p| p.target_set().is_empty()) {
        return Ok(());
    }
    let mut groups = BTreeMap::new();
    let mut owners = BTreeMap::new();
    for p in producers {
        for name in p.emitted() {
            owners.insert(name, p.name());
            if let Some(row) = catalog.entities.get(name) {
                for field in row.field_decls() {
                    if let Some(link) = field.linked_relation() {
                        owners.insert(link, p.name());
                    }
                }
            }
        }
    }
    let mut identity = Dependencies::new();
    for p in producers {
        for table in p.target_set() {
            if let Some(&writer) = owners.get(table.name()) {
                identity
                    .entry(p.name())
                    .or_default()
                    .push((writer, table.name()));
            }
        }
    }
    let paths: BTreeMap<_, _> = identity
        .keys()
        .map(|&p| (p, reachable(&identity, p)))
        .collect();
    for (&p, reachable) in &paths {
        let peers = reachable
            .keys()
            .copied()
            .filter(|q| paths.get(q).is_some_and(|back| back.contains_key(p)));
        let members: BTreeSet<_> = peers.chain([p]).collect();
        if let Some(&first) = members.first() {
            groups.insert(p, first);
        }
    }
    // Expand each component into its actual identity paths for diagnostics.
    let mut graph = Dependencies::new();
    for (&p, edges) in &identity {
        graph
            .entry(p)
            .or_default()
            .extend(edges.iter().filter(|(q, _)| groups.get(p) == groups.get(q)));
    }
    let mut strict = Vec::new();
    for p in producers {
        let inputs = p.inputs();
        let linked = inputs.linked.into_iter().flat_map(|l| {
            [l.end(), l.relation().name()]
                .into_iter()
                .chain(l.back().map(|b| b.name()))
        });
        let earlier = p.earlier_reads(|name| owners.contains_key(name));
        for name in inputs.rows.into_iter().chain(linked) {
            if let Some(&writer) = owners.get(name)
                && !earlier(name, false)
                && !(p.rank().is_some() && p.name() == writer)
            {
                strict.push((p.name(), writer, name));
            }
        }
        // A fold reads every rank of its members, so it is always strict.
        for folded in inputs.reductions {
            let name = folded.row.name();
            if let Some(&writer) = owners.get(name) {
                strict.push((p.name(), writer, name));
            }
        }
        for upstream in inputs.upstream {
            strict.push((p.name(), upstream, "uses"));
        }
    }
    for &(p, q, via) in &strict {
        graph.entry(p).or_default().push((q, via));
    }
    for (p, q, via) in strict {
        let path = reachable(&graph, q);
        if p == q || path.contains_key(p) {
            let mut tail = Vec::new();
            let mut node = p;
            while let Some(&(previous, edge)) = path.get(node) {
                tail.push(format!(" --{edge}--> {node}"));
                node = previous;
            }
            tail.reverse();
            return Err(Error::invalid(
                p,
                format!(
                    "cohort cycle: {p} --value read {via}--> {q}{}",
                    tail.join("")
                ),
            ));
        }
    }
    Ok(())
}
