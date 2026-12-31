"""The manifest resolver and closure must agree on forbidden adapters."""
import tempfile
import unittest
from pathlib import Path

from v2_guard import Guard
from v2_guard_boundaries import (
    HOST,
    OPEN,
    OPS,
    PRODUCTION,
    RUNTIME,
    check,
    reachable,
)


class HostBoundaries(unittest.TestCase):
    def test_all_root_kinds_follow_renamed_conditional_build_adapters(self):
        guard = Guard()
        guard.workspace_deps = {"renamed": {"package": OPS, "path": "somewhere"}}
        for kind in (None, "dev", "build"):
            with self.subTest(kind=kind):
                key = f"{kind}-dependencies" if kind else "dependencies"
                root = {"target": {"cfg(windows)": {key: {"alias": {"package": "adapter"}}}}}
                adapter = {
                    "build-dependencies": {
                        "renamed": {"workspace": True, "optional": True}
                    }
                }
                graph = {
                    name: (
                        set(guard.dependencies(manifest, PRODUCTION)),
                        set(guard.dependencies(manifest, ("dev-dependencies",))),
                    )
                    for name, manifest in [(HOST, root), ("adapter", adapter)]
                }
                self.assertIn(OPS, reachable(graph, HOST))
                self.assertEqual(
                    OPS in reachable(graph, HOST, root_dev=False), kind != "dev"
                )

    def test_only_roots_own_dev_edges_participate(self):
        graph = {OPS: ({HOST}, set()), HOST: (set(), {OPEN})}
        self.assertNotIn(OPEN, reachable(graph, OPS))
        self.assertIn(OPEN, reachable(graph, HOST))

    def test_prohibited_paths_are_rejected_through_out_of_tree_adapters(self):
        for root, blocked in [
            (HOST, OPEN),
            (HOST, OPS),
            (OPS, OPEN),
            ("worth-review-pkg", OPS),
        ]:
            for kind in (*PRODUCTION, "dev-dependencies"):
                with self.subTest(root=root, blocked=blocked, kind=kind):
                    errors = self.adapter_errors(root, kind, blocked)
                    self.assertTrue(
                        any(f"reaches {blocked}" in err for err in errors), errors
                    )

    def test_only_integration_tests_may_take_construction_or_ops_dependencies(self):
        for root, blocked in [
            (OPEN, OPS),
            ("worth-http", OPEN),
            ("worth-http", OPS),
            ("worth-net", OPEN),
            ("worth-review-pkg", OPEN),
        ]:
            with self.subTest(root=root, blocked=blocked):
                self.assertFalse(self.adapter_errors(root, "dev-dependencies", blocked))
                for kind in PRODUCTION:
                    self.assertTrue(self.adapter_errors(root, kind, blocked))

    def test_runtime_allowlist_blocks_direct_and_adapter_dependents(self):
        for caller in (
            "worth-http",
            "worth-net",
            "worth-sso",
            "worth-jobs",
            "worth-devtools",
            "bank-program",
        ):
            for kind in (*PRODUCTION, "dev-dependencies"):
                with self.subTest(caller=caller, kind=kind):
                    errors = self.direct_errors(caller, kind, RUNTIME)
                    self.assertTrue(
                        any(RUNTIME in err for err in errors), errors
                    )
        for allowed in (HOST, OPEN, OPS):
            for kind in (*PRODUCTION, "dev-dependencies"):
                with self.subTest(allowed=allowed, kind=kind):
                    self.assertFalse(self.direct_errors(allowed, kind, RUNTIME))

    def test_runtime_allowlist_blocks_out_of_tree_adapter(self):
        errors = self.adapter_errors("worth-http", "dependencies", RUNTIME)
        self.assertTrue(any(RUNTIME in err for err in errors), errors)

    def direct_errors(self, root, kind, dep):
        guard = Guard()
        with tempfile.TemporaryDirectory() as scratch:
            base = Path(scratch)
            (base / root).mkdir()
            (base / root / "Cargo.toml").write_text(
                f'[package]\nname = "{root}"\n[{kind}]\n'
                f'alias = {{ package = "{dep}", version = "0.1" }}\n'
            )
            check(guard, base, [root])
        return guard.errors

    def adapter_errors(self, root, kind, dep):
        guard = Guard()
        with tempfile.TemporaryDirectory() as scratch:
            base = Path(scratch)
            (base / root).mkdir()
            (base / "adapter").mkdir()
            (base / root / "Cargo.toml").write_text(
                f'[package]\nname = "{root}"\n[target."cfg(windows)".{kind}]\n'
                'hop = { package = "adapter", path = "../adapter" }\n'
            )
            (base / "adapter" / "Cargo.toml").write_text(
                '[package]\nname = "adapter"\n[build-dependencies]\n'
                f'alias = {{ package = "{dep}", optional = true }}\n'
            )
            check(guard, base, [root])
        return guard.errors


if __name__ == "__main__":
    unittest.main()
