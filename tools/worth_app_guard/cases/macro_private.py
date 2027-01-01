from worth_app_guard.cases import Case

CASES = [
    Case("unstored credential actions are platform only", {"src/lib.rs":
        '#[worth_query_host::action(name="app.issue", ephemeral, writes(Record))] fn issue() {}'}, errors=1),
    Case("direct use of the unstored action door", {"src/lib.rs":
        'use worth_query_host::EphemeralAction; fn run() { session.act_ephemeral(Issue {}); }'}, errors=2),
    Case("renaming the action macro cannot enable credentials", {"src/lib.rs":
        'use worth_query_host::action as edit; #[edit(writes(Item), ephemeral)] fn issue() {}'}, errors=1),
    Case("a delivery field may itself be named ephemeral", {"src/lib.rs":
        '#[action(name="app.send", once_per=ephemeral, writes(Record))] fn send() {}'}),
    Case("ordinary actions may declare a canonical delivery key", {"src/lib.rs":
        '#[worth_query_host::action(name="app.send", once_per=delivery)] fn send() {}'}),

    Case("hidden read and schema markers", {"src/lib.rs":
          "use worth_query_decl::{__LinkField, __LowerRow, __unbound, __Used, __UsedQuestion};"}, errors=5),
    Case("macro internals named in code", {"src/lib.rs": (
        "use worth_query_decl::__private::Hidden;\n"
        "fn f() { let _ = worth_query_decl::__derived::check(); }\n")}, errors=2),
    Case("macro internals in a cfg(test) item are still refused", {"src/lib.rs": (
        "#[cfg(test)]\nmod tests { use worth_query_decl::__private; }\n")}, errors=1),
    Case("hidden fingerprint folds and the codec marker, named or renamed", {"src/lib.rs": (
        "struct Hand;\n"
        "const TAG: u64 = worth_value::TypeFingerprint::__derived_new(\"acme.hand\", 1).identity_tag();\n"
        "impl worth_query_decl::__DerivedFieldMarker for Hand {}\n"
        "use worth_query_decl::__DerivedFieldMarker as Marker;\n"
        "fn folded() { let _ = TypeFingerprint::__derived_field; }\n")}, errors=4),
    Case("storage profile and key authority are derive-only", {"src/lib.rs": (
        "use worth_query_decl::__DerivedValue as Allowed;\n"
        "impl worth_query_decl::__KeyRecord for LabelWrapper {}\n"
        "use worth_query_decl::__Emission as Output;\n"
        "fn f() { let _ = EntityDecl::__derived_profile; }\n")}, errors=4),
    Case("internals named in comments and strings", {"src/lib.rs": (
        "// never use __private or __derived_new\nconst S: &str = \"__DerivedFieldMarker\";\n")}),
    Case("identifiers that only contain the names", {"src/lib.rs": (
        "fn x__privately() {}\nfn f(total__derived: u64) -> u64 { total__derived }\n"
        "struct My__DerivedThing;\n")}),
]
