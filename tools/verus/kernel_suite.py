#!/usr/bin/env python3
"""Verify every WORTH v2 Verus production kernel and kill its body mutants.

Usage:
  python3 tools/verus/kernel_suite.py check   [--kernels a,b] [--jobs N]
  python3 tools/verus/kernel_suite.py mutants [label] [--kernels a,b] [--jobs N]
  python3 tools/verus/kernel_suite.py all     [--kernels a,b] [--jobs N]

`check` runs `tools/verus/run_verus.py check <kernel> --crate-type lib` with
`--min-verified` set to the kernel's recorded count and fails on any error.

`mutants` copies a kernel's directory, with the shared `verus_macros.rs` shim it
mounts, to the same repository-relative paths under a temporary directory,
applies one mutation to a production body there, and requires `run_verus.py` to
refuse the copy with Verus errors and no Rust compile error. The checkout is
never edited. `label` keeps only the mutants whose label contains it.

`--kernels` names the kernels to check and whose mutants to kill (default
`all`); an unknown name is refused. `--jobs` runs that many Verus invocations
at once (default min(CPU count, 8)). Each invocation is independent (a kernel
in its own directory, a mutant in its own temporary copy), and rows print in
the fixed kernel and mutant order whatever finishes first.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
RUNNER = ROOT / "tools/verus/run_verus.py"
SHIM = ROOT / "tools/verus/verus_macros.rs"
RESULT_RE = re.compile(r"verification results::\s*(\d+)\s+verified,\s*(\d+)\s+errors")

# name -> (kernel root file, exact verified count)
KERNELS: dict[str, tuple[str, int]] = {
    "value_codec": ("crates/worth-value/src/codec/kernel/mod.rs", 15),
    "merge": ("crates/worth-merge/src/lib.rs", 128),
    "ptree_plan": ("crates/worth-ptree/src/kernel/mod.rs", 33),
    "signal": ("crates/worth-signal/src/kernel/mod.rs", 47),
    "store": ("crates/worth-store/src/kernel/mod.rs", 55),
    "relational": ("crates/worth-relational/src/kernel/mod.rs", 43),
    "exec": ("crates/worth-exec/src/kernel/mod.rs", 40),
    "authz": ("crates/worth-authz/src/kernel/mod.rs", 32),
    "query_host": ("crates/worth-query-host/src/kernel/mod.rs", 10),
}

# (label, kernel, file relative to the kernel's directory, production text, mutant text)
MUTANTS: list[tuple[str, str, str, str, str]] = [
    ("codec: span end overflows past the input", "value_codec", "mod.rs",
     "if at <= total && length <= total - at {", "if at <= total {"),
    ("codec: forged count admitted beyond the remaining bytes", "value_codec", "mod.rs",
     "Some(admitted) if admitted <= limit => Some(admitted),", "Some(admitted) => Some(admitted),"),
    ("codec: forged count preallocates without a ceiling", "value_codec", "mod.rs",
     "if count < PREALLOCATION_LIMIT { count }", "if true { count }"),
    ("codec: non-canonical bool byte admitted", "value_codec", "mod.rs",
     "            _ => None,\n        }\n    }\n}", "            _ => Some(true),\n        }\n    }\n}"),
    ("merge: counter ignores a foreign source ledger", "merge", "algebra/reconciler/counter.rs",
     "if !is_ledger(target) || !is_ledger(source) {", "if !is_ledger(target) {"),
    ("merge: equal sides decided without comparing bytes", "merge", "algebra/reconciler/field.rs",
     "if same_image(&sides.target, &sides.source) {", "if true {"),
    ("merge: revert of a commit that sent an external effect admitted", "merge",
     "algebra/custody_gate.rs", "if reverting && sent_external_effect {", "if false {"),
    ("merge: one-sided lineage change conflicts with an amend-free side", "merge",
     "algebra/naming.rs", "|| (source_lineage && target_amend)\n        {", "|| source_lineage\n        {"),
    ("history: successor generation ignores a newer source", "merge", "history/merge_parents.rs",
     "Some(source) => if source > mainline { source } else { mainline },",
     "Some(_) => mainline,"),
    ("history: dominated common ancestor reported", "merge", "history/lca_walker.rs",
     "if common && !newest.below_common {", "if common {"),
    ("history: second-parent ancestry fast-forwards", "merge", "history/first_parent.rs",
     "} else if current == target {", "} else if true {"),
    ("ptree: short runs cut into zero nodes", "ptree_plan", "mod.rs",
     "let chunks = n / MAX_WIDTH + if n % MAX_WIDTH == 0 { 0 } else { 1 };", "let chunks = n / MAX_WIDTH;"),
    ("ptree: remainder spread past the run", "ptree_plan", "mod.rs",
     "n / chunks + if index < n % chunks { 1 } else { 0 }", "n / chunks + 1"),
    ("ptree: height ceiling one level short", "ptree_plan", "mod.rs",
     "while (rest > 0)", "while (rest > 1)"),
    ("ptree: newest stamp loses to an older one", "ptree_plan", "mod.rs",
     "    body {\n        match (left, right) {\n            (Some(a), Some(b)) => Some(if a >= b { a } else { b }),",
     "    body {\n        match (left, right) {\n            (Some(a), Some(b)) => Some(if a >= b { b } else { a }),"),
    ("ptree: entry counts wrap instead of saturating", "ptree_plan", "mod.rs",
     "left.saturating_add(right)", "left.wrapping_add(right)"),
    ("ptree: decoded node wider than a node admitted", "ptree_plan", "mod.rs",
     "        1 <= width && width <= MAX_WIDTH\n", "        1 <= width\n"),
    ("signal: marked dependent entered twice", "signal", "cone.rs",
     "if !marks.flag(target) {", "if true {"),
    ("signal: repeated seed entered twice", "signal", "cone.rs",
     "if !marks.flag(seed) {", "if true {"),
    ("signal: followed edge left out of the fuel", "signal", "cone.rs",
     "edges += 1;", "edges += 0;"),
    ("signal: subscribed node owed no callback", "signal", "cone.rs",
     "if subscribed.flag(node) {", "if false {"),
    ("signal: paged read takes the wrong page", "signal", "paged.rs",
     "match table.get(at % TABLE / PAGE) {", "match table.get(at % PAGE) {"),
    ("signal: paged read takes the wrong table", "signal", "paged.rs",
     "match entries.tables.get(at / TABLE) {\n            Some(table)",
     "match entries.tables.get(at % TABLE) {\n            Some(table)"),
    ("signal: cone walk skips an edge out of a node", "signal", "cone.rs",
     "let target = paged_at(out, edge);", "let target = paged_at(out, 0);"),
    ("signal: paged dependent read takes the wrong page", "signal", "paged.rs",
     "match pages.get(at % TABLE / PAGE) {", "match pages.get(at % PAGE) {"),
    ("signal: cone walk stops before a node's last dependent", "signal", "cone.rs",
     "if edge < paged_len(out) {", "if edge + 1 < paged_len(out) {"),
    ("signal: row write to a consumed aspect holds", "signal", "check.rs",
     "!*presence_changed && *consumed & *written == 0", "!*presence_changed"),
    ("signal: tolerance hides an exact change", "signal", "check.rs",
     "Stamps { exact: now, tolerant: previous.tolerant }",
     "Stamps { exact: previous.exact, tolerant: previous.tolerant }"),
    ("signal: full ring publishes without evicting", "signal", "window.rs",
     "let evicts = ring.next - ring.oldest == ring.capacity;", "let evicts = false;"),
    ("signal: lagging reader told it missed nothing", "signal", "window.rs",
     "Catchup { missed: ring.oldest - cursor, resume: ring.oldest }", "Catchup { missed: 0, resume: ring.oldest }"),
    ("signal: eager node in a vacated lazy slot listed from the log", "signal", "marks.rs",
     "    body {\n        mark.marked && !mark.eager\n    }", "    body {\n        mark.marked\n    }"),
    ("signal: clearing a lazy mark keeps the lazy count", "signal", "marks.rs",
     "lazy: if lazy { counts.lazy - 1 } else { counts.lazy },", "lazy: counts.lazy,"),
    ("signal: clearing a mark keeps the marked count", "signal", "marks.rs",
     "marked: counts.marked - 1,", "marked: counts.marked,"),
    ("signal: raising an eager mark counts it lazy", "signal", "marks.rs",
     "lazy: if lazy { counts.lazy + 1 } else { counts.lazy },", "lazy: counts.lazy + 1,"),
    ("signal: raising an eager mark logs it", "signal", "marks.rs",
     "logs: lazy && marked && changed,", "logs: marked && changed,"),
    ("signal: clearing a lazy mark skips the log bound", "signal", "marks.rs",
     "rebound: lazy && changed,", "rebound: lazy && marked && changed,"),
    ("signal: has_marked misses an eager mark", "signal", "marks.rs",
     "let any = counts.marked > 0;", "let any = counts.lazy > 0;"),
    ("signal: a reused slot keeps its old settlement", "signal", "marks.rs",
     "let next = Mark { marked: mark.marked, eager };", "let next = Mark { marked: mark.marked, eager: mark.eager };"),
    ("signal: lazy log compacted at its bound", "signal", "marks.rs",
     "} else if logged > 2 * lazy + PAGE {", "} else if logged >= 2 * lazy + PAGE {"),
    ("signal: lazy log emptied with a lazy mark raised", "signal", "marks.rs",
     "if lazy == 0 {\n            LogBound::Empty", "if lazy <= 1 {\n            LogBound::Empty"),
    ("signal: unlinking the last reader re-places it", "signal", "swap_remove.rs",
     "moves: place != last", "moves: true"),
    ("signal: the moved last reader keeps its old place", "signal", "swap_remove.rs",
     "moves: place != last", "moves: false"),
    ("signal: swap-remove takes the reader before the last", "signal", "swap_remove.rs",
     "let last = len - 1;", "let last = if len > 1 { len - 2 } else { 0 };"),
    ("store: CLOCK second lap evicts a pinned frame", "store", "clock_probe.rs",
     "        if !pinned {\n            return ClockProbe", "        if true {\n            return ClockProbe"),
    ("store: CLOCK first lap evicts a pinned frame", "store", "clock_probe.rs",
     "        if !entry.pinned {\n            if entry.referenced {", "        if true {\n            if entry.referenced {"),
    ("store: slot reused while its writeback is in flight", "store", "generation_guard.rs",
     "        if overlaps {", "        if false {"),
    ("store: slot reused at a generation already seen", "store", "generation_guard.rs",
     "entry.generation >= next {", "entry.generation > next {"),
    ("store: slot reused before retirement completed", "store", "generation_guard.rs",
     "let admits = matches!(barrier, ReuseBarrier::CompletedRetirement);", "let admits = true;"),
    ("store: WAL segment holding a record past the cutoff retired", "store", "journal_chunks.rs",
     "u128::from(firsts.get(count + 1).copied().unwrap_or(u64::MAX)) <= u128::from(cutoff) + 1)",
     "u128::from(firsts.get(count + 1).copied().unwrap_or(u64::MAX)) <= u128::from(cutoff) + 2)"),
    ("store: WAL frame span runs past the bytes", "store", "wal_scan.rs",
     "            && payload_bytes <= total - at - FRAME_HEADER_BYTES\n", ""),
    ("store: reclamation ignores a staging obligation", "store", "reclamation.rs",
     "} else if !candidate_disjoint(candidate, obligations) {", "} else if false {"),
    ("store: reclamation pass overruns its byte budget", "store", "reclamation.rs",
     "            && next_bytes <= budget.max_bytes - selected_bytes\n", ""),
    ("store: pin expires with a reader loan in flight", "store", "pin_transitions.rs",
     "if entry.active_reader_loans == 0 && entry.live_child_pins == 0 {", "if entry.live_child_pins == 0 {"),
    ("store: protecting pin forgotten", "store", "pin_table.rs",
     "if !expired {", "if false {"),
    ("relational: a changed newest stamp under an equal count admitted", "relational", "admission.rs",
     "if d.seen_count != d.now_count || d.seen_newest != d.now_newest {", "if d.seen_count != d.now_count {"),
    ("relational: a rewound branch admitted", "relational", "admission.rs",
     "        if rewound {\n            return Verdict::Rewound;", "        if false {\n            return Verdict::Rewound;"),
    ("relational: deltas sharing a key called disjoint", "relational", "admission.rs",
     "        if left_key == right_key {\n            return false;", "        if left_key == right_key {\n            l += 1;"),
    ("relational: owned child left behind by its deleted parent", "relational", "cascade.rs",
     "EdgeRule::Owned => !from_deleted || to_deleted,", "EdgeRule::Owned => true,"),
    ("relational: blocked target deleted without its source", "relational", "cascade.rs",
     "EdgeRule::Block => !to_deleted || from_deleted,", "EdgeRule::Block => !to_deleted,"),
    ("relational: a key issued before the watermark run again", "relational", "idempotency.rs",
     "Some(mark) if retires(issued, mark) => KeyAdmission::Unknown,", "Some(mark) if false => KeyAdmission::Unknown,"),
    ("relational: a key with a receipt run again", "relational", "idempotency.rs",
     "        if receipt {\n            KeyAdmission::Answer", "        if false {\n            KeyAdmission::Answer"),
    ("relational: an unbounded key retired at the top watermark", "relational", "idempotency.rs",
     "    body {\n        issued < mark\n    }", "    body {\n        issued <= mark\n    }"),
    ("relational: the retention watermark falls", "relational", "idempotency.rs",
     "Some(old) if old > before => old,", "Some(old) if false => old,"),
    ("relational: a still-uncertain report rewrites an uncertain effect", "relational", "idempotency.rs",
     "            (Standing::Uncertain, ReconcileOutcome::StillUncertain)\n            | (Standing::Completed, ReconcileOutcome::Confirmed)",
     "            (Standing::Completed, ReconcileOutcome::Confirmed)"),
    ("relational: a still-uncertain report resends a sent effect", "relational", "idempotency.rs",
     "(_, ReconcileOutcome::StillUncertain) => Reconciled::Hold,", "(_, ReconcileOutcome::StillUncertain) => Reconciled::Resend,"),
    ("relational: a report moves a settled effect", "relational", "idempotency.rs",
     "            (Standing::Completed, _) | (Standing::Failed, _) | (Standing::Cancelled, _) => {",
     "            (Standing::Completed, _) | (Standing::Failed, _) => {"),
    ("query_host: a posture move held back by the watch policy", "query_host", "pacer_kernel.rs",
     "if first || retry || posture_moved {", "if first || retry {"),
    ("query_host: a discarded page not retried at once", "query_host", "pacer_kernel.rs",
     "if first || retry || posture_moved {", "if first || posture_moved {"),
    ("query_host: a page evaluated under a moved posture delivered", "query_host", "pacer_kernel.rs",
     "        if !held {\n            PageAdmission::Reevaluate\n        } else if repeats {",
     "        if repeats {"),
    ("query_host: a paced poll drops its change", "query_host", "pacer_kernel.rs",
     "PollPlan::Paced { changed }", "PollPlan::Paced { changed: false }"),
    ("query_host: a sensitive source folded down to open", "query_host", "producer_policy_kernel.rs",
     "(Disclosure::Sensitive, _) | (_, Disclosure::Sensitive) => Disclosure::Sensitive,",
     "(Disclosure::Sensitive, _) => Disclosure::Sensitive,\n            (_, Disclosure::Sensitive) => Disclosure::Open,"),
    ("query_host: a secret source folded down", "query_host", "producer_policy_kernel.rs",
     "(Disclosure::Secret, _) | (_, Disclosure::Secret) => Disclosure::Secret,",
     "(Disclosure::Secret, _) => Disclosure::Secret,\n            (_, Disclosure::Secret) => Disclosure::Sensitive,"),
    ("query_host: the fold skips the last source", "query_host", "producer_policy_kernel.rs",
     "while (at < policies.len())", "while (at + 1 < policies.len())"),
    ("query_host: a secret source feeds a derived output", "query_host", "producer_policy_kernel.rs",
     "Disclosure::Secret => Feed::Refuse,", "Disclosure::Secret => Feed::Admit(Disclosure::Sensitive),"),
    ("relational: mint order lists a node twice", "relational", "mint_order.rs",
     "if v >= n || position.get(v).copied().unwrap_or(0) != n {", "if v >= n {"),
    ("relational: mint order places a target beside its source", "relational", "mint_order.rs",
     "if source_at >= target_at {", "if source_at > target_at {"),
    ("relational: mint order work exceeds V + E", "relational", "mint_order.rs",
     "fuel += 1 + u64::try_from(followed).unwrap_or(0);", "fuel += 2 + u64::try_from(followed).unwrap_or(0);"),
    ("exec: nested ceiling narrowed from the remaining balance", "exec", "ceiling.rs",
     "(tighter(outer, ceiling), tighter(left, ceiling))", "(tighter(left, ceiling), tighter(left, ceiling))"),
    ("exec: narrowing keeps the looser ceiling", "exec", "ceiling.rs",
     "Some(if inner < outer { inner } else { outer })", "Some(if inner < outer { outer } else { inner })"),
    ("exec: a missing ceiling drops the other's", "exec", "ceiling.rs",
     "(Some(ceiling), None) | (None, Some(ceiling)) => Some(ceiling),",
     "(Some(ceiling), None) | (None, Some(ceiling)) => None,"),
    ("exec: a debit leaves the balance unchanged", "exec", "ceiling.rs",
     "Some(ceiling) => Some(ceiling.saturating_sub(spent)),", "Some(ceiling) => Some(ceiling),"),
    ("exec: a spend equal to the ceiling refused", "exec", "ceiling.rs",
     "Some(ceiling) => spent <= ceiling,", "Some(ceiling) => spent < ceiling,"),
    ("exec: admission ignores what is already held", "exec", "ceiling.rs",
     "held <= ceiling && more <= ceiling - held", "more <= ceiling"),
    ("exec: admission sums with wrapping", "exec", "ceiling.rs",
     "held <= ceiling && more <= ceiling - held", "held.wrapping_add(more) <= ceiling"),
    ("exec: ledger sum wraps instead of saturating", "exec", "ceiling.rs",
     "total.saturating_add(more)", "total.wrapping_add(more)"),
    ("exec: a later stop overwrites the latched first", "exec", "latch.rs",
     "Some(first) => (Some(first), first),", "Some(_) => (Some(stop), stop),"),
    ("exec: a piece that saw no stop unlatches", "exec", "latch.rs",
     "None => (held, None),", "None => (None, None),"),
    ("exec: a settled stop answers itself, not the first", "exec", "latch.rs",
     "(held, Some(first))", "(held, Some(stop))"),
    ("exec: treap priorities tie both ways", "exec", "treap.rs",
     "    body {\n        priority > other || (priority == other && key_greater)",
     "    body {\n        priority >= other"),
    ("exec: treap subtree count drops the node", "exec", "treap.rs",
     "    body {\n        left + 1 + right", "    body {\n        left + right"),
    ("exec: treap pass hangs a key above one that outranks it", "exec", "cartesian.rs",
     "!outranks(top_priority, at_priority, top > at)", "outranks(top_priority, at_priority, top > at)"),
    ("exec: treap tie broken toward the lesser key", "exec", "cartesian.rs",
     "top_priority, at_priority, top > at)", "top_priority, at_priority, top < at)"),
    ("exec: treap pass hangs a right child on the left", "exec", "cartesian.rs",
     "if let Some(slot) = right.get_mut(top) {", "if let Some(slot) = left.get_mut(top) {"),
    ("exec: treap pass drops a left child", "exec", "cartesian.rs",
     "*slot = below;", "*slot = None;"),
    ("authz: composition charges nothing for the entity itself", "authz", "budget.rs",
     "if budget >= 1 { Some(1) } else { None }", "if budget >= 1 { Some(0) } else { None }"),
    ("authz: a zero budget composes", "authz", "budget.rs",
     "if budget >= 1 { Some(1) } else { None }", "if true { Some(1) } else { None }"),
    ("authz: a cost filling the budget exactly refused", "authz", "budget.rs",
     "if cost <= budget - charged {", "if cost < budget - charged {"),
    ("authz: a charge ignores what is already charged", "authz", "budget.rs",
     "if cost <= budget - charged {", "if cost <= budget {"),
    ("authz: a charge saturates past a maximal budget", "authz", "budget.rs",
     "if cost <= budget - charged { Some(charged + cost) } else { None }",
     "if charged.saturating_add(cost) <= budget { Some(charged.saturating_add(cost)) } else { None }"),
    ("authz: a composed tally drops a parent's deny", "authz", "tally.rs",
     "deny: rights_union(a.deny, b.deny),", "deny: a.deny,"),
    ("authz: a composed tally drops a conflict", "authz", "tally.rs",
     "conflict: rights_union(a.conflict, b.conflict),", "conflict: b.conflict,"),
    ("authz: a rights union intersects domain abilities", "authz", "rights.rs",
     "custom: a.custom | b.custom", "custom: a.custom & b.custom"),
    ("authz: a set of domain abilities called empty", "authz", "rights.rs",
     "let empty = rights.builtin == 0 && rights.custom == 0;", "let empty = rights.builtin == 0;"),
    ("authz: a secret released for revealing without reveal", "authz", "field.rs",
     "revealable: may_reveal, sealed: !may_reveal", "revealable: true, sealed: !may_reveal"),
    ("authz: a secret without reveal left unsealed", "authz", "field.rs",
     "revealable: may_reveal, sealed: !may_reveal", "revealable: may_reveal, sealed: false"),
    ("authz: a sensitive field disclosed without read-sensitive", "authz", "field.rs",
     "FieldBits { disclosed: read_sensitive,", "FieldBits { disclosed: true,"),
    ("authz: a sealed secret's field access observed", "authz", "field.rs",
     "} else if bits.sealed {\n            FieldAccess::Sealed", "} else if false {\n            FieldAccess::Sealed"),
    ("authz: a hidden row's field access observed", "authz", "field.rs",
     "if !visible || !bits.disclosed {", "if !bits.disclosed {"),
    ("authz: a revealable secret's field access observed as plain", "authz", "field.rs",
     "} else if bits.revealable {\n            FieldAccess::Revealable", "} else if false {\n            FieldAccess::Revealable"),
    ("authz: a sealed secret projected as revealable", "authz", "field.rs",
     "} else if matches!(access, FieldAccess::Revealable) {", "} else if !matches!(access, FieldAccess::Withheld) {"),
    ("authz: an undisclosed field projected", "authz", "field.rs",
     "if matches!(access, FieldAccess::Withheld) {\n            FieldView::Withheld", "if false {\n            FieldView::Withheld"),
    ("authz: a field not observed projected as its plain value", "authz", "field.rs",
     "} else if matches!(access, FieldAccess::Observed) {\n            FieldView::Plain", "} else if true {\n            FieldView::Plain"),
    ("authz: a secret field's plain value projected as a secret", "authz", "field.rs",
     "if !sealed_value {\n                FieldView::Unsealed", "if false {\n                FieldView::Unsealed"),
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


def default_jobs() -> int:
    return min(os.cpu_count() or 4, 8)


def selected_kernels(names: str) -> list[str]:
    """The kernels a `--kernels` list names, in suite order; unknown names are refused."""
    if names.strip() == "all":
        return list(KERNELS)
    requested = [name.strip() for name in names.split(",") if name.strip()]
    unknown = sorted(set(requested) - set(KERNELS))
    if not requested or unknown:
        raise SystemExit(f"ERROR: unknown Verus kernel(s) {unknown or [names]}; "
                         f"known: {', '.join(KERNELS)} (or `all`)")
    return [name for name in KERNELS if name in requested]


def check(kernels: list[str], jobs: int) -> bool:
    def verify(name: str) -> tuple[str, int, str]:
        target, expected = KERNELS[name]
        code, output = run_verus(ROOT / target, expected)
        return name, code, output

    ok = True
    total = 0
    print("| Kernel | Root | Verified | Errors |\n|---|---|---|---|")
    with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as pool:
        for name, code, output in pool.map(verify, kernels):
            target, expected = KERNELS[name]
            counted = results(output)
            verified, errors = counted if counted else ("-", "-")
            if code != 0 or counted is None or counted[0] != expected or counted[1] != 0:
                ok = False
                print(output, file=sys.stderr)
            else:
                total += expected
            print(f"| `{name}` | `{target}` | {verified} | {errors} |", flush=True)
    print(f"\n{total} verified across {len(kernels)} kernel(s), "
          f"{'0 errors' if ok else 'FAILED'}", flush=True)
    return ok


def kill(label: str, kernel: str, relative: str, production: str, mutant: str) -> tuple[bool, str, str]:
    """Runs one mutant; returns whether it died, its table row and its diagnostic."""
    target = ROOT / KERNELS[kernel][0]
    with tempfile.TemporaryDirectory(prefix="verus-mutant-") as scratch:
        copy = pathlib.Path(scratch) / target.parent.relative_to(ROOT)
        shutil.copytree(target.parent, copy, ignore=shutil.ignore_patterns("target"))
        shim = pathlib.Path(scratch) / SHIM.relative_to(ROOT)
        shim.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(SHIM, shim)
        mutated = copy / relative
        source = mutated.read_text(encoding="utf-8")
        if source.count(production) != 1:
            diagnostic = f"{label}: production text occurs {source.count(production)} times in {relative}"
            return False, f"| {label} | `{kernel}` | ANCHOR MISSING | - |", diagnostic
        mutated.write_text(source.replace(production, mutant), encoding="utf-8")
        code, output = run_verus(copy / target.name, 1)
    counted = results(output)
    killed = code != 0 and "error[E" not in output and counted is not None and counted[1] >= 1
    row = (f"| {label} | `{kernel}` | {'killed' if killed else 'SURVIVED'} "
           f"| {counted[1] if counted else '-'} |")
    return killed, row, "" if killed else f"{label}: survived or failed to compile\n{output}"


def mutants(kernels: list[str], only: str | None, jobs: int) -> bool:
    print("| Mutant | Kernel | Result | Verus errors |\n|---|---|---|---|")
    selected = [m for m in MUTANTS if m[1] in kernels and (only is None or only in m[0])]
    killed = 0
    with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as pool:
        for died, row, diagnostic in pool.map(lambda mutant: kill(*mutant), selected):
            if diagnostic:
                print(diagnostic, file=sys.stderr)
            killed += died
            print(row, flush=True)
    survived = len(selected) - killed
    print(f"\n{killed}/{len(selected)} mutants killed, {survived} survived", flush=True)
    return bool(selected) and survived == 0


def parse_options(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("command", nargs="?", default="all", choices=["check", "mutants", "all"])
    parser.add_argument("label", nargs="?", help="mutants only: keep labels containing this text")
    parser.add_argument("--kernels", default="all", help="comma-separated kernel names, or `all`")
    parser.add_argument("--jobs", type=int, default=default_jobs(), help="parallel Verus invocations")
    options = parser.parse_args(argv[1:])
    if options.jobs < 1:
        parser.error("--jobs must be at least 1")
    if options.label is not None and options.command != "mutants":
        parser.error("a mutant label is accepted only by `mutants`")
    return options


def main(argv: list[str]) -> int:
    options = parse_options(argv)
    kernels = selected_kernels(options.kernels)
    if options.command == "check":
        return 0 if check(kernels, options.jobs) else 1
    if options.command == "mutants":
        return 0 if mutants(kernels, options.label, options.jobs) else 1
    return 0 if check(kernels, options.jobs) & mutants(kernels, None, options.jobs) else 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
