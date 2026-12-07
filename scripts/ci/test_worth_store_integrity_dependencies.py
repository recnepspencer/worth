#!/usr/bin/env python3

import importlib.util
import pathlib
import unittest


SCRIPT = pathlib.Path(__file__).with_name("check_worth_store_integrity_dependencies.py")
SPEC = importlib.util.spec_from_file_location("c9_integrity_guard", SCRIPT)
assert SPEC is not None and SPEC.loader is not None
GUARD = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(GUARD)


class IntegrityDependencyGuardTests(unittest.TestCase):
    def test_canonical_certification_roles_do_not_make_products_test_authorities(self) -> None:
        for name in ("worth-store-court-store", "worth-store-testkit", "worth-store-testkit-recovery-runtime"):
            self.assertTrue(GUARD.certification_role(name))
        for name in ("worth-store", "worth-store-recovery-runtime", "worth-store-courtly"):
            self.assertFalse(GUARD.certification_role(name))
        renamed = {"dependencies": {"fixture": {"package": "worth-store-testkit-recovery-runtime"}}}
        self.assertEqual(GUARD.production_certification_edges(renamed), ["worth-store-testkit-recovery-runtime"])
        self.assertEqual(GUARD.production_certification_edges({"dev-dependencies": renamed["dependencies"]}), [])

    def test_wire_dependencies_do_not_admit_runtime_or_owner_parsers(self) -> None:
        self.assertEqual(GUARD.OBSERVER_DEPENDENCIES, {
            "worth-foundational", "worth-store-physical-format", "serde", "serde_json",
        })
        for owner in ("worth-store", "worth-store-recovery-runtime",
                      "worth-store-offline-verifier"):
            self.assertNotIn(owner, GUARD.OBSERVER_DEPENDENCIES)

    def test_declaration_import_is_the_only_allowed_physical_format_route(self) -> None:
        allowed = "use worth_store_physical_format::integrity_declarations::families;"
        self.assertEqual(GUARD.forbidden_format_routes(allowed), [])

        forbidden = "use worth_store_physical_format::wal_frame::decode;"
        self.assertEqual(GUARD.forbidden_format_routes(forbidden), [1])

        aliased = "use worth_store_physical_format as runtime_format;"
        self.assertEqual(GUARD.forbidden_format_routes(aliased), [1])

    def test_only_tests_enable_a_limit_owners_mint(self) -> None:
        owners = sorted(GUARD.LIMIT_OWNERS)
        test_only = {
            "dev-dependencies": {
                owner: {"workspace": True, "features": [GUARD.LIMIT_OWNERS[owner]]}
                for owner in owners
            },
            "features": {"test-support": ["worth-store-physical-backend/test-support"]},
        }
        self.assertEqual(GUARD.production_test_support(test_only), [])
        for table in ("dependencies", "build-dependencies"):
            for owner in owners:
                mint = GUARD.LIMIT_OWNERS[owner]
                edge = {table: {owner: {"workspace": True, "features": [mint]}}}
                self.assertEqual(GUARD.production_test_support(edge), [owner])
        format_without_mint = {"dependencies": {
            "worth-store-physical-format": {"workspace": True, "features": ["test-support"]},
        }}
        self.assertEqual(GUARD.production_test_support(format_without_mint), [])
        renamed = {"dependencies": {"physics": {
            "package": "worth-store-recovery-physics", "features": ["test-support"],
        }}}
        self.assertEqual(GUARD.production_test_support(renamed), ["worth-store-recovery-physics"])
        targeted = {"target": {"cfg(unix)": {"dependencies": {
            "worth-store": {"features": ["test-support"]},
        }}}}
        self.assertEqual(GUARD.production_test_support(targeted), ["worth-store"])
        inherited = {"workspace": {"dependencies": {
            "worth-store-physical-format": {
                "path": "x", "features": ["certification-test-authority"],
            },
        }}}
        self.assertEqual(
            GUARD.production_test_support(inherited), ["worth-store-physical-format"]
        )
        by_default = {"package": {"name": "worth-store"}, "features": {"default": [
            "test-support", "worth-store-physical-backend?/test-support", "other/test-support",
        ]}}
        self.assertEqual(
            GUARD.production_test_support(by_default),
            ["worth-store", "worth-store-physical-backend"],
        )
        own_default = {"package": {"name": "other"}, "features": {"default": ["test-support"]}}
        self.assertEqual(GUARD.production_test_support(own_default), [])
        unrelated = {"dependencies": {"other": {"features": ["test-support"]}, "plain": "1"}}
        self.assertEqual(GUARD.production_test_support(unrelated), [])

    def test_only_dev_dependencies_request_volatile_sync(self) -> None:
        volatile = {"features": ["store-runtime-owner", "volatile-sync-for-tests"]}
        self.assertEqual(GUARD.production_volatile_sync({
            "dev-dependencies": {"worth-store-physical-backend": volatile},
            "features": {"volatile-sync-for-tests": [
                "worth-store-physical-backend/volatile-sync-for-tests",
            ]},
        }), [])
        for table in ("dependencies", "build-dependencies"):
            edge = {table: {"worth-store-physical-backend": volatile}}
            self.assertEqual(
                GUARD.production_volatile_sync(edge), ["worth-store-physical-backend"]
            )
        court = {"package": {"name": "worth-store-court-store"},
                 "dependencies": {"store": {"package": "worth-store", **volatile}}}
        self.assertEqual(GUARD.production_volatile_sync(court), ["worth-store"])
        targeted = {"target": {"cfg(unix)": {"dependencies": {"worth-store": volatile}}}}
        self.assertEqual(GUARD.production_volatile_sync(targeted), ["worth-store"])
        by_default = {"package": {"name": "worth-store"}, "features": {"default": [
            "volatile-sync-for-tests", "worth-store-physical-backend?/volatile-sync-for-tests",
        ]}}
        self.assertEqual(
            GUARD.production_volatile_sync(by_default),
            ["worth-store", "worth-store-physical-backend"],
        )


if __name__ == "__main__":
    unittest.main()
