from worth_app_guard.cases import Case

WORKSPACE = """[workspace]
members = ["crates/*"]

[workspace.dependencies]
worth = { git = "https://example.invalid/worth" }
host = { git = "https://example.invalid/worth", package = "worth" }
worth-build-model = { path = "crates/worth-build-model" }
{extra}
"""
MEMBER = """[package]
name = "{name}"
version = "0.1.0"

[dependencies]
{deps}
"""


def workspace(extra: str, deps: str, src: str) -> dict[str, str]:
    return {
        "Cargo.toml": WORKSPACE.replace("{extra}", extra),
        "crates/worth-build-model/Cargo.toml": MEMBER.format(name="worth-build-model", deps=""),
        "crates/worth-build-model/src/lib.rs": "pub struct Model;\n",
        "crates/app/Cargo.toml": MEMBER.format(name="app", deps=deps),
        "crates/app/src/lib.rs": src,
    }


CASES = [
    Case("role imports in combined checkout", {
        "Cargo.toml": '[package]\nname = "app"\n[dev-dependencies]\nhost = { package = "worth-query-host", path = "internal" }\n',
        "src/lib.rs": "use host::Session;\nuse worth_query_decl::WorthEntity;\n",
    }, errors=3),
    *[Case(f"settlement through {kind}", {
        "Cargo.toml": f'[package]\nname = "app"\n[{kind}]\nhidden = {{ package = "worth-query-settle", path = "internal"{flags} }}\n',
    }, errors=1) for kind, flags in [
        ("dependencies", ", optional = true"), ("dev-dependencies", ""),
        ("build-dependencies", ""), ("target.'cfg(unix)'.build-dependencies", ""),
    ]],
    Case("inherited renamed settlement dependency", workspace(
        'engine = { package = "worth-query-settle", version = "0.1" }',
        "engine.workspace = true", "use engine::Lowered;\n",
    ), errors=3),
    Case("direct derive dependency", {
        "Cargo.toml": '[package]\nname = "app"\n[dependencies]\nworth-macros = "1"\n',
        "src/lib.rs": "use worth::prelude::WorthEntity;\n",
    }, errors=1),
    Case("direct internal runtime dependency", {
        "Cargo.toml": '[package]\nname = "app"\n[dependencies]\nworth-query-runtime = "1"\n',
        "src/lib.rs": "use worth_query_runtime::Core;\n",
    }, errors=2),
    Case("platform descriptors and expansion details", {
        "src/lib.rs": "use worth::lowering::FieldDecl;\n"
                      "use worth::{prelude::WorthEntity, __private as internals};\n",
    }, errors=2),
    Case("aliased declaration crate", {
        "Cargo.toml": '[package]\nname = "app"\n[dependencies]\nd = { package = "worth", version = "1" }\n',
        "src/lib.rs": "use d as decl;\nuse decl::lowering;\n",
    }, errors=1),
    Case("grouped self rename and raw module identifier", {
        "src/lib.rs": "use worth::{self as decl, WorthEntity};\n"
                      "use decl::r#__private::ProgramParts;\n",
    }, errors=1),
    Case("a lawful declaration can have a local rename", {
        "src/lib.rs": "use worth::prelude::{WorthEntity as lowering};\n",
    }),
    Case("direct core dependency and import", {
        "Cargo.toml": '[package]\nname = "app"\n\n[dependencies]\nworth-id = "0.1"\n',
        "src/lib.rs": "use worth_id::ScopeKey;\n",
    }, errors=2),
    Case("core crate inherited through workspace.dependencies", workspace(
        'relational = { git = "https://example.invalid/worth", package = "worth-relational" }',
        "relational.workspace = true\nworth-build-model.workspace = true",
        "use relational::Graph;\nuse worth_build_model::Model;\n",
    ), errors=3),  # the workspace entry, the member's inheriting key, and `relational::`
    Case("renamed and target-specific core dependencies", {
        "Cargo.toml": ('[package]\nname = "app"\n\n[dependencies]\nids = { version = "0.1", package = "worth-id" }\n'
                       "\n[target.'cfg(unix)'.dependencies]\nworth-exec = \"0.1\"\n"),
        "src/lib.rs": "fn f() { let _ = ids::ScopeKey::__from_raw_storage(1); let _ = ::worth_exec::Work::new; }\n",
    }, errors=4),
    Case("facades, aliases and local worth-* members are lawful", workspace(
        "", "worth.workspace = true\nhost.workspace = true\nworth-build-model.workspace = true",
        "use worth::prelude::Session;\nuse host::ops::MemoWriter;\nuse worth_build_model::Model;\n",
    )),
    Case("crate names in comments, strings, tests and local modules", {
        "src/lib.rs": (
            "// use worth_id::ScopeKey;\n"
            'const NOTE: &str = "worth_relational::Graph";\n'
            "mod worth_util;\nuse crate::worth_util::helper;\nuse worth_util::helper as h;\n"
            "#[cfg(test)]\nmod tests { use worth_id::ScopeKey; }\n"),
        "src/worth_util.rs": "pub fn helper() {}\n",
        "tests/suite.rs": "use worth_relational::Graph;\n",
    }),
    Case("a git dependency is never exempted by a local crate of the same name", {
        "Cargo.toml": '[workspace]\nmembers = ["crates/*"]\n',
        "crates/worth-id/Cargo.toml": MEMBER.format(name="worth-id", deps=""),
        "crates/worth-id/src/lib.rs": "pub struct Local;\n",
        "crates/app/Cargo.toml": MEMBER.format(
            name="app", deps='ids = { git = "https://example.invalid/worth", package = "worth-id" }'),
        "crates/app/src/lib.rs": "use ids::ScopeKey;\n",
    }, errors=2),
    Case("a path dependency inside the root is local without being a listed member", {
        "Cargo.toml": '[workspace]\nmembers = ["crates/app"]\n',
        "crates/worth-build-model/Cargo.toml": MEMBER.format(name="worth-build-model", deps=""),
        "crates/worth-build-model/src/lib.rs": "pub struct Model;\n",
        "crates/app/Cargo.toml": MEMBER.format(
            name="app", deps='worth-build-model = { path = "../worth-build-model" }'),
        "crates/app/src/lib.rs": "use worth_build_model::Model;\n",
    }),
    Case("one package's local module does not exempt another package's import", {
        "Cargo.toml": '[workspace]\nmembers = ["crates/*"]\n',
        "crates/a/Cargo.toml": MEMBER.format(name="a", deps=""),
        "crates/a/src/lib.rs": "mod ids { pub struct Local; }\nuse ids::Local;\n",
        "crates/b/Cargo.toml": MEMBER.format(
            name="b", deps='ids = { git = "https://example.invalid/worth", package = "worth-id" }'),
        "crates/b/src/lib.rs": "use ids::ScopeKey;\n",
    }, errors=2),
]
