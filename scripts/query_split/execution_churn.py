"""Historical edits replayed against the current execution-family Cargo partition."""
from pathlib import PurePosixPath
from statistics import median
import tomllib

from module_graph import execution_libraries
from src_families import families
from module_graph import ProductionView

# The published comparison measures the four horizontally split crates.
# Substrate changes still reach them through the actual Cargo dependencies.
LAYERS = frozenset('worth-query-execution' + suffix for suffix in ('', '-attempt', '-lineage', '-query'))


def score(crates, commits):
    packages, lines = {}, {}
    for lib in execution_libraries(crates):
        name = lib.parents[1].name
        packages[name] = dependencies(lib.parents[1])
        if name in LAYERS:
            tree, test_families = families(lib)
            test_roots = [family.names for family in test_families]
            lines[name] = sum(ProductionView(node).own_text().count('\n') for node in tree.walk()
                              if not any(node.names[:len(root)] == root for root in test_roots))
    if set(lines) != LAYERS:
        raise ValueError('baseline requires the four horizontal execution crates')
    reach = {name: reverse_closure({name}, packages) & LAYERS for name in packages}
    reusable, full = [], 0
    for _, files in commits:
        touched = {PurePosixPath(file).parts[3] for file in files}
        affected = set().union(*(reach[crate] for crate in touched if crate in reach))
        full += affected == LAYERS
        reusable.append(sum(lines[crate] for crate in LAYERS - affected))
    return {
        'commits': len(commits),
        'production_lines': dict(sorted(lines.items())),
        'production_lines_total': sum(lines.values()),
        'median_reusable_lines': median(reusable),
        'full_recompile_commits': full,
        'full_recompile_rate': full / len(commits),
    }


def dependencies(package):
    manifest = tomllib.loads((package / 'Cargo.toml').read_text(encoding='utf-8'))
    return {
        entry.get('package', dependency) if isinstance(entry, dict) else dependency
        for dependency, entry in manifest.get('dependencies', {}).items()
    }


def reverse_closure(touched, packages):
    affected = set(touched)
    while (new := {package for package, dependencies in packages.items()
                   if dependencies & affected} - affected):
        affected.update(new)
    return affected
