"""Exercise the CI selector and compare sharded calls with the unfiltered suites."""
from collections import Counter
import io
import os
import re
import subprocess
import sys
import unittest
from unittest.mock import patch

import proof_scope as scope

sys.path.insert(0, str(scope.ROOT / "tools/quint"))
import run_batch


class ProofScope(unittest.TestCase):
    def test_only_appending_registrations_can_narrow_selector_changes(self):
        old = 'QUINT_PARTS: dict = {"store": ("one",)}\n'
        added = 'QUINT_PARTS: dict = {"store": ("one", "two")}\n'
        self.assertEqual(scope.registrations_only(old, added), ["store"])
        for change in [added + "def select(): pass", added.replace("one", "other"), ""]:
            self.assertIsNone(scope.registrations_only(old, change))
        self.assertIsNone(scope.registrations_only(added, old))
        selector = "tools/proof_scope.py"
        versions = [subprocess.CompletedProcess([], 0, stdout=src) for src in (old, added)]
        with patch.object(subprocess, "run", side_effect=versions):
            self.assertEqual(scope.select_diff([selector, "proofs/lean/merge_candidate/mutants.py"],
                                               "base", "head"), (["merge_candidate"], [], ["store"]))
        self.assertEqual(scope.select(["tools/proof_scope.py"]), scope.select(None))
        self.assertEqual(scope.select([scope.WORKFLOW_INPUTS[0]], ("store",)), scope.select(None))

    def test_scoped_edits_keep_cross_project_and_rust_triggers(self):
        self.assertEqual(scope.select(["README.md"]), ([], [], []))
        self.assertEqual(scope.select(["proofs/lean/merge_candidate/mutants.py"]),
                         (["merge_candidate"], [], []))
        self.assertIn("HostSoundness", scope.select([scope.MEMO_SELECTION_INPUTS[0]])[0])
        split = "crates/worth-relational/src/kernel/split_lineage.rs"
        self.assertEqual(scope.select([split])[2], ["relational split-lineage"])
        for project in scope.lean_projects():
            for source in scope.composition_sources(project):
                self.assertIn(project, scope.select([source.relative_to(scope.ROOT).as_posix()])[0])

    def test_candidate_identity_and_signed_recovery_follow_their_rust_seams(self):
        for path in ("crates/worth-query-host/src/write/preview.rs",
                     "crates/worth-query-open/tests/suite/preview_publish.rs"):
            self.assertIn("merge_candidate", scope.select([path])[0], path)
        for path in ("crates/worth-query-host/src/session/signed.rs",
                     "crates/worth-home/src/signed.rs",
                     "crates/worth-home/tests/suite/signed_merge.rs",
                     "crates/worth-home/tests/suite/signed_merge/trace.rs",
                     "crates/worth-query-open/tests/suite/approved_publication/signed_merge.rs"):
            lean, _, quint = scope.select([path])
            self.assertIn("merge_candidate", lean, path)
            self.assertIn("relational", quint, path)

    def test_recorded_watch_routes_and_retry_select_their_models(self):
        for path in ("worth-relational/src/view/footprint.rs",
                     "worth-relational/src/readings/recorded/names.rs",
                     "worth-relational/src/readings/recorded/page.rs",
                     "worth-home/src/live/registration.rs",
                     "worth-home/src/live/range.rs",
                     "worth-query-open/tests/suite/recorded_watch.rs"):
            self.assertIn("live_footprint", scope.select(["crates/" + path])[0], path)
        lean, verus, quint = scope.select(["crates/worth-query-host/src/live/watch.rs"])
        self.assertIn("live_footprint", lean)
        self.assertIn("query_host", verus)
        self.assertEqual(quint, ["host verify", "host mutants-reads"])

    def test_disclosed_reads_and_safe_refusals_select_host_soundness(self):
        for path in ("worth-relational/src/view/group.rs",
                     "worth-relational/src/view/witnessed.rs",
                     "worth-query-host/src/query/recording.rs",
                     "worth-query-runtime/src/error/spec.rs",
                     "worth-query-runtime/tests/suite/refusal_rulings.rs"):
            self.assertIn("HostSoundness", scope.select(["crates/" + path])[0], path)

    def test_dispatch_selects_both_sides_of_the_settlement_boundary(self):
        lean, verus, quint = scope.select(["crates/worth-query-settle/src/produce/dispatch.rs"])
        self.assertIn("HostSoundness", lean)
        self.assertIn("composition/ordered_settlement", lean)
        self.assertEqual(verus, ["query_settle"])
        self.assertEqual(quint, ["host verify", "host mutants-reads"])

    def test_relocated_settlement_proofs_follow_their_owners(self):
        for path, project in (
            ("produce/pairs/join.rs", "composition/witnessed_settlement"),
            ("produce/paths/walk.rs", "composition/witnessed_settlement"),
            ("kernel/frozen.rs", "composition/durable_answers"),
            ("schema/spatial.rs", "relational"),
            ("schema/naming.rs", "composition/reference_cohort"),
            ("schema/entity.rs", "live_footprint"),
            ("rules.rs", "HostSoundness"),
        ):
            with self.subTest(path=path):
                lean, _, _ = scope.select([f"crates/worth-query-settle/src/{path}"])
                self.assertIn(project, lean)

    def test_witness_declarations_and_platform_writes_select_the_owning_kernel(self):
        for path in ("crates/worth-macros/src/paths.rs",
                     "crates/worth-macros/src/pairs.rs",
                     "crates/worth-query-decl/src/program/capabilities.rs"):
            with self.subTest(path=path):
                self.assertIn("query_settle", scope.select([path])[1])
        for path in ("crates/worth-query-decl/src/decl/record.rs",
                     "crates/worth-query-settle/src/schema/record.rs",
                     "crates/worth-query-host/src/write/record.rs",
                     "crates/worth-query-runtime/src/kernel/platform_record.rs",
                     "crates/worth-jobs/src/dispatch.rs"):
            with self.subTest(path=path):
                self.assertIn("query_host", scope.select([path])[1])

    def test_weak_reference_inputs_and_draft_checks_select_declaration_kernel(self):
        for path in ("crates/worth-query-decl/src/program/references.rs",
                     "crates/worth-query-decl/src/decl/group.rs",
                     "crates/worth-query-host/src/write/draft/placement.rs",
                     "crates/worth-query-host/src/write/record/operations.rs"):
            with self.subTest(path=path):
                self.assertIn("query_decl", scope.select([path])[1])

    def test_discovered_reads_and_stale_contract_input(self):
        replay = "crates/worth-query-open/tests/suite/footprint_memo/discovered.rs"
        self.assertIn("HostSoundness", scope.select([replay])[0])
        stale = "crates/worth-query-settle/src/produce/deleted.rs"
        with patch.object(scope, "PRODUCER_READ_INPUTS", (*scope.PRODUCER_READ_INPUTS, stale)), \
             patch("sys.stderr", new_callable=io.StringIO) as errors:
            self.assertEqual(scope.main(["proof_scope.py", "--check"]), 1)
        self.assertIn(stale, errors.getvalue())

    def test_missing_quint_rows_and_memo_paths_fail_drift(self):
        workflow = (scope.ROOT / scope.WORKFLOW_INPUTS[0]).read_text()
        calls = scope.quint_calls(workflow)
        # Discovery also has a witnessWait. Keep it registered.
        omitted = {"RedirectLease", "witnessCleanup", "witnessWait", "witnessWave"}
        remaining = [row for row in calls if omitted.isdisjoint(row) or row[2] == "DeferredRefusal"]
        # A mutant witnessing the same predicate must not satisfy production.
        remaining.append(["witness", "proofs/quint/jobs/external_admission.qnt",
                          "KeepOrphan", "witnessCleanup"])
        stale = "crates/worth-query-open/tests/suite/footprint_memo/dynamic.rs"
        with patch.object(scope, "quint_calls", return_value=remaining), \
             patch.object(scope, "MEMO_SELECTION_INPUTS", (*scope.MEMO_SELECTION_INPUTS, stale)), \
             patch.object(scope.proof_ledger, "ledger_drift", return_value=[]):
            problems = scope.drift()
        self.assertEqual(len(problems), len(omitted) + 1, problems)
        for name in omitted | {stale}:
            self.assertTrue(any(name in problem for problem in problems), problems)

    def test_reference_imports_cover_the_shared_settlement_contracts(self):
        lean, verus, quint = scope.select(["crates/worth-relational/src/commit/emissions/import.rs"])
        self.assertTrue({"relational", "composition/reference_cohort", "merge_candidate"} <= set(lean))
        self.assertIn("relational", verus)
        self.assertCountEqual(quint, ["relational", "host"])
        jobs = [job["track"] for job in scope.quint_jobs(quint)]
        for part in ("ranked-cohort-close", "split-lineage", "import-correspondence"):
            self.assertEqual(jobs.count("relational " + part), 1)

    def test_lean_batches_cover_all_projects_and_host_mutants(self):
        projects = scope.lean_projects()
        jobs = scope.lean_jobs(projects)
        self.assertCountEqual(projects, [p for job in jobs if job["shard"] == 1
                                         for p in job["projects"].split(",")])
        mutants = scope.load_tool("host_mutations", "proofs/lean/HostSoundness/host_mutations.py").MUTANTS
        assigned = [m for job in jobs if job["projects"] == "HostSoundness"
                    for m in mutants[job["shard"] - 1::job["shards"]]]
        self.assertCountEqual(assigned, mutants)

    def test_quint_matrix_preserves_every_argument_and_multiplicity(self):
        workflow = (scope.ROOT / scope.WORKFLOW_INPUTS[0]).read_text()
        batches = {name: run_batch.parse_calls(body) for name, body in re.findall(
            r"if: matrix.track == '([^']+)'\n(?:(?!      - name:).)*?run_batch.py <<'EOF'\n(.*?)\n          EOF",
            workflow, re.S)}
        for track, path in scope.QUINT_RUNNERS.items():
            suite = scope.load_tool(track, path)
            rows = suite.rows()
            parts = ({part: [r for r in rows if suite.part_of(r) == part] for part in suite.PARTS}
                     if track == "host" else suite.partition(rows))
            self.assertCountEqual(rows, [r for part in parts.values() for r in part])
            for part, table in parts.items():
                batches[f"{track} {part}"] = [r[3] for r in table]
        jobs = scope.quint_jobs(list(scope.QUINT_TRACKS))
        self.assertEqual(set(batches), {job["track"] for job in jobs})
        self.assertTrue(scope.QUINT_SHARDS.keys() <= batches.keys())
        assigned = Counter()
        for job in jobs:
            name = job["track"]
            env = {"QUINT_" + k.upper(): str(v) for k, v in job.items()}
            with patch.dict(os.environ, env):
                calls = run_batch.ci_shard(batches[name], lambda args: args)
            assigned.update((name, tuple(args)) for args in calls)
        expected = Counter((name, tuple(args)) for name, calls in batches.items() for args in calls)
        self.assertEqual(assigned, expected)


if __name__ == "__main__":
    unittest.main()
