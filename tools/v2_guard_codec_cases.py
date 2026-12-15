"""Codec bans and the folded choke-point gate, each planted in the self-test's scratch tree."""

TOML = "toml is forbidden"
JSON = "serde_json is banned outside worth-http's listed JSON edges"
DEFAULT = "`#[serde(default)]` is banned"

CODEC_CASES = [
    ("toml source", "crates/worth-exec/src/budget.rs", "\nuse ", "\nuse toml::Table;\nuse ",
     "toml is banned in the core"),
    ("toml_edit source", "crates/worth-http/src/worker.rs", "\nuse ",
     "\nfn edit(d: &mut toml_edit::DocumentMut) { d.clear(); }\nuse ", "toml is banned in the core"),
    ("toml production edge", "crates/worth-exec/Cargo.toml", "[dev-dependencies]",
     '[dependencies]\nconfig = { package = "toml", version = "1" }\n[dev-dependencies]',
     "toml is forbidden in the production dependencies of worth-exec"),
    ("toml_edit build edge", "crates/worth-http/Cargo.toml", "[dev-dependencies]",
     '[build-dependencies]\ntoml_edit = "0.25"\n[dev-dependencies]',
     "toml_edit is forbidden in the production dependencies of worth-http"),
    ("serde default in src", "crates/worth-http/src/binary.rs", "#[serde(transparent)]",
     "#[serde(transparent)]\n#[serde(rename_all = \"snake_case\", default)]", DEFAULT),
    ("serde default on a field", "crates/worth-http/src/binary.rs", "#[serde(transparent)]",
     "#[serde(transparent)]\nstruct Late { #[ serde ( default = \"zero\" ) ] at: u64 }", DEFAULT),
    ("serde default in tests", "crates/worth-http/tests/suite.rs", "\nmod suite",
     "\n#[derive(serde::Deserialize)]\nstruct Wire { #[serde(default)] at: u64 }\nmod suite", DEFAULT),
    ("unlisted worth-http json import", "crates/worth-http/src/worker.rs", "\nuse ",
     "\nuse serde_json::Value;\nuse ", JSON),
    ("unlisted worth-http json path", "crates/worth-http/src/router/media/upload.rs", "\nuse ",
     "\nfn parse(b: &[u8]) -> bool { serde_json::from_slice::<u8>(b).is_ok() }\nuse ", JSON),
    ("choke point folded into the guard", "crates/worth-http/src/server.rs", "\nuse ",
     "\nfn enroll(h: &H) { h.register_principal(); }\nuse ", "choke_audit: crates/worth-http/src/server.rs:"),
]

# Legitimate code beside each ban: none may add a report.
CODEC_CONTROLS = [
    ("toml as dev tooling", "crates/worth-http/Cargo.toml", "[dev-dependencies]\n",
     '[dev-dependencies]\ntoml = "1"\n', TOML),
    ("toml in prose and strings", "crates/worth-exec/src/budget.rs", "\nuse ",
     '\n// Read toml_edit output? No: toml is not a core codec.\nconst NOTE: &str = "toml";\nuse ', "toml is banned"),
    ("other serde attributes", "crates/worth-http/src/binary.rs", "#[serde(transparent)]",
     "#[serde(transparent)]\n#[serde(rename = \"defaulted\", deny_unknown_fields)]", DEFAULT),
    ("json in a listed edge", "crates/worth-http/src/wire.rs", "\nuse ",
     "\nfn parse(b: &[u8]) -> bool { serde_json::from_slice::<u8>(b).is_ok() }\nuse ", JSON),
]
