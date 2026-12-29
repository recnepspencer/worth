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
    ("budget: fixed shard count", "StoreBudgetEnvelope.lean",
     "min 64 (max 4 (cache / 4194304))", "16"),
    ("budget: admission allows one byte over the limit", "StoreBudgetEnvelope.lean",
     "held + more ≤ limit)", "held + more ≤ limit + 1)"),
    ("budget: decoded nodes are admitted beside a full cache", "StoreBudgetEnvelope.lean",
     "| .decoded bytes => (u.resident + u.decoded, bytes, e.cache)", "| .decoded bytes => (u.decoded, bytes, e.cache)"),
    ("budget: a pin is charged to the dirty budget", "StoreBudgetEnvelope.lean",
     "| .pin bytes => { u with pinned := u.pinned + bytes }", "| .pin bytes => { u with dirty := u.dirty + bytes }"),
    ("budget: envelope leaves no room for clean frames", "StoreBudgetEnvelope.lean",
     "decide (e.pinned + e.dirty ≤ e.cache)", "true"),
    ("receipt: recovery reuses the previous epoch", "SealedWalModel.lean",
     "Step s { s with manifest := s.manifest + 1, cut", "Step s { s with manifest := s.manifest, cut"),
    ("receipt: minted before the sync completes", "SealedWalModel.lean",
     "(covered : i < s.synced)", "(covered : i < s.log.length)"),
    ("receipt: cut reserved before the found prefix is synced", "SealedWalModel.lean",
     "(settled : s.synced = s.log.length)", "(settled : True)"),
    ("receipt: a crash loses synced frames", "SealedWalModel.lean",
     "(keeps : s.synced ≤ k)", "(keeps : 0 ≤ k)"),
    ("receipt: a clean reader serves in the published epoch", "SealedWalModel.lean",
     "Step s { s with phase := .reading }", "Step s { s with phase := .serving s.manifest }"),
    ("receipt: a reader reports the published epoch", "SealedWalReceipt.lean",
     "| .reading => s.manifest + 1", "| .reading => s.manifest"),
    ("receipt: a chunked record is receipted before its End chunk", "SealedWalModel.lean",
     "Step s { s with pending := some { p with received := p.received + 1 } }",
     "Step s { s with pending := some { p with received := p.received + 1 },\n                      receipts := s.receipts ++ [p.stamp] }"),
    ("receipt: a crash commits the chunked record in flight", "SealedWalModel.lean",
     "Step s { s with phase := .down, log := s.log.take k, pending := none }",
     "Step s { s with phase := .down, log := s.log.take k ++ s.pending.toList.map (·.stamp),\n                      pending := none }"),
    ("receipt: an End chunk lands before every chunk is received", "SealedWalModel.lean",
     "(last : p.received + 1 = p.total)", "(last : p.received + 1 ≤ p.total)"),
    ("receipt: the pre-Begin prefix recovered whole without being durable",
     "SealedWalChunkedRecovery.lean",
     "(durable : s.synced = s.log.length)", "(durable : True)"),
    ("receipt: a step that lands the End counted in flight", "SealedWalChunkedRecovery.lean",
     "Step t u → u.pending ≠ none → InFlight s u", "Step t u → True → InFlight s u"),
    ("reclaim: young objects are collected", "ReclamationSafety.lean",
     "(!blob.young)", "true"),
    ("reclaim: staging leases are ignored", "ReclamationSafety.lean",
     "(owed.contains chunk)", "false"),
    ("reclaim: an object the budget kept drops its chunks", "ReclamationSafety.lean",
     "let out := objectsPass live limit rest ⟨pass.spent, true⟩\n        { out with kept := blob.chunks ++ out.kept }",
     "let out := objectsPass live limit rest ⟨pass.spent, true⟩\n        out"),
    ("reclaim: the budget admits one artifact too many", "ReclamationSafety.lean",
     "decide (pass.spent + 1 ≤ limit)", "decide (pass.spent ≤ limit)"),
    ("live: a blob value holds nothing", "BlobLiveSet.lean",
     "  | .blob id => some id\n  | .bool", "  | .blob _ => none\n  | .bool"),
    ("live: an undone commit is not a root", "BlobLiveSet.lean",
     "fun b => b.head :: b.redo.toList", "fun b => [b.head]"),
    ("live: a branch head is not a root", "BlobLiveSet.lean",
     "fun b => b.head :: b.redo.toList", "fun b => b.redo.toList"),
    ("live: a tag is not a root", "BlobLiveSet.lean",
     "  | .tag commit => some commit\n", "  | .tag _ => none\n"),
    ("live: a held snapshot is not a root", "BlobLiveSet.lean",
     "++ h.pins.filterMap (·.commit) ++", "++"),
    ("live: a held snapshot's records are dropped", "BlobLiveSet.lean",
     "h.home.flatMap HomeRow.held ++ h.pins.flatMap (·.records.flatMap held) ++",
     "h.home.flatMap HomeRow.held ++"),
    ("live: home rows hold nothing", "BlobLiveSet.lean",
     "  h.home.flatMap HomeRow.held ++ h.pins", "  h.pins"),
    ("live: an unfinished commit is not a root", "BlobLiveSet.lean",
     "fun s => s.commit.toList ++ s.home.filterMap HomeRow.tagged",
     "fun s => s.home.filterMap HomeRow.tagged"),
    ("live: an unfinished effect holds nothing", "BlobLiveSet.lean",
     "fun s => s.home.flatMap HomeRow.held ++ s.effects", "fun s => s.home.flatMap HomeRow.held"),
    ("live: the walk stops at the heads", "BlobLiveSet.lean",
     "walk g fuel (node.parents ++ tips)", "walk g fuel tips"),
    ("live: the walk skips a merge's second parent", "BlobLiveSet.lean",
     "walk g fuel (node.parents ++ tips)", "walk g fuel (node.parents.take 1 ++ tips)"),
    ("live: a missing commit is skipped", "BlobLiveSet.lean",
     "    match g commit with\n    | none => none", "    match g commit with\n    | none => walk g fuel tips reach"),
    ("live: everything stored is kept", "BlobLiveSet.lean",
     "(walk h.graph fuel (tips h) ⟨[], direct h⟩)", "(walk h.graph fuel (tips h) ⟨[], List.range 99⟩)"),
    ("live: a long bytes field holds nothing", "BlobLiveSet.lean",
     "  | .spilledBytes id => some id\n", "  | .spilledBytes _ => none\n"),
    ("live: a long text field holds nothing", "BlobLiveSet.lean",
     "  | .spilledText id => some id\n", "  | .spilledText _ => none\n"),
    ("live: the walk skips what a commit settled", "BlobLiveSet.lean",
     "writesHeld node.writes ++ node.derivedDelta.flatMap held", "writesHeld node.writes"),
    ("live: a head's derived state is dropped", "BlobLiveSet.lean",
     " ++\n    h.branches.flatMap (·.coldParts.flatMap held)", ""),
    ("spill: a field is classified at seal, not as it is put", "SpillEqualitySeam.lean",
     "(v : Logical) : Stored := classify limit hash v", "(v : Logical) : Stored := .inline v"),
    ("spill: the tiebreak tells a resident field from a cold one", "SpillEqualitySeam.lean",
     "(field : Stored) : Nat := key (image field)",
     "(field : Stored) : Nat :=\n  match field with\n  | .resident _ _ _ _ => key (image field) + 1\n"
     "  | _ => key (image field)"),
    ("spill: a field is read in full before its verdict", "SpillDisclosureSeam.lean",
     "  | .withheld => (some .withheld, [])\n  | .sealed => (some .sealed, [])",
     "  | .withheld => ((materialize store field).1.map fun _ => .withheld, (materialize store field).2)\n"
     "  | .sealed => ((materialize store field).1.map fun _ => .sealed, (materialize store field).2)"),
    ("cow: stage index root before dirty blocks sync", "CowIndexRecovery.lean",
     "(synced : allSynced s.syncedBlocks p.nextPtrs)",
     "(synced : allSynced s.arena.length p.nextPtrs)"),
    ("cow: overwrite block in place instead of appending CoW block", "CowIndexRecovery.lean",
     "arena := s.arena ++ [⟨group, value⟩]",
     "arena := s.arena.set 0 ⟨group, value⟩"),
    ("cow: syncBlocks advances past arena length", "CowIndexRecovery.lean",
     "CowStep s { s with syncedBlocks := s.arena.length }",
     "CowStep s { s with syncedBlocks := s.arena.length + 1 }"),
    ("replica: retire WAL ahead of continuity base", "CowIndexRecovery.lean",
     "walFirst := s.durable + 1",
     "walFirst := s.durable + 2"),
    ("replica: double manifest write per imported record", "CowIndexRecovery.lean",
     "{ s with durable := s.walTip, manifestWrites := s.manifestWrites + 1 }",
     "{ s with durable := s.walTip, manifestWrites := s.manifestWrites + 2 }"),
    ("replica: crash drops durable WAL tip below durable manifest", "CowIndexRecovery.lean",
     "def replicaCrashRecover (s : ReplicaState) : ReplicaState :=\n  { s with walTip := s.durable }",
     "def replicaCrashRecover (s : ReplicaState) : ReplicaState :=\n  { s with walTip := s.base }"),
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
