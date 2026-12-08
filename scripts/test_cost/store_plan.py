#!/usr/bin/env python3
"""Execute each workspace in the Store runner's plan through its prebuilt graph."""
import json
import os
import shutil
from pathlib import Path
import sys

from cargo_capture import CargoRunner
from evidence import run
from run_lane import child_environment, execute
from workspace import WORKSPACES, repository_root


def option(arguments, name, default=None):
    return arguments[arguments.index(name) + 1] if name in arguments else default


def nextest_query(arguments):
    expression = option(arguments, '--filterset', option(arguments, '-E', 'all()'))
    packages, kinds, binaries = [], [], []
    for index, argument in enumerate(arguments):
        if argument in ('-p', '--package'):
            packages.append(f'package(={arguments[index + 1]})')
        if argument in ('--lib', '--bins', '--examples', '--benches', '--tests'):
            kind = {'--lib': 'lib', '--bins': 'bin', '--examples': 'example',
                    '--benches': 'bench', '--tests': 'test'}[argument]
            kinds.append(f'kind({kind})')
        if argument == '--test':
            binaries.append(f'binary(={arguments[index + 1]})')
        if argument in ('--include-ignored', '--ignored', '--run-ignored'):
            raise ValueError('scheduled ignored tests cannot run in this plan')
    for clauses in (packages, kinds, binaries):
        if clauses:
            expression = f'({expression}) & (' + ' + '.join(clauses) + ')'
    return expression


def execute_plan(repository, plan, output):
    queries, commands, profiles = [], [], set()
    application_queries = []
    query_manifest = (repository / WORKSPACES['query']).resolve()
    documentation = False
    for identity, directory, program, arguments in plan:
        if program == 'cargo' and arguments[:2] == ['nextest', 'run']:
            manifest = option(arguments, '--manifest-path')
            if manifest is not None and (Path(directory) / manifest).resolve() == query_manifest:
                application_queries.append((directory, arguments,
                    (identity, nextest_query(arguments), option(arguments, '--partition'),
                     option(arguments, '--profile', 'ci'))))
                continue
            profiles.add(option(arguments, '--cargo-profile', 'dev'))
            queries.append((identity, nextest_query(arguments), option(arguments, '--partition'),
                            option(arguments, '--profile', 'ci')))
        elif program == 'cargo' and arguments[:1] == ['test'] and '--doc' in arguments:
            if documentation:
                raise ValueError('Store plan repeats workspace documentation')
            if '--workspace' not in arguments:
                raise ValueError('Store documentation must have one workspace owner')
            documentation = True
            profiles.add(option(arguments, '--profile', 'dev'))
        else:
            commands.append((identity, directory, program, arguments))
    if len(profiles) > 1:
        raise ValueError(f'one Store plan declares multiple build profiles: {sorted(profiles)}')
    if queries:
        execute(repository, 'store', (), output, next(iter(profiles)), queries=queries,
                include_docs=documentation)
    if application_queries:
        directory, arguments, _ = application_queries[0]
        execute(repository, 'query', (), output / 'application',
                option(arguments, '--cargo-profile', 'test'),
                queries=[query for _, _, query in application_queries],
                native_selection={'packages': [option(arguments, '-p')],
                                  'targets': {'test': [option(arguments, '--test')]}},
                nextest_config=Path(directory) / option(arguments, '--config-file'))
    environment = child_environment()
    environment_file = output / 'prebuilt/environment.json'
    if environment_file.exists():
        environment.update(json.loads(environment_file.read_text(encoding='utf-8')))
    runner = CargoRunner(repository, environment)
    if documentation and not queries:
        from doc_lane import execute as execute_docs
        execute_docs(repository, 'store', output, runner, next(iter(profiles)))
    for identity, directory, program, arguments in commands:
        destination = output / f'{identity.replace(":", "-")}.log'
        if program == 'bash':
            git_bash = Path('C:/Program Files/Git/bin/bash.exe')
            program = str(git_bash) if git_bash.exists() else (shutil.which('bash') or 'bash')
        command = [program, *arguments]
        if program == 'cargo':
            if runner(command, directory, destination).returncode:
                raise ValueError(f'{identity} failed')
        elif run(command, destination, cwd=directory, environment=environment):
            raise ValueError(f'{identity} failed')


def main():
    root = repository_root(Path.cwd())
    execute_plan(root, json.load(sys.stdin), root / 'target/test-cost/store')


if __name__ == '__main__':
    main()
