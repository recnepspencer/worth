from worth_app_guard.cases import Case

SCOPES = "use worth_query_host::ScopeKey;\npub const ORDERS: ScopeKey = ScopeKey::new(41);\n"

CASES = [
    Case("scopes minted with no declared scopes module", {"src/lib.rs": (
        "use worth_query_host::ScopeKey;\n"
        "pub const A: ScopeKey = ScopeKey::new(1);\n"
        "pub const B: worth_query_host::ScopeKey = worth_query_host::ScopeKey::new(2);\n")}, errors=2),
    Case("scopes minted outside the declared module, through an alias", {
        "src/scopes.rs": SCOPES,
        "src/lib.rs": "mod scopes;\nuse worth_query_host::ScopeKey as Sk;\nfn f() { let _ = Sk::new(9); }\n",
    }, errors=1, manifest={"scopes_module": "src/scopes.rs"}),
    Case("the declared scopes module mints freely", {
        "src/scopes.rs": SCOPES + "pub const LINES: ScopeKey = ScopeKey::new(42);\n",
        "src/lib.rs": "mod scopes;\npub use scopes::ORDERS;\n",
    }, manifest={"scopes_module": "src/scopes.rs"}),
    Case("tests, comments and strings are not scanned", {
        "src/lib.rs": ("// ScopeKey::new(1)\nconst S: &str = \"ScopeKey::new(2)\";\n"
                       "#[cfg(test)]\nmod tests { const K: ScopeKey = ScopeKey::new(3); }\n"
                       "#[cfg(test)]\nmod fixtures;\nmod support;\n"),
        "src/fixtures.rs": "const K: ScopeKey = ScopeKey::new(4);\n",
        "src/support.rs": "#![cfg(test)]\nconst K: ScopeKey = ScopeKey::new(6);\n",
        "tests/suite.rs": "const K: ScopeKey = ScopeKey::new(5);\n",
    }),
    Case("a cfg(test) field or inner module hides only itself", {"src/lib.rs": (
        "struct Probe {\n    #[cfg(test)]\n    seen: std::collections::BTreeMap<u8, u8>,\n    live: u8,\n}\n"
        "const LIVE: ScopeKey = ScopeKey::new(1);\n"
        "mod checks {\n    #![cfg(test)]\n    const T: ScopeKey = ScopeKey::new(2);\n}\n"
        "const AFTER: ScopeKey = ScopeKey::new(3);\n")}, errors=2),
    Case("a cfg(test) generic fn or field never leaks its body", {"src/lib.rs": (
        "#[cfg(test)]\nfn helper<A, B>(a: A, b: B) { let _ = ScopeKey::new(4); }\n"
        "enum Mode {\n    #[cfg(test)]\n    Probe { key: [u8; 2], n: u8 },\n    Live,\n}\n")}),
    Case("a scope renamed through a grouped self", {"src/lib.rs": (
        "use worth_id::ScopeKey::{self as r#Sk};\nfn f() { let _ = Sk::new(9); }\n")}, errors=1),
    Case("a rename binds only in the module that writes it", {"src/lib.rs": (
        "mod a {\n    use worth_query_host::ScopeKey as Key;\n    fn f() { let _ = Key::new(1); }\n}\n"
        "mod b {\n    struct Key;\n    impl Key { fn new(_: u8) -> Self { Key } }\n"
        "    fn g() { let _ = Key::new(2); }\n}\n")}, errors=1),
    Case("a local type sharing a rename's name elsewhere is not a scope", {
        "src/scopes.rs": "use worth_query_host::ScopeKey as Key;\npub const A: Key = Key::new(1);\n",
        "src/lib.rs": "mod scopes;\nstruct Key;\nimpl Key { fn new() -> Self { Key } }\nfn f() { let _ = Key::new(); }\n",
    }, manifest={"scopes_module": "src/scopes.rs"}),
    Case("a nested cfg(test) module file never hides a top-level namesake", {
        "src/lib.rs": "mod a {\n    #[cfg(test)]\n    mod fixtures;\n}\nmod fixtures;\n",
        "src/fixtures.rs": "pub const LIVE: ScopeKey = ScopeKey::new(1);\npub const MORE: ScopeKey = ScopeKey::new(2);\n",
        "src/a/fixtures.rs": "const T: ScopeKey = ScopeKey::new(3);\n",
    }, errors=2),
]
