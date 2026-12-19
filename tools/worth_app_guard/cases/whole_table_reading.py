from worth_app_guard.cases import Case

CASES = [
    Case("unjustified whole-table readings are advisories", {"src/lib.rs": (
        "use worth_query_host::Reading;\n"
        "fn a() { let _ = Reading::of(b\"in\"); }\n"
        "fn b() { let _ = worth_query_host::Reading::whole_tables(b\"in\"); }\n")}, advisories=2),
    Case("rows chained onto a whole-table reading is an error even when justified", {"src/lib.rs": (
        "use worth_query_host::Reading;\n"
        "// worth-whole-table: the producer reads every part\n"
        "fn a(rows: &[u8]) { let _ = Reading::of(b\"in\")\n    .rows(rows); }\n")}, errors=1),
    Case("a marker inside a string, or two lines up, justifies nothing", {"src/lib.rs": (
        "use worth_query_host::Reading as R;\n"
        "// worth-whole-table: too far above\n\n"
        "fn a() { let _ = R::of(b\"in\"); }\n"
        "fn b() { let _ = (\"// worth-whole-table: in a string\", R::of(b\"in\")); }\n")}, advisories=2),
    Case("a reason on the same or the preceding line justifies", {"src/lib.rs": (
        "use worth_query_host::Reading;\n"
        "fn a() { let _ = Reading::of(b\"in\"); } // worth-whole-table: catalog is tiny\n"
        "fn b() {\n    // worth-whole-table: every row feeds the total\n"
        "    let _ = Reading::whole_tables(b\"in\");\n}\n")}),
    Case("readings in comments, strings and tests are not scanned", {"src/lib.rs": (
        "// Reading::of(b\"in\").rows(r)\n"
        "const S: &str = \"Reading::of(x).rows(y)\";\n"
        "fn f(rows: &[u8]) { let _ = Reading::for_rows(b\"in\", rows); }\n"
        "#[cfg(test)]\nmod tests { fn t() { let _ = Reading::of(b\"in\").rows(&[]); } }\n")}),
    Case("rows anywhere along a whole-table builder chain is an error", {"src/lib.rs": (
        "use worth_query_host::Reading;\n"
        "// worth-whole-table: seeded producer\n"
        "fn a(ids: &[u8]) { let _ = Reading::of(b\"in\").seed(7).rows(ids); }\n"
        "fn b(ids: &[u8]) { let _ = Reading::whole_tables(b\"in\")\n    .inputs(b\"x\")\n    .rows::<u8>(ids); }\n")},
        errors=2),
    Case("a chain without rows, or rows only inside an argument, stays lawful", {"src/lib.rs": (
        "use worth_query_host::Reading;\n"
        "// worth-whole-table: seeded producer\n"
        "fn a(ids: &[u8]) { let _ = Reading::of(b\"in\").seed(seed(ids.rows(2))); }\n"
        "fn b(ids: &[u8]) -> usize {\n    // worth-whole-table: catalog\n"
        "    let r = Reading::of(b\"in\"); ids.rows(r)\n}\n")}),
]
