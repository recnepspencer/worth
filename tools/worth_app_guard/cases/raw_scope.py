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
]
