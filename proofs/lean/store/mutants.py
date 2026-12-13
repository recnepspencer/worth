#!/usr/bin/env python3
"""Kill the store Lean models' mutants.

Usage: python3 proofs/lean/store/mutants.py

Each mutant copies this project to a temporary directory, changes one
modelled rule there, and requires `lake build` to fail: a theorem or a
conformance vector must notice. The checkout is never edited.
"""

from __future__ import annotations

import pathlib
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
LAKE = pathlib.Path.home() / ".elan" / "bin" / "lake"

# (label, file, production text (exactly once), mutant text)
MUTANTS: list[tuple[str, str, str, str]] = [
    ("voter: discard higher reply term", "ClusterQuorum.lean",
     "max localTerm durable", "min localTerm durable"),
    ("voter: probe during active lease", "ClusterQuorum.lean",
     "verified && !active", "verified && true"),
    ("voter: copied pre-vote", "ClusterQuorum.lean",
     "verified && !active", "true && !active"),
    ("voter: copied grant", "ClusterQuorum.lean",
     "verified && decide (s.term < t)", "true && decide (s.term < t)"),
    ("voter: unverified candidate", "ClusterQuorum.lean",
     "own && decide (v ≠ c)", "true && decide (v ≠ c)"),
    ("voter: volatile grant", "ClusterQuorum.lean",
     "g.2.1 = t ∧ g.2.2 = c", "g.2.1 = t"),
    ("voter: ignore election restriction", "ClusterQuorum.lean",
     "v ≠ p → Fresh (s.atV c) (s.atV v)", "v ≠ p → True"),
    ("voter: omit index tie-break", "ClusterQuorum.lean",
     "(tip x).2 > (tip y).2", "True"),
    ("voter: require consecutive election wins", "ClusterQuorum.lean",
     "fresh : s.term < t", "fresh : s.term + 1 = t"),
    ("voter: admit regressive donor", "ClusterQuorum.lean",
     "newer : Fresh (s.atV src) (s.atV dst)) :\n      Reachable", "newer : True) :\n      Reachable"),
    ("voter: lose compacted term", "ClusterQuorum.lean",
     "l.base ++ l.wal", "l.wal"),
    ("voter: inherit old term instead of barrier", "ClusterQuorum.lean",
     "((t, (tip l.entries).2 + 1), 0)", "((s.term, (tip l.entries).2 + 1), 0)"),
    ("voter: retire before acknowledgment", "ClusterQuorum.lean",
     "(tip xs).2 ≤ archived", "True"),
    ("voter: allow conflicting retry", "ClusterQuorum.lean",
     "decide (localLog <+: incoming) ||", "true ||"),
    ("audit: omit previous commitment", "AuditSequence.lean",
     "h prev (frame p)", "h 0 (frame p)"),
    ("audit: drop length", "AuditSequence.lean",
     "p.length :: p", "p"),
    ("budget: admission allows one byte over the limit", "StoreBudgetEnvelope.lean",
     "held + more ≤ limit)", "held + more ≤ limit + 1)"),
    ("budget: a pin is charged to the dirty budget", "StoreBudgetEnvelope.lean",
     "| .pin bytes => { u with pinned := u.pinned + bytes }", "| .pin bytes => { u with dirty := u.dirty + bytes }"),
    ("budget: envelope leaves no room for clean frames", "StoreBudgetEnvelope.lean",
     "decide (e.pinned + e.dirty ≤ e.cache)", "true"),
    ("receipt: recovery reuses the previous epoch", "SealedWalReceipt.lean",
     "Step s { s with manifest := s.manifest + 1, cut", "Step s { s with manifest := s.manifest, cut"),
    ("receipt: minted before the sync completes", "SealedWalReceipt.lean",
     "(covered : i < s.synced)", "(covered : i < s.log.length)"),
    ("receipt: cut reserved before the found prefix is synced", "SealedWalReceipt.lean",
     "(settled : s.synced = s.log.length)", "(settled : True)"),
    ("receipt: a crash loses synced frames", "SealedWalReceipt.lean",
     "(keeps : s.synced ≤ k)", "(keeps : 0 ≤ k)"),
    ("reclaim: young objects are collected", "ReclamationSafety.lean",
     "(!blob.young)", "true"),
    ("reclaim: staging leases are ignored", "ReclamationSafety.lean",
     "(owed.contains chunk)", "false"),
    ("reclaim: an object the budget kept drops its chunks", "ReclamationSafety.lean",
     "let out := objectsPass live limit rest ⟨pass.spent, true⟩\n        { out with kept := blob.chunks ++ out.kept }",
     "let out := objectsPass live limit rest ⟨pass.spent, true⟩\n        out"),
    ("reclaim: the budget admits one artifact too many", "ReclamationSafety.lean",
     "decide (pass.spent + 1 ≤ limit)", "decide (pass.spent ≤ limit)"),
]


def build(project: pathlib.Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(LAKE), "build"], cwd=project, capture_output=True, text=True)


def kill(label: str, name: str, production: str, mutant: str) -> bool:
    source = (HERE / name).read_text()
    if source.count(production) != 1:
        print(f"| {label} | stale: production text occurs {source.count(production)} times |")
        return False
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / "store"
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake", "mutants.py"))
        (project / name).write_text(source.replace(production, mutant))
        result = build(project)
    errors = (result.stdout + result.stderr).count("error:")
    killed = result.returncode != 0 and errors > 0
    print(f"| {label} | {'killed' if killed else 'SURVIVED'} | {errors} |")
    return killed


def main() -> int:
    if build(HERE).returncode != 0:
        print("the unmutated project does not build", file=sys.stderr)
        return 1
    print("| Mutant | Result | Lean errors |\n|---|---|---|")
    survivors = [m[0] for m in MUTANTS if not kill(*m)]
    for label in survivors:
        print(f"survived: {label}", file=sys.stderr)
    return 1 if survivors else 0


if __name__ == "__main__":
    sys.exit(main())
