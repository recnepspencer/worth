#!/usr/bin/env python3
"""Verify every Semantic Git Verus production kernel and kill its body mutants.

Usage:
  python3 tools/verus/semantic_git_suite.py check            # every kernel, exact counts
  python3 tools/verus/semantic_git_suite.py mutants [label]  # Scenario S18 mutation gate
  python3 tools/verus/semantic_git_suite.py all

`check` runs `tools/verus/run_verus.py check <kernel> --crate-type lib` with
`--min-verified` set to the kernel's recorded count and fails on any error.

`mutants` copies a kernel's directory to a temporary directory, applies one
mutation to a production body there, and requires `run_verus.py` to refuse the
copy with Verus errors and no Rust compile error. The checkout is never edited.
"""

from __future__ import annotations

import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
RUNNER = ROOT / "tools/verus/run_verus.py"
RESULT_RE = re.compile(r"verification results::\s*(\d+)\s+verified,\s*(\d+)\s+errors")

# name -> (kernel root file, exact verified count)
KERNELS: dict[str, tuple[str, int]] = {
    "merge_algebra": ("crates/worth-merge-algebra/src/lib.rs", 165),
    "receipt_parents": ("crates/worth-relational-contracts/src/history/data/receipt_parents/kernel/mod.rs", 18),
    "history_dag": ("crates/worth-runtime-world-history-dag/src/dag/mod.rs", 61),
    "frontier_index": ("crates/worth-runtime-world/src/retention/frontier_index/kernel/mod.rs", 21),
    "protection_gate": ("crates/worth-runtime-world/src/branch/reference_cell/protection_gate/kernel/mod.rs", 5),
    "pin_table": ("workspaces/worth-store/crates/worth-store/src/pin_table_kernel/mod.rs", 16),
    "merge_session_state": ("workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/session_state/mod.rs", 6),
    "candidate_checkpoint": ("workspaces/worth-query/crates/worth-query-host/src/application_home/home_forks/candidate_checkpoint/mod.rs", 5),
    "bind_audit": ("workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/archive_readmit/bind_audit.rs", 1),
    "archive_readmit": ("workspaces/worth-query/crates/worth-query-package-archive/src/review_archive/archive_readmit.rs", 1),
    "fork_ceiling": ("workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/authorization/fork_ceiling/roster/mod.rs", 3),
    "overlay_store": ("workspaces/worth-query/crates/worth-query-host/src/application_home/environment_fork/environments/overlay_store/mod.rs", 3),
    "import_mapper": ("workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/review/import_authoring/import_mapper/mod.rs", 7),
    "classify_ancestry": ("workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/review/occurrence/ancestry/mod.rs", 5),
}

# (label, kernel, file relative to the kernel's directory, production text, mutant text)
MUTANTS: list[tuple[str, str, str, str, str]] = [
    ("M1 reconciler: counter ignores a foreign source ledger", "merge_algebra", "reconciler/counter.rs",
     "if !is_ledger(target) || !is_ledger(source) {", "if !is_ledger(target) {"),
    ("M9 reconciler: equal sides decided without comparing bytes", "merge_algebra", "reconciler/field.rs",
     "if same_image(&sides.target, &sides.source) {", "if true {"),
    ("M13 reconciler: compensation does not negate", "merge_algebra", "signed_delta.rs",
     "Sign::Positive => signed(Sign::Negative, delta.magnitude),",
     "Sign::Positive => signed(Sign::Positive, delta.magnitude),"),
    ("M14 rebac_merge_gate: emergency elevation persists", "merge_algebra", "rebac_merge_gate.rs",
     "body { carries_elevation }", "body { false }"),
    ("M15 causal_recompute: affected edge dropped", "merge_algebra", "causal_recompute.rs",
     "affected = affected || selected[parent];", "affected = affected;"),
    ("M15 conditional_node_merge: inactive arm kept", "merge_algebra", "conditional_node_merge.rs",
     "if Some(row.0) == selected {", "if true {"),
    ("M17 custody_gate: program revision ignored", "merge_algebra", "custody_gate.rs",
     "            || (target.rostered && target.rank != source.rank)\n", ""),
    ("M18 structural_merge: orphaned child kept", "merge_algebra", "structural_merge.rs",
     "        child_kept && parent_kept\n    }", "        child_kept\n    }"),
    ("Owned restoration: unresolved conflict admitted", "merge_algebra", "lifecycle_resolution.rs",
     "ready = ready && chosen;", "ready = ready;"),
    ("Owned restoration: parent indexed without a bounds check", "merge_algebra", "lifecycle_resolution.rs",
     "if child_in_range && parent_in_range {", "if child_in_range {"),
    ("M6b ScopeGate: grant not checked", "merge_algebra", "disclosure.rs",
     "while (index < declared.len() && discloses(granted, declared[index]))",
     "while (index < declared.len())"),
    ("M12a NamingMergeReplayer: split wins over amend", "merge_algebra", "naming_replay.rs",
     "            !is_target && amended,\n", "            false,\n"),
    ("ReceiptParents: self-merge admitted", "receipt_parents", "mod.rs",
     "if mainline.0 == source.0 {", "if false {"),
    ("MergeParents: duplicate parent admitted", "history_dag", "merge_parents.rs",
     "if claim.mainline == claim.source {", "if false {"),
    ("M2 lca_walker: dominated common ancestor reported", "history_dag", "lca_walker.rs",
     "if common && !newest.below_common {", "if common {"),
    ("M8 FirstParentFastForward: second-parent ancestry fast-forwards", "history_dag", "first_parent.rs",
     "} else if current == target {", "} else if true {"),
    ("FrontierIndex: pruned answer substituted", "frontier_index", "mod.rs",
     "if retained(entry) {", "if true {"),
    ("M7c ProtectionGate: stale policy epoch admitted", "protection_gate", "mod.rs",
     "if p.decided_epoch != epoch {", "if false {"),
    ("M7b ProtectionGate: forbid_delete bypassed on retirement", "protection_gate", "mod.rs",
     "GuardedMove::Retire if rules.forbid_delete =>", "GuardedMove::Retire if false =>"),
    ("WorkspaceUndo ProtectionGate: shared workspace navigation admitted", "protection_gate", "mod.rs",
     "                    || rules.share_workspace =>", "                    || false =>"),
    ("M3 PinTable: reader loan ignored on expiry", "pin_table", "transitions.rs",
     "if entry.active_reader_loans == 0 && entry.live_child_pins == 0 {",
     "if entry.live_child_pins == 0 {"),
    ("MergeSessionState: stale session revision admitted", "merge_session_state", "mod.rs",
     "if current != expected {", "if false {"),
    ("MergeSessionState: settled session moves again", "merge_session_state", "mod.rs",
     "        if matches!(phase, HomeReviewPhase::Settled | HomeReviewPhase::Cancelled) {\n            return None;",
     "        if false {\n            return None;"),
    ("M10 CandidateCheckpoint: unprepared successor selected", "candidate_checkpoint", "mod.rs",
     "if prepared && runs_target {", "if runs_target {"),
    ("M19 bind_audit: audit revision unbound", "bind_audit", "bind_audit.rs",
     "{ valid && principal && revision }", "{ valid && principal }"),
    ("M19 archive_readmit: wrong-epoch archive accepted", "archive_readmit", "archive_readmit.rs",
     "body { digest_matches && epoch_matches }", "body { digest_matches }"),
    ("ForkCeiling: forkers left out of the conjunction", "fork_ceiling", "mod.rs",
     "let total = origins + 1 + forkers;", "let total = origins + 1;"),
    ("OverlayStore: fork branch begets a production branch", "overlay_store", "mod.rs",
     "false => !source_governed,", "false => true,"),
    ("M5 ImportMapper: origin bound twice", "import_mapper", "mod.rs",
     "if table[origin as usize].is_some() {", "if false {"),
    ("classify_ancestry: undone source head missed", "classify_ancestry", "mod.rs",
     "if origin == head {\n            return true;", "if false {\n            return true;"),
]


def run_verus(target: pathlib.Path, min_verified: int) -> tuple[int, str]:
    proc = subprocess.run(
        [sys.executable, str(RUNNER), "check", str(target), "--min-verified", str(min_verified),
         "--crate-type", "lib"],
        cwd=ROOT, capture_output=True, text=True, encoding="utf-8", errors="replace",
    )
    return proc.returncode, proc.stdout + "\n" + proc.stderr


def results(output: str) -> tuple[int, int] | None:
    found = RESULT_RE.findall(output)
    return (int(found[-1][0]), int(found[-1][1])) if found else None


def check() -> bool:
    ok = True
    print("| Kernel | Root | Verified | Errors |\n|---|---|---|---|")
    for name, (target, expected) in KERNELS.items():
        code, output = run_verus(ROOT / target, expected)
        counted = results(output)
        verified, errors = counted if counted else ("-", "-")
        if code != 0 or counted is None or counted[0] != expected or counted[1] != 0:
            ok = False
            print(output, file=sys.stderr)
        print(f"| `{name}` | `{target}` | {verified} | {errors} |")
    return ok


def kill(label: str, kernel: str, relative: str, production: str, mutant: str) -> bool:
    target = ROOT / KERNELS[kernel][0]
    with tempfile.TemporaryDirectory(prefix="verus-mutant-") as scratch:
        copy = pathlib.Path(scratch) / target.parent.name
        shutil.copytree(target.parent, copy, ignore=shutil.ignore_patterns("target"))
        mutated = copy / relative
        source = mutated.read_text(encoding="utf-8")
        if source.count(production) != 1:
            print(f"{label}: production text occurs {source.count(production)} times in {relative}",
                  file=sys.stderr)
            return False
        mutated.write_text(source.replace(production, mutant), encoding="utf-8")
        code, output = run_verus(copy / target.name, 1)
    counted = results(output)
    killed = code != 0 and "error[E" not in output and counted is not None and counted[1] >= 1
    if not killed:
        print(f"{label}: survived or failed to compile\n{output}", file=sys.stderr)
    print(f"| {label} | `{kernel}` | {'killed' if killed else 'SURVIVED'} "
          f"| {counted[1] if counted else '-'} |")
    return killed


def mutants(only: str | None) -> bool:
    print("| Mutant | Kernel | Result | Verus errors |\n|---|---|---|---|")
    selected = [m for m in MUTANTS if only is None or only in m[0]]
    return bool(selected) and all([kill(*mutant) for mutant in selected])


def main(argv: list[str]) -> int:
    command = argv[1] if len(argv) > 1 else "all"
    only = argv[2] if len(argv) > 2 else None
    if command == "check":
        return 0 if check() else 1
    if command == "mutants":
        return 0 if mutants(only) else 1
    if command == "all":
        return 0 if check() & mutants(None) else 1
    print(__doc__)
    return 2


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
