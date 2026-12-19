from worth_app_guard.cases import Case

CASES = [
    Case("macro internals named in code", {"src/lib.rs": (
        "use worth_query_decl::__private::Hidden;\n"
        "fn f() { let _ = worth_query_decl::__derived::check(); }\n")}, errors=2),
    Case("macro internals in a cfg(test) item are still refused", {"src/lib.rs": (
        "#[cfg(test)]\nmod tests { use worth_query_decl::__private; }\n")}, errors=1),
    Case("internals named in comments and strings", {"src/lib.rs": (
        "// never use __private or __derived\nconst S: &str = \"__private\";\n")}),
    Case("identifiers that only contain the names", {"src/lib.rs": (
        "fn __privately() {}\nfn f(__derived_total: u64) -> u64 { __derived_total }\n")}),
]
