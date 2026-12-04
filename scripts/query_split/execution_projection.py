"""Project historical edit reach after the ruled execution-domain split."""
from collections import Counter, defaultdict
from pathlib import PurePosixPath
from statistics import median

from crate_partition import file_modules, path_module
from execution_churn import dependencies, reverse_closure
from execution_domains import DomainPlacement
from module_graph import LibraryModel


def score(crates, repository, policy, commits):
    model = LibraryModel(crates, repository)
    placement = DomainPlacement(policy)
    destination = {node: projected_crate(node, placement) for node in model.views}
    lines = Counter()
    graph = defaultdict(set)
    upward = defaultdict(set)
    for source, crate in destination.items():
        lines[crate] += model.production_lines(source)
        graph[crate]
        for file, target, item, _kind in model.resolved_references(source):
            dependency = destination.get(target)
            if dependency is None or dependency == crate:
                continue
            a, b = placement.domain(source), placement.domain(target)
            if placement.upward(a, b):
                upward[a, b].add((file, target, item))
            else:
                graph[crate].add(dependency)

    # Existing substrate crates keep their physical dependencies, including
    # manifest dependencies that need no resolved production source reference.
    substrate = {name.replace('_', '-') for name in model.crates
                 if placement.crates.get(name) == 'substrate'}
    for package in substrate:
        graph[package].update(dependencies(crates / package) & substrate)

    counted = lines.keys() - substrate
    file_owners = file_modules(model, None)
    affected_by = {package: reverse_closure({package}, graph) & counted for package in graph}
    reused, full, historical_paths = [], 0, set()
    for _, files in commits:
        touched = set()
        for file in files:
            if file not in file_owners:
                historical_paths.add(file)
            package = destination_for_file(file, file_owners, placement)
            if package in affected_by:
                touched.update(affected_by[package])
            else:
                # An old layer-wide manifest or unplaced file can affect
                # every relocated module it used to build.
                touched.update(counted)
        full += touched == counted
        reused.append(sum(lines[crate] for crate in counted - touched))

    return {
        'projection': 'keeps live downward references and assumes upward references are removed',
        'commits': len(commits),
        'paths_without_live_module': len(historical_paths),
        'production_lines': {crate: lines[crate] for crate in sorted(counted)},
        'median_reusable_lines': median(reused),
        'full_recompile_commits': full,
        'full_recompile_rate': full / len(commits),
        'upward_references_to_remove': {
            f'{a} -> {b}': len(refs) for (a, b), refs in sorted(upward.items())
        },
        'edit_reach': {crate: sorted(affected) for crate, affected in sorted(affected_by.items())},
    }


def projected_crate(node, placement):
    domain = placement.domain(node)
    if domain != 'substrate':
        return domain
    if placement.crates.get(node[0]) == 'substrate':
        return node[0].replace('_', '-')
    return 'worth-query-execution-runtime'


def destination_for_file(file, file_owners, placement):
    if file in file_owners:
        return projected_crate(file_owners[file], placement)
    parts = PurePosixPath(file).parts
    crate_root = PurePosixPath(*parts[:4]).as_posix()
    crate = parts[3].replace('-', '_')
    if crate in placement.crates:
        return projected_crate((crate,), placement)
    if file.endswith('.rs') and (module := path_module(file, crate_root)) is not None:
        return projected_crate((crate, *module), placement)
    return None
