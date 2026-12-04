"""Coupling measurements against the target execution domain order."""
from collections import Counter, defaultdict

from module_graph import LibraryModel, owner

TYPE_KINDS = frozenset(('struct', 'enum', 'trait', 'type', 'union'))


class DomainPlacement:
    def __init__(self, policy):
        self.order = policy['order']
        if len(self.order) != len(set(self.order)) or 'kernel' not in self.order:
            raise ValueError('domain order must contain unique domains, including kernel')
        self.prefixes = {}
        self.positions = {name: index for index, name in enumerate(self.order)}
        for domain, prefixes in policy['modules'].items():
            for name in prefixes:
                path = tuple(name.split('::'))
                if path in self.prefixes or domain not in self.positions:
                    raise ValueError(f'invalid execution domain assignment {name} to {domain}')
                self.prefixes[path] = domain
        self.crates = {crate.replace('-', '_'): domain for crate, domain in policy['crates'].items()}
        if set(self.crates.values()) - set(self.order):
            raise ValueError('crate has a destination outside the domain order')

    def domain(self, module):
        crate, *logical = module
        if crate in self.crates:
            return self.crates[crate]
        return self.prefixes.get(owner(tuple(logical), self.prefixes), 'kernel')

    def upward(self, source, target):
        return self.positions[source] > self.positions[target]


def report(libraries, repository, policy, *, directional_counts=None):
    model = LibraryModel(libraries, repository)
    placement = DomainPlacement(policy)
    lines, edges = Counter(), defaultdict(set)
    for source in model.views:
        lower = placement.domain(source)
        lines[lower] += model.production_lines(source)
        for file, target, item, kind in model.resolved_references(source):
            higher = placement.domain(target)
            if lower != higher:
                edges[lower, higher].add((file, '::'.join((*target, item or '')), kind))
    upward = {edge: refs for edge, refs in edges.items() if placement.upward(*edge)}
    counts = {f'{a} -> {b}': len(refs) for (a, b), refs in sorted(upward.items())}
    if directional_counts is not None:
        directional_counts.update({f'{a} -> {b}': len(refs) for (a, b), refs in edges.items()})
    return {
        'order': placement.order,
        'production_lines': {name: lines[name] for name in placement.order},
        'cross_domain_references': sum(map(len, edges.values())),
        'cross_domain_type_references': sum(kind in TYPE_KINDS for refs in edges.values() for _, _, kind in refs),
        'upward_edges': len(upward),
        'upward_references': sum(counts.values()),
        'upward_type_references': sum(kind in TYPE_KINDS for refs in upward.values() for _, _, kind in refs),
        'kernel_upward_references': sum(len(refs) for (source, _), refs in upward.items() if source == 'kernel'),
        'upward_by_edge': counts,
    }


def refusals(baseline, current):
    if current['order'] != baseline['order']:
        return ['execution domain order differs from the frozen order']
    return [
        f'upward execution edge {edge} carries {count} references; ceiling {ceiling}'
        for edge, count in current['upward_by_edge'].items()
        if count > (ceiling := baseline['upward_by_edge'].get(edge, 0))
    ]
