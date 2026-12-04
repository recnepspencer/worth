"""Coupling measurements against the target execution domain order."""
from collections import Counter, defaultdict

from module_graph import LibraryModel, owner

TYPE_KINDS = frozenset(('struct', 'enum', 'trait', 'type', 'union'))


def report(libraries, repository, policy):
    model = LibraryModel(libraries, repository)
    order = policy['order']
    if len(order) != len(set(order)) or 'kernel' not in order:
        raise ValueError('domain order must contain unique domains, including kernel')
    module_domains = {}
    for domain, prefixes in policy['modules'].items():
        for name in prefixes:
            path = tuple(name.split('::'))
            if path in module_domains or domain not in order:
                raise ValueError(f'invalid execution domain assignment {name} to {domain}')
            module_domains[path] = domain
    positions = {name: index for index, name in enumerate(order)}
    crate_domains = {crate.replace('-', '_'): domain for crate, domain in policy['crates'].items()}
    if set(crate_domains.values()) - set(order):
        raise ValueError('crate has a destination outside the domain order')
    prefixes = tuple(module_domains)

    def domain(module):
        crate, *logical = module
        if crate in crate_domains:
            return crate_domains[crate]
        return module_domains.get(owner(tuple(logical), prefixes), 'kernel')

    lines, edges = Counter(), defaultdict(set)
    for source in model.views:
        lower = domain(source)
        lines[lower] += model.production_lines(source)
        for file, target, item, kind in model.resolved_references(source):
            higher = domain(target)
            if lower != higher:
                edges[lower, higher].add((file, '::'.join((*target, item or '')), kind))
    upward = {edge: refs for edge, refs in edges.items() if positions[edge[0]] > positions[edge[1]]}
    counts = {f'{a} -> {b}': len(refs) for (a, b), refs in sorted(upward.items())}
    return {
        'order': order,
        'production_lines': {name: lines[name] for name in order},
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
