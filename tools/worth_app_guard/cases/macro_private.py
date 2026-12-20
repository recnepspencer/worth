from worth_app_guard.cases import Case

CASES = [
    Case("macro internals named in code", {"src/lib.rs": (
        "use worth_query_decl::__private::Hidden;\n"
        "fn f() { let _ = worth_query_decl::__derived::check(); }\n")}, errors=2),
    Case("macro internals in a cfg(test) item are still refused", {"src/lib.rs": (
        "#[cfg(test)]\nmod tests { use worth_query_decl::__private; }\n")}, errors=1),
    Case("hidden fingerprint folds and the codec marker, raw or renamed", {"src/lib.rs": (
        "struct Hand;\n"
        "const TAG: u64 = worth_value::TypeFingerprint::__derived_new(\"acme.hand\", 1).identity_tag();\n"
        "impl worth_query_decl::__DerivedFieldMarker for Hand {}\n"
        "const RAW: u64 = worth_value::TypeFingerprint::r#__derived_new(\"acme.raw\", 1).wire_tag();\n"
        "use worth_query_decl::__DerivedFieldMarker as Marker;\n"
        "fn folded() { let _ = TypeFingerprint::__derived_field; }\n")}, errors=5),
    Case("internals named in comments and strings", {"src/lib.rs": (
        "// never use __private or __derived_new\nconst S: &str = \"__DerivedFieldMarker\";\n")}),
    Case("identifiers that only contain the names", {"src/lib.rs": (
        "fn x__privately() {}\nfn f(total__derived: u64) -> u64 { total__derived }\n"
        "struct My__DerivedThing;\n")}),
]
