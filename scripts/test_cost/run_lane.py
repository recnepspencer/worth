#!/usr/bin/env python3
"""Prebuild once, prove partitions, and run governed tests without nested Cargo."""
import argparse
import json
import re
from pathlib import Path
import sys
import time

from cargo_capture import CargoRunner
from census import collect, markdown
from complete_coverage import merge as complete_coverage
from coverage import inventory
from doc_contracts import execute as execute_documentation
from executed_coverage import observations as execution_observations, prove as prove_executions
from logs import read_lane
from lane_environment import inherited, validate as validate_environment
from measured_slots import load as load_slots, retain as retain_slots
from nextest_build import LANES, build, coverage, list_tests, source_packages
from prebuild import prepare
from prebuild_selection import required as required_prebuilds
from ratchet import build_violations, compiler_observations, lane_budget, source_violations
from reservations import configuration, original_reservations
from standalone import execute as execute_standalone
from workspace import WORKSPACES, nextest_configuration_source, repository_root


LANDING = tuple(name for name in LANES if name != 'scale')


class LaneExecutionFailure(ValueError):
    """A completed execution failed enforcement; its actual observations survive."""
    def __init__(self, message, result):
        self.result = result
        super().__init__(message)


def full_workspace_required(lanes, queries, expression, partition, include_docs, selection_proof,
                            workspace_inventory=True):
    if not workspace_inventory:
        return False
    default_complete = (queries is None and expression is None and partition is None
                        and set(lanes) == set(LANDING))
    return default_complete or (include_docs and selection_proof['status'] == 'pass')


def retain_completed(repository, workspace, output, result, violations, failures):
    result['build_ratchet'] = {'violations': violations}
    result['failures'] = list(failures)
    destinations = {output}
    if result.get('native_build_scope', {}).get('scope', 'workspace') == 'workspace':
        destinations.add(repository / 'target/test-cost' / workspace)
    for destination in destinations:
        destination.mkdir(parents=True, exist_ok=True)
        (destination / 'census.json').write_text(json.dumps(result, indent=2) + '\n', encoding='utf-8')
        (destination / 'census.md').write_text(markdown(result), encoding='utf-8')
    (output / 'build-ratchet.json').write_text(json.dumps(violations, indent=2) + '\n', encoding='utf-8')
    if violations:
        raise LaneExecutionFailure('build budget exceeded: ' + json.dumps(violations), result)
    if failures:
        raise LaneExecutionFailure(f'test lanes failed: {failures}', result)
    return result


def log_label(name):
    value = re.sub(r'[<>:"/\\|?*\r\n]', '-', name)
    if len(value) > 80:
        import hashlib
        value = value[:60] + '-' + hashlib.sha256(name.encode()).hexdigest()[:16]
    return value


def selected_lanes(names):
    names = names.split(',') if isinstance(names, str) else names
    unknown = set(names) - set(LANDING)
    if unknown:
        raise ValueError(f'unknown or scheduled-only lanes: {sorted(unknown)}')
    if len(set(names)) != len(names):
        raise ValueError('lane repeats in execution plan')
    return names


def child_environment():
    value = inherited()
    value.update(WORTH_IMPLEMENTATION_BUILD_ID='00000000-0000-4000-8000-000000000001',
                 NEXTEST_EXPERIMENTAL_LIBTEST_JSON='1')
    return value


def retain_recommendations(output, directory, telemetry, head, baseline, known, *, complete_inventory=False):
    """Retain observed recommendations at their caller-owned destination.

    A run-local destination is diagnostic output, never automatic promotion into
    committed scheduling policy. Legacy callers keep their cumulative directory.
    """
    observed = read_lane(telemetry)
    retain_slots(directory, observed['cpu'], head, str(telemetry), baseline,
                 known if complete_inventory else None)
    (output / 'recommendations.json').write_text(
        json.dumps(load_slots(directory, known=known), indent=2) + '\n', encoding='utf-8')


def execute(repository, workspace, lanes, output, profile='dev', expression=None,
            partition=None, nextest_profile='ci', cargo_runner=None, queries=None, build_only=False,
            include_docs=False, native_selection=None, documentation_packages=None, recommendation_directory=None,
            nextest_config=None):
    repository, output = Path(repository).resolve(), Path(output).resolve()
    selection = native_selection if native_selection is not None else getattr(queries, 'build_selection', None)
    if selection is not None and output == repository / 'target/test-cost' / workspace:
        output /= 'focused'
    if recommendation_directory is not None:
        recommendation_directory = Path(recommendation_directory).resolve()
        if recommendation_directory == output or not recommendation_directory.is_relative_to(output):
            raise ValueError('run-local recommendations must be inside this run output')
    environment = (cargo_runner.environment if cargo_runner is not None and
                   cargo_runner.environment is not None else child_environment())
    validate_environment(environment)
    # A gate may already own its build identity and complete child environment.
    # Retain that dictionary so published prebuild paths reach its CargoRunner.
    for key, value in child_environment().items():
        environment.setdefault(key, value)
    output.mkdir(parents=True, exist_ok=True)
    runner = cargo_runner or CargoRunner(repository, environment)
    runner.environment = environment
    manifest = repository / WORKSPACES[workspace]
    budgets = json.loads(Path(__file__).with_name('budgets.json').read_text())
    budget = lane_budget(budgets, workspace, lanes, profile)
    environment.setdefault('WORTH_REPO', str(repository))
    source_scope = None
    def inspect_sources(metadata, selected):
        nonlocal source_scope
        source_scope = source_packages(metadata, selected)
        before = collect(manifest, repository, source_packages=source_scope)
        forbidden = source_violations(before['source_sites'])
        if forbidden:
            raise ValueError('tests invoke compilers: ' + json.dumps(forbidden))
    started = time.perf_counter()
    reuse = build(manifest, output / 'build', runner, profile,
                  selection=selection, before_compile=inspect_sources)
    native_scope = json.loads((output / 'build/native-selection.json').read_text(encoding='utf-8'))
    native_scope['source_packages'] = source_scope
    workspace_inventory = native_scope['scope'] == 'workspace'
    discovered, selections, proof = coverage(reuse, output / 'build', runner)
    if any(not row['ignored'] for row in inventory(selections['scale']) if row.get('selected', True)):
        raise ValueError('scheduled scale tests must be explicitly ignored; no scale lane is executed')
    if build_only:
        if not workspace_inventory:
            proof.update(status='partial', scope='selected-packages')
        return {'coverage': proof, 'reuse': reuse, 'native_build_scope': native_scope}
    if callable(queries):
        queries = queries(discovered)
    programs = json.loads((output / 'build/standalone.json').read_text(encoding='utf-8'))
    jobs = queries if queries is not None else [(lane, expression or LANES[lane], partition, nextest_profile,
                       [program['binary'] for program in programs if not expression and
                        lane == ('ordinary' if program['kind'] == 'test' else 'owner-unit')])
                       for lane in (['selection'] if expression else lanes)]
    requested = {}
    for job in jobs:
        name, query, shard = job[:3]
        if name in requested:
            raise ValueError('execution plan repeats a lane identity: ' + name)
        requested[name] = (inventory(list_tests(reuse, output / 'build' /
            f'request-{log_label(name)}.json', runner, query, shard)) if query is not None else [])
        mains = job[4] if len(job) == 5 else []
        requested[name] += [row for row in inventory(discovered) if row['binary'] in mains]
    selected = [row for rows in requested.values() for row in rows if row.get('selected', True)]
    scope, proof_observations = required_prebuilds(workspace, selected)
    if workspace == 'bank':
        binaries = runner(['cargo', 'build', '--workspace', '--bins', '--profile', profile,
                           '--manifest-path', str(manifest)], manifest.parent, output / 'bank-binaries.log')
        if binaries.returncode:
            raise ValueError('Bank product executable prebuild failed')
    environment.update(prepare(repository, workspace, output / 'prebuilt', runner,
                               include_proof=proof_observations, compiler_scope=scope, profile=profile,
                               native_build=output / 'build'))
    config = nextest_config or nextest_configuration_source(repository, manifest)
    print('nextest configuration source: ' + str(config), flush=True)
    reservations = original_reservations(config, nextest_profile, discovered, lambda index, query:
        list_tests(reuse, output / 'build' / f'reservation-{index}.json', runner, query))
    reservation_path = output / 'reservations.json'
    reservation_path.write_text(json.dumps(reservations, indent=2) + '\n', encoding='utf-8')
    generated = output / 'nextest.toml'
    slot_directory = repository / 'scripts/test_cost/slots' / workspace
    known = {row['binary'] + '\n' + row['test'] for row in inventory(discovered)}
    previous = load_slots(slot_directory, known=known)
    configuration(config, generated, nextest_profile, previous, Path(__file__).with_name('account.py'))
    reservations.update(previous)
    reservation_path.write_text(json.dumps(reservations, indent=2) + '\n', encoding='utf-8')
    accounting = output / 'cpu' / str(time.time_ns())
    setup = output / 'setup' / str(time.time_ns())
    environment.update(WORTH_TEST_COST_RESERVATIONS=str(reservation_path),
                       WORTH_TEST_COST_ACCOUNTING_DIRECTORY=str(accounting),
                       WORTH_TEST_COST_SETUP_DIRECTORY=str(setup))
    build_seconds = time.perf_counter() - started
    failures = []
    executed_mains = set()
    for job in jobs:
        lane, query, shard, runtime_profile = job[:4]
        mains = job[4] if len(job) == 5 else []
        command = ['cargo', 'nextest', 'run', *reuse, '--profile', runtime_profile,
                   '--config-file', str(generated), '--ignore-default-filter',
                   '--no-fail-fast', '--no-tests=' + ('fail' if (expression or queries) and not mains else 'pass'),
                   '--message-format', 'libtest-json', '-E', query]
        if shard:
            command += ['--partition', shard]
        if query is not None:
            observed = runner(command, manifest.parent, output / f'run-{log_label(lane)}.log')
            if observed.returncode:
                failures.append(lane)
        for program in programs:
            if program['binary'] not in mains:
                continue
            if program['binary'] in executed_mains:
                raise ValueError('standalone program selected by more than one lane: ' + program['binary'])
            executed_mains.add(program['binary'])
            observed = execute_standalone(program, runner, output / f'run-{log_label(lane)}-{program["target"]}-main.log', environment)
            if observed.returncode:
                failures.append(lane + ':' + program['target'])
    doc_options = {'packages': documentation_packages} if documentation_packages is not None else {}
    documentation = execute_documentation(manifest, output / 'documentation', runner, profile,
                                          **doc_options) if include_docs else None
    if documentation is not None and documentation['status'] != 'pass':
        failures.append('documentation')
    complete, requested, selection_proof = complete_coverage(discovered, requested, documentation)
    events, walls = execution_observations(runner.logs, discovered)
    executed = prove_executions(complete, requested, events,
        require_full_workspace=full_workspace_required(
            lanes, queries, expression, partition, include_docs, selection_proof, workspace_inventory))
    if not workspace_inventory and executed['status'] != 'fail':
        executed.update(status='partial', scope='selected-packages',
                        reason='native build selected packages; workspace inventory was not requested')
    if documentation is None and executed['status'] == 'pass':
        executed.update(status='partial', scope='native-only',
                        reason='documentation inventory and executions were not requested')
    executed['logs'] = walls
    (output / 'executed-coverage.json').write_text(json.dumps(executed, indent=2) + '\n', encoding='utf-8')
    if executed['status'] == 'fail':
        failures.append('executed-coverage')
    runner([sys.executable, str(Path(__file__).with_name('phase_telemetry.py')),
            '--cpu', str(accounting), '--setup', str(setup),
            '--build-seconds', str(build_seconds), '--wall-seconds', str(time.perf_counter() - started)],
           manifest.parent, output / 'telemetry.log')
    telemetry = runner.logs[-1]
    baseline = original_reservations(config, nextest_profile, discovered, lambda index, query:
        json.loads((output / 'build' / f'reservation-{index}.json').read_text(encoding='utf-8')))
    retain_recommendations(output, recommendation_directory if recommendation_directory is not None else slot_directory,
                           telemetry, read_lane(runner.logs[0])['headers']['HEAD'], baseline, known,
                           complete_inventory=workspace_inventory)
    logs = [(path.stem + '-' + str(index), path) for index, path in enumerate(runner.logs)]
    result = collect(manifest, repository, logs, complete, requested, source_packages=source_scope)
    result['native_build_scope'] = native_scope
    if not workspace_inventory and result['coverage']['status'] != 'fail':
        result['coverage'].update(status='partial', scope='selected-packages',
                                  reason='workspace inventory was not requested')
    if documentation is None and result['coverage']['status'] == 'pass':
        result['coverage'].update(status='partial', scope='native-only',
                                  reason='documentation was not requested')
    result['executed_coverage'] = executed
    result['documentation'] = documentation
    # Count actual compiler units across all invocations in this lane, including
    # executable and fixture prebuilds. A warm graph remains a measured zero.
    violations = build_violations(compiler_observations(result['lanes'].values(), output), budget)
    return retain_completed(repository, workspace, output, result, violations, failures)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--workspace', choices=WORKSPACES, required=True)
    parser.add_argument('--lanes', default=','.join(LANDING))
    parser.add_argument('--output', type=Path)
    parser.add_argument('--cargo-profile', default='dev')
    parser.add_argument('--nextest-profile', default='ci')
    parser.add_argument('--filter')
    parser.add_argument('--partition')
    parser.add_argument('--build-only', action='store_true', help='build and prove coverage without executing tests')
    parser.add_argument('--documentation', action=argparse.BooleanOptionalAction, default=None)
    args = parser.parse_args()
    root = repository_root(Path.cwd())
    output = args.output or root / 'target/test-cost' / args.workspace
    lanes = selected_lanes(args.lanes)
    complete = set(lanes) == set(LANDING) and not args.filter and not args.partition
    execute(root, args.workspace, lanes, output, args.cargo_profile,
            args.filter, args.partition, args.nextest_profile, build_only=args.build_only,
            include_docs=args.documentation if args.documentation is not None else complete)
    return 0


if __name__ == '__main__':
    sys.exit(main())
