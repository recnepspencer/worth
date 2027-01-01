#!/usr/bin/env python3
"""Unit tests for `tools/docs_api_guard.py`."""
from __future__ import annotations

import pathlib
import sys
import tempfile
import unittest

TOOLS_DIR = pathlib.Path(__file__).resolve().parent
if str(TOOLS_DIR) not in sys.path:
    sys.path.insert(0, str(TOOLS_DIR))

import docs_api_guard  # noqa: E402


def write_tree(root: pathlib.Path, files: dict[str, str]) -> None:
    for rel, content in files.items():
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content)


def base_tree() -> dict[str, str]:
    return {
        "crates/worth/src/lib.rs": "pub mod prelude; pub mod testing { pub use test::Disk; }",
        "crates/worth/src/prelude.rs": "pub use decl::EntityRef;",
        "crates/worth-jobs/src/lib.rs": "pub fn serve() {}",
        "crates/worth-http/src/lib.rs": "pub struct Server;",
        "crates/worth-query-decl/src/lib.rs": (
            "pub mod lowering;\n"
            "pub use handles::{EntityRef, Principal};\n"
            "pub struct ProgramDecl;\n"
        ),
        "crates/worth-query-host/src/lib.rs": (
            "pub use session::{Session, Error};\n"
            "pub use worth_authz::{DisclosedOptional as Disclosed};\n"
            "pub use worth_query_decl::lowering::{OrderedProbe, GroupRef};\n"
        ),
        "crates/worth-query-open/src/lib.rs": (
            "pub use builder::HomeBuilder;\n"
            "pub struct HomeConfig;\n"
        ),
        "crates/worth-query-ops/src/lib.rs": (
            "pub use ops_home::OpsHome;\n"
            "pub trait OpsSessionExt {}\n"
        ),
        "crates/worth-home/src/occurrence.rs": (
            "pub fn try_tick_of() {}\n"
            "pub fn timestamp_of() {}\n"
        ),
        "crates/worth-http/src/pending.rs": (
            "use worth_query_host::{timestamp_of, try_tick_of};\n"
            "// fn try_tick_of() {} in a comment must be ignored\n"
        ),
        "README.md": (
            "```rust\n"
            "use worth_query_decl::{EntityRef, ProgramDecl};\n"
            "use worth_query_host::{Disclosed, GroupRef, OrderedProbe, Session};\n"
            "use worth_query_open::{HomeBuilder, HomeConfig};\n"
            "use worth_query_ops::{OpsHome, OpsSessionExt};\n"
            "```\n"
        ),
        "docs/guide.md": (
            "Use `worth_query_decl::lowering::WorthRow` and `worth_query_host::Error`.\n"
        ),
    }


class DocsApiGuardTest(unittest.TestCase):
    def test_application_paths_obey_module_boundaries(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            write_tree(root, {**base_tree(), "docs/build-an-application.md":
                "use worth::prelude::*; use worth::open::HomeBuilder; worth::worker::serve(); "
                "worth::testing::Disk worth::Disk worth::prelude::Value worth_query_host::Session"})
            errors, _, _ = docs_api_guard.check_doc_imports(root)
            self.assertEqual(len(errors), 3, errors)

    def test_clean_tree_passes(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            write_tree(root, base_tree())
            doc_errs, files, refs = docs_api_guard.check_doc_imports(root)
            tick_errs = docs_api_guard.check_tick_helpers(root)
            self.assertEqual(doc_errs, [])
            self.assertEqual(tick_errs, [])
            self.assertEqual(files, 2)
            self.assertGreaterEqual(refs, 10)

    def test_stale_single_doc_import_fails(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            files = base_tree()
            files["docs/guide.md"] += "See `worth_query_host::RemovedType`.\n"
            write_tree(root, files)
            doc_errs, _, _ = docs_api_guard.check_doc_imports(root)
            self.assertEqual(len(doc_errs), 1)
            self.assertIn("worth_query_host::RemovedType", doc_errs[0])

    def test_stale_grouped_and_nested_doc_imports_fail(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            files = base_tree()
            files["AGENT_CONTEXT.md"] = (
                "use worth_query_decl::{EntityRef, GhostType};\n"
                "use worth_query_ops::{OpsHome, {MissingOp}};\n"
            )
            write_tree(root, files)
            doc_errs, _, _ = docs_api_guard.check_doc_imports(root)
            self.assertEqual(len(doc_errs), 2)
            joined = "\n".join(doc_errs)
            self.assertIn("worth_query_decl::GhostType", joined)
            self.assertIn("worth_query_ops::MissingOp", joined)

    def test_pasted_try_tick_of_in_edge_crate_fails(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            files = base_tree()
            files["crates/worth-http/src/flight.rs"] = "fn try_tick_of() {}\n"
            write_tree(root, files)
            tick_errs = docs_api_guard.check_tick_helpers(root)
            self.assertEqual(len(tick_errs), 1)
            self.assertIn("duplicated `fn try_tick_of`", tick_errs[0])
            self.assertIn("worth-http", tick_errs[0])

    def test_pasted_timestamp_of_in_edge_crate_fails(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            files = base_tree()
            files["crates/worth-http/src/pending.rs"] += "fn timestamp_of() {}\n"
            write_tree(root, files)
            tick_errs = docs_api_guard.check_tick_helpers(root)
            self.assertEqual(len(tick_errs), 1)
            self.assertIn("duplicated `fn timestamp_of`", tick_errs[0])
            self.assertIn("worth-http", tick_errs[0])

    def test_missing_canonical_tick_helper_fails(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            files = base_tree()
            files["crates/worth-home/src/occurrence.rs"] = "pub fn try_tick_of() {}\n"
            write_tree(root, files)
            tick_errs = docs_api_guard.check_tick_helpers(root)
            self.assertEqual(len(tick_errs), 1)
            self.assertIn("expected exactly 1 definition of `fn timestamp_of`", tick_errs[0])

    def test_real_repository_passes(self) -> None:
        doc_errs, files, refs = docs_api_guard.check_doc_imports(docs_api_guard.ROOT)
        tick_errs = docs_api_guard.check_tick_helpers(docs_api_guard.ROOT)
        self.assertEqual(doc_errs, [])
        self.assertEqual(tick_errs, [])
        self.assertGreater(files, 0)
        self.assertGreater(refs, 100)


if __name__ == "__main__":
    unittest.main()
