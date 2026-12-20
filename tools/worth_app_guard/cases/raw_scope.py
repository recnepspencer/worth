from worth_app_guard.cases import Case

CASES = [
    Case("raw storage keys are internal", {"src/lib.rs": (
        "const A: ScopeKey = ScopeKey::__from_raw_storage(1);\n"
        "fn f() { let _ = worth_query_host::ScopeKey::__from_raw_storage; }\n")}, errors=2),
    Case("an alias cannot mint a storage key", {
        "src/lib.rs": "use worth_query_host::ScopeKey as Sk;\nfn f() { let _ = Sk::__from_raw_storage(9); }\n",
    }, errors=1),
    Case("applications declare scopes", {
        "src/lib.rs": 'fn f() { let _ = (ScopeKey::DEFAULT, ScopeKey::named("orders"), ScopeKey::derived("lines", b"1")); }\n',
    }),
    Case("tests, comments and strings are not scanned", {
        "src/lib.rs": ("// ScopeKey::__from_raw_storage(1)\nconst S: &str = \"ScopeKey::__from_raw_storage(2)\";\n"
                       "#[cfg(test)]\nmod tests { const K: ScopeKey = ScopeKey::__from_raw_storage(3); }\n"
                       "#[cfg(test)]\nmod fixtures;\nmod support;\n"),
        "src/fixtures.rs": "const K: ScopeKey = ScopeKey::__from_raw_storage(4);\n",
        "src/support.rs": "#![cfg(test)]\nconst K: ScopeKey = ScopeKey::__from_raw_storage(6);\n",
        "tests/suite.rs": "const K: ScopeKey = ScopeKey::__from_raw_storage(5);\n",
    }),
    Case("a cfg(test) field or inner module hides only itself", {"src/lib.rs": (
        "struct Probe {\n    #[cfg(test)]\n    seen: std::collections::BTreeMap<u8, u8>,\n    live: u8,\n}\n"
        "const LIVE: ScopeKey = ScopeKey::__from_raw_storage(1);\n"
        "mod checks {\n    #![cfg(test)]\n    const T: ScopeKey = ScopeKey::__from_raw_storage(2);\n}\n"
        "const AFTER: ScopeKey = ScopeKey::__from_raw_storage(3);\n")}, errors=2),
    Case("a cfg(test) generic fn or field never leaks its body", {"src/lib.rs": (
        "#[cfg(test)]\nfn helper<A, B>(a: A, b: B) { let _ = ScopeKey::__from_raw_storage(4); }\n"
        "enum Mode {\n    #[cfg(test)]\n    Probe { key: [u8; 2], n: u8 },\n    Live,\n}\n")}),
    Case("a rename binds only in the module that writes it", {"src/lib.rs": (
        "mod a {\n    use worth_query_host::ScopeKey as Key;\n    fn f() { let _ = Key::__from_raw_storage(1); }\n}\n"
        "mod b {\n    struct Key;\n    impl Key { fn new(_: u8) -> Self { Key } }\n"
        "    fn g() { let _ = Key::__from_raw_storage(2); }\n}\n")}, errors=1),
    Case("a local type sharing a rename's name elsewhere is not a scope", {
        "src/scopes.rs": "use worth_query_host::ScopeKey as Key;\npub const A: Key = Key::__from_raw_storage(1);\n",
        "src/lib.rs": "mod scopes;\nstruct Key;\nimpl Key { fn new() -> Self { Key } }\nfn f() { let _ = Key::new(); }\n",
    }, errors=1),
    Case("a nested cfg(test) module file never hides a top-level namesake", {
        "src/lib.rs": "mod a {\n    #[cfg(test)]\n    mod fixtures;\n}\nmod fixtures;\n",
        "src/fixtures.rs": "pub const LIVE: ScopeKey = ScopeKey::__from_raw_storage(1);\npub const MORE: ScopeKey = ScopeKey::__from_raw_storage(2);\n",
        "src/a/fixtures.rs": "const T: ScopeKey = ScopeKey::__from_raw_storage(3);\n",
    }, errors=2),
]
