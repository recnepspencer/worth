"""Unit tests for the 4-edge transitive closure in tools/query_host_surface.py.

Proves that hiding any of:
  1. a direct Edge-1 input type,
  2. a nested Edge-2 payload type (e.g., `MissedTicks`),
  3. a reachable Error payload/accessor type,
  4. a foreign inherent method input/output on a re-exported type (Edge 3, e.g., `MergePosture`),
  5. a foreign re-exported trait item type (Edge 4)
causes the audit to report the missing path and fail.
"""
from __future__ import annotations

import unittest
from pathlib import Path

from query_host_surface import FOREIGN_METHOD_EXEMPTIONS, Surface, audit, is_exempt


def resolved(item_id: int, path: str) -> dict:
    return {"resolved_path": {"path": path, "id": item_id, "args": None}}


def empty_generics() -> dict:
    return {"params": [], "where_predicates": []}


def make_doc(crate_name: str, items: dict[int, dict], paths: dict[int, tuple[int, list[str]]], root_items: list[int]) -> Surface:
    index = {
        "0": {
            "id": 0,
            "crate_id": 0,
            "name": crate_name,
            "visibility": "public",
            "inner": {"module": {"items": root_items}},
        }
    }
    for k, v in items.items():
        index[str(k)] = v
    path_map = {
        str(k): {"crate_id": cid, "path": segs, "kind": "struct"}
        for k, (cid, segs) in paths.items()
    }
    return Surface({"root": 0, "includes_private": True, "index": index, "paths": path_map})


def make_struct(item_id: int, name: str, fields: list[int] | None = None, impls: list[int] | None = None) -> dict:
    return {
        "id": item_id,
        "crate_id": 0,
        "name": name,
        "visibility": "public",
        "inner": {
            "struct": {
                "kind": {
                    "plain": {
                        "fields": fields or [],
                        "has_stripped_fields": False,
                    }
                },
                "generics": empty_generics(),
                "impls": impls or [],
            }
        },
    }


def make_field(item_id: int, name: str, ty: dict, visibility: str = "public") -> dict:
    return {
        "id": item_id,
        "crate_id": 0,
        "name": name,
        "visibility": visibility,
        "inner": {"struct_field": ty},
    }


def make_fn(item_id: int, name: str, inputs: list[tuple[str, dict]], output: dict | None = None) -> dict:
    return {
        "id": item_id,
        "crate_id": 0,
        "name": name,
        "visibility": "public",
        "inner": {
            "function": {
                "sig": {"inputs": inputs, "output": output},
                "generics": empty_generics(),
            }
        },
    }


def make_inherent_impl(item_id: int, for_id: int, for_name: str, method_ids: list[int]) -> dict:
    return {
        "id": item_id,
        "crate_id": 0,
        "name": None,
        "visibility": "default",
        "inner": {
            "impl": {
                "trait": None,
                "for": resolved(for_id, for_name),
                "generics": empty_generics(),
                "items": method_ids,
            }
        },
    }


def make_use(item_id: int, name: str, target_id: int) -> dict:
    return {
        "id": item_id,
        "crate_id": 0,
        "name": None,
        "visibility": "public",
        "inner": {"use": {"name": name, "id": target_id}},
    }


def build_fixture(*, hide: set[str] | None = None):
    hide = hide or set()
    decl = make_doc("worth_query_decl", {}, {}, [])

    # Foreign crate `worth_signal`: `LiveFrame` has public field `missed: MissedTicks`.
    signal = make_doc(
        "worth_signal",
        {
            1: make_struct(1, "LiveFrame", fields=[2]),
            2: make_field(2, "missed", resolved(3, "MissedTicks")),
            3: make_struct(3, "MissedTicks"),
        },
        {
            1: (0, ["worth_signal", "LiveFrame"]),
            3: (0, ["worth_signal", "MissedTicks"]),
        },
        [1, 3],
    )

    # Foreign crate `worth_relational`: `MergeDecision` has inherent method taking `MergePosture`.
    relational = make_doc(
        "worth_relational",
        {
            1: make_struct(1, "MergeDecision", impls=[2]),
            2: make_inherent_impl(2, 1, "MergeDecision", [3]),
            3: make_fn(3, "with_posture", [("posture", resolved(4, "MergePosture"))]),
            4: make_struct(4, "MergePosture"),
            5: {
                "id": 5,
                "crate_id": 0,
                "name": "ForeignTrait",
                "visibility": "public",
                "inner": {
                    "trait": {
                        "bounds": [],
                        "generics": empty_generics(),
                        "items": [6],
                    }
                },
            },
            6: make_fn(6, "emit", [], output=resolved(7, "TraitOutput")),
            7: make_struct(7, "TraitOutput"),
        },
        {
            1: (0, ["worth_relational", "MergeDecision"]),
            4: (0, ["worth_relational", "MergePosture"]),
            5: (0, ["worth_relational", "ForeignTrait"]),
            7: (0, ["worth_relational", "TraitOutput"]),
        },
        [1, 4, 5, 7],
    )

    # Foreign crate `worth_query_runtime`: `Error` has inherent method returning `GateRefusal`.
    runtime = make_doc(
        "worth_query_runtime",
        {
            1: make_struct(1, "Error", impls=[2]),
            2: make_inherent_impl(2, 1, "Error", [3]),
            3: make_fn(3, "gate", [], output=resolved(4, "GateRefusal")),
            4: make_struct(4, "GateRefusal"),
        },
        {
            1: (0, ["worth_query_runtime", "Error"]),
            4: (0, ["worth_query_runtime", "GateRefusal"]),
        },
        [1, 4],
    )

    # Host crate defines `Session`, `DirectArg`, and re-exports foreign types.
    host_items = {
        1: make_struct(1, "Session", impls=[2]),
        2: make_inherent_impl(2, 1, "Session", [3]),
        3: make_fn(
            3,
            "run",
            [("arg", resolved(4, "DirectArg")), ("dec", resolved(102, "MergeDecision"))],
            output=resolved(100, "LiveFrame"),
        ),
        4: make_struct(4, "DirectArg"),
        10: make_use(10, "LiveFrame", 100),
        11: make_use(11, "MissedTicks", 101),
        12: make_use(12, "MergeDecision", 102),
        13: make_use(13, "MergePosture", 103),
        14: make_use(14, "Error", 104),
        15: make_use(15, "GateRefusal", 105),
        16: make_use(16, "ForeignTrait", 106),
        17: make_use(17, "TraitOutput", 107),
    }
    host_paths = {
        1: (0, ["worth_query_host", "Session"]),
        4: (0, ["worth_query_host", "DirectArg"]),
        100: (1, ["worth_signal", "LiveFrame"]),
        101: (1, ["worth_signal", "MissedTicks"]),
        102: (2, ["worth_relational", "MergeDecision"]),
        103: (2, ["worth_relational", "MergePosture"]),
        104: (3, ["worth_query_runtime", "Error"]),
        105: (3, ["worth_query_runtime", "GateRefusal"]),
        106: (2, ["worth_relational", "ForeignTrait"]),
        107: (2, ["worth_relational", "TraitOutput"]),
    }
    name_to_root = {
        "Session": 1,
        "DirectArg": 4,
        "LiveFrame": 10,
        "MissedTicks": 11,
        "MergeDecision": 12,
        "MergePosture": 13,
        "Error": 14,
        "GateRefusal": 15,
        "ForeignTrait": 16,
        "TraitOutput": 17,
    }
    root_items = [rid for name, rid in name_to_root.items() if name not in hide]
    host = make_doc("worth_query_host", host_items, host_paths, root_items)
    docs = {
        "worth_query_host": host,
        "worth_query_decl": decl,
        "worth_signal": signal,
        "worth_relational": relational,
        "worth_query_runtime": runtime,
    }
    return host, decl, docs


class QueryHostSurfaceFourEdges(unittest.TestCase):
    def test_engine_codec_exemption_cannot_hide_a_new_read_payload(self):
        owner = "worth_relational::readings::recorded::RecordedRead"
        engine_error = "worth_relational::error::Error"
        self.assertTrue(is_exempt(owner, "encode", engine_error, FOREIGN_METHOD_EXEMPTIONS))
        self.assertFalse(is_exempt(owner, "Asked.recipe", engine_error, FOREIGN_METHOD_EXEMPTIONS))
        self.assertFalse(is_exempt(owner, "encode", "worth_store::error::Error", FOREIGN_METHOD_EXEMPTIONS))

    def test_complete_surface_has_zero_missing(self):
        host, decl, docs = build_fixture()
        _, _, _, uses = audit(Path("."), host, decl, docs=docs, exemptions={})
        missing = uses.keys() - host.exports.keys()
        self.assertEqual(missing, set())

    def test_hiding_direct_input_fails(self):
        host, decl, docs = build_fixture(hide={"DirectArg"})
        _, _, _, uses = audit(Path("."), host, decl, docs=docs, exemptions={})
        self.assertIn("worth_query_host::DirectArg", uses.keys() - host.exports.keys())

    def test_hiding_nested_payload_missed_ticks_fails(self):
        host, decl, docs = build_fixture(hide={"MissedTicks"})
        _, _, _, uses = audit(Path("."), host, decl, docs=docs, exemptions={})
        self.assertIn("worth_signal::MissedTicks", uses.keys() - host.exports.keys())

    def test_hiding_error_payload_fails(self):
        host, decl, docs = build_fixture(hide={"GateRefusal"})
        _, _, _, uses = audit(Path("."), host, decl, docs=docs, exemptions={})
        self.assertIn("worth_query_runtime::GateRefusal", uses.keys() - host.exports.keys())

    def test_hiding_foreign_inherent_method_input_merge_posture_fails(self):
        host, decl, docs = build_fixture(hide={"MergePosture"})
        _, _, _, uses = audit(Path("."), host, decl, docs=docs, exemptions={})
        self.assertIn("worth_relational::MergePosture", uses.keys() - host.exports.keys())

    def test_hiding_foreign_trait_item_output_fails(self):
        host, decl, docs = build_fixture(hide={"TraitOutput"})
        _, _, _, uses = audit(Path("."), host, decl, docs=docs, exemptions={})
        self.assertIn("worth_relational::TraitOutput", uses.keys() - host.exports.keys())


if __name__ == "__main__":
    unittest.main()
