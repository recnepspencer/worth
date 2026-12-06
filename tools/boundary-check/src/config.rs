//! Configuration and the stable diagnostic wire contract.
use serde::ser::{SerializeStruct, Serializer};
use serde::Serialize;
use std::collections::BTreeMap;

pub const CONFIG: &str = "tools/boundary-check/config/";
pub fn workspace_manifest(directory: &str) -> String {
    if directory == "." {
        "Cargo.toml".into()
    } else {
        format!("{directory}/Cargo.toml")
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Code {
    Dependency,
    Clippy,
    Clock,
    AllocationQuote,
    Control,
    Construction,
    Reconstruction,
    DocumentRegion,
    DocumentLink,
    OneBuild,
    Topology,
    InputFailure,
    DomainValue,
    TestNaming,
    ExecutionBoundary,
    HostRefusal,
    StoreExecutor,
}
impl Code {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dependency => "BC2001_BAND_DEPENDENCY_VIOLATION",
            Self::Clippy => "BC7009_CANONICAL_ORDER",
            Self::Clock => "BC7015_MONOTONIC_CLOCK",
            Self::AllocationQuote => "BC7016_RETAINED_ALLOCATION_QUOTE",
            Self::Control => "BC7012_CONTROL_SEAL",
            Self::Construction => "BC7013_CERTIFICATION_CONSTRUCTION_SEAL",
            Self::Reconstruction => "BC7014_RECONSTRUCTION_LANE_SEAL",
            Self::DocumentRegion => "BC8008_CONSUMER_DOC_MARKER",
            Self::DocumentLink => "BC8009_CONSUMER_DOC_LINK",
            Self::OneBuild => "BC9001_ONE_BUILD",
            Self::Topology => "BC9002_TEST_TOPOLOGY",
            Self::InputFailure => "BOUNDARY_INPUT_FAILURE",
            Self::DomainValue => "BC9019_DOMAIN_VALUE_REFERENCE",
            Self::TestNaming => "BC9020_SEMANTIC_TEST_NAMING",
            Self::ExecutionBoundary => "BC9021_EXECUTION_BOUNDARY",
            Self::HostRefusal => "BC9022_HOST_REFUSAL_SUMMARY",
            Self::StoreExecutor => "BC9023_STORE_EXECUTOR_SEAL",
        }
    }
    fn legal_home(self) -> &'static str {
        match self {
            Self::Dependency => "tools/boundary-check/config/road1.toml [rule_contracts]",
            Self::Clippy => "tools/boundary-check/src/text_rules.rs; local Clippy configuration must include every root setting",
            Self::AllocationQuote => "crates/worth-foundational/src/allocation_layout.rs; use the backing owner for retained byte quotes",
            Self::Clock => "tools/boundary-check/src/clock_rules.rs; sample the installed clock explicitly",
            Self::Control => "tools/boundary-check/src/seal_rules.rs; Law 1, reach: control references belong only to owners and closed test/certification callers",
            Self::Construction => "tools/boundary-check/config/certification-construction-callers.txt; sealed construction references belong only to owners and the closed caller paths",
            Self::Reconstruction => "tools/boundary-check/config/reconstruction-callers.txt; only exact trust-boundary files may mint reconstruction lanes",
            Self::DocumentRegion => "tools/boundary-check/config/consumer-docs.toml; restore exact marker grammar and byte agreement with the named source",
            Self::DocumentLink => "tools/boundary-check/config/consumer-docs.toml; repair the relative destination or GitHub heading fragment in the named document",
            Self::OneBuild => "tools/boundary-check/src/graph_rules.rs; remove the build predicate or feature declaration and use an owned inert control",
            Self::Topology => "docs/coding-guidelines/iteration_laws.md; plans/database-foundation/test-convention.md; tools/boundary-check/config/test-workspaces.txt; src-court-baseline.json records existing source courts",
            Self::InputFailure => "tools/boundary-check/src/inputs.rs; restore readable Git inputs and offline Cargo metadata before judging boundaries",
            Self::DomainValue => "tools/boundary-check/config/domain-values.toml; domain bindings require a closed source type without references, keys or names",
            Self::HostRefusal => "worth-query-host; provide a disclosure-safe WorthQueryUserFacingRefusal implementation",
            Self::StoreExecutor => "tools/boundary-check/config/store-executor-seal.toml; Store I/O waits in the blocking executor, never on try_lock or an embedded Signal runtime",
            Self::ExecutionBoundary => "tools/boundary-check/config/execution-source-twins.toml; converge the execution split at the responsibility owner",
            Self::TestNaming => "scripts/ci/check_test_naming.py; name Rust source and test modules after the property or behavior they protect, not review rounds",
        }
    }
}
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Diagnostic {
    pub code: Code,
    pub subject: String,
    pub message: String,
    pub legal_home: String,
}
pub fn diagnostic(code: Code, subject: &str, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        code,
        subject: subject.into(),
        message: message.into(),
        legal_home: code.legal_home().into(),
    }
}
pub type Files = BTreeMap<String, String>;
pub fn under(path: &str, directory: &str) -> bool {
    path == directory
        || path
            .strip_prefix(directory.trim_end_matches('/'))
            .is_some_and(|s| s.starts_with('/'))
}
pub fn governed(path: &str) -> bool {
    !["workspaces/worth-store", "crates/worth-proof"]
        .iter()
        .any(|p| under(path, p))
}
pub fn table<'a>(value: &'a toml::Value, key: &str) -> Vec<&'a toml::Value> {
    value
        .get(key)
        .and_then(toml::Value::as_array)
        .map(|v| v.iter().collect())
        .unwrap_or_default()
}
pub fn strings(value: &toml::Value, key: &str) -> Vec<String> {
    table(value, key)
        .iter()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}
pub fn string<'a>(value: &'a toml::Value, key: &str) -> &'a str {
    value.get(key).and_then(toml::Value::as_str).unwrap_or("")
}
pub fn pairs(text: &str) -> Vec<(&str, &str)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once(' '))
        .collect()
}
/// Admit kept policy fields before running graph processes or rules.
pub fn validate_policy(config: &toml::Value) -> Result<(), String> {
    if config.get("dev_only_dependencies").is_some_and(|value| {
        value.as_array().is_none_or(|names| {
            names
                .iter()
                .any(|name| name.as_str().is_none_or(str::is_empty))
        })
    }) {
        return Err("dev_only_dependencies must be a list of package names".into());
    }
    for (section, text_fields, list_fields) in [
        (
            "dependency_denials",
            &["workspace_manifest", "guidance"][..],
            &["sources", "forbidden_targets"][..],
        ),
        (
            "source_dependency_allowlists",
            &["workspace_manifest", "guidance"][..],
            &["sources", "allowed_targets"][..],
        ),
        (
            "dependency_target_allowlists",
            &["workspace_manifest", "target", "guidance"][..],
            &["governed_source_prefixes", "allowed_sources"][..],
        ),
        (
            "source_identifier_denials",
            &["root", "guidance"][..],
            &["forbidden_identifiers"][..],
        ),
    ] {
        let Some(value) = config.get(section) else {
            continue;
        };
        let rules = value
            .as_array()
            .ok_or_else(|| format!("{section} must be a table array"))?;
        for rule in rules {
            if let Some(contracts) = rule.get("dependency_contracts") {
                let contracts = contracts
                    .as_array()
                    .ok_or("dependency_contracts must be a table array")?;
                for contract in contracts {
                    if ["target", "version_requirement"]
                        .iter()
                        .any(|k| contract.get(*k).and_then(toml::Value::as_str).is_none())
                        || contract
                            .get("uses_default_features")
                            .and_then(toml::Value::as_bool)
                            .is_none()
                        || contract
                            .get("features")
                            .and_then(toml::Value::as_array)
                            .is_none_or(|a| a.iter().any(|v| v.as_str().is_none()))
                    {
                        return Err("invalid dependency contract".into());
                    }
                }
            }
            for key in text_fields {
                if rule.get(*key).and_then(toml::Value::as_str).is_none() {
                    return Err(format!("{section}.{key} must be a string"));
                }
            }
            for key in list_fields {
                if rule
                    .get(*key)
                    .and_then(toml::Value::as_array)
                    .is_none_or(|a| a.iter().any(|v| v.as_str().is_none()))
                {
                    return Err(format!("{section}.{key} must be a string array"));
                }
            }
            for key in [
                "source_prefixes",
                "exclude_sources",
                "forbidden_target_prefixes",
                "exclude_paths",
                "forbidden_identifier_fragments",
            ] {
                if rule.get(key).is_some_and(|v| {
                    v.as_array()
                        .is_none_or(|a| a.iter().any(|v| v.as_str().is_none()))
                }) {
                    return Err(format!("{section}.{key} must be a string array"));
                }
            }
        }
    }
    Ok(())
}
pub fn validate_auxiliary(name: &str, value: &toml::Value) -> Result<(), String> {
    let fields: &[(&str, &[&str])] = match name {
        "runtime-roots.toml" => &[("roots", &["type"])],
        "consumer-docs.toml" => &[
            (
                "compiled_sources",
                &["name", "crate_root", "target", "source"],
            ),
            ("facts", &["id", "manifest", "item", "document"]),
        ],
        "court-frontier-splits.toml" => &[("splits", &["court", "area"])],
        _ => &[],
    };
    if name == "runtime-roots.toml" && value.get("roots").is_none() {
        return Err("runtime root registry missing".into());
    }
    if name == "consumer-docs.toml"
        && value
            .get("documents")
            .and_then(toml::Value::as_array)
            .is_none_or(|a| a.iter().any(|v| v.as_str().is_none()))
    {
        return Err("consumer documents must be a string array".into());
    }
    for (key, strings) in fields {
        if let Some(rows) = value.get(*key) {
            let rows = rows
                .as_array()
                .ok_or_else(|| format!("{name}.{key} must be a table array"))?;
            if rows.iter().any(|r| {
                strings
                    .iter()
                    .any(|k| r.get(*k).and_then(toml::Value::as_str).is_none())
            }) {
                return Err(format!("{name}.{key} has invalid fields"));
            }
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_policy_arrays_are_refused_before_rules_run() {
        assert!(validate_policy(&toml::from_str("[[dependency_denials]]\nworkspace_manifest='Cargo.toml'\nsources=[]\nforbidden_targets=[]\nguidance='closed'").unwrap()).is_ok());
        assert!(
            validate_policy(&toml::from_str("dependency_denials='disabled'").unwrap()).is_err()
        );
        assert!(validate_auxiliary(
            "consumer-docs.toml",
            &toml::from_str("documents='disabled'").unwrap()
        )
        .is_err());
    }
    #[test]
    fn diagnostics_preserve_wire_identifiers_and_point_to_their_current_owner() {
        for (code, wire, owner) in [
            (
                Code::Dependency,
                "BC2001_BAND_DEPENDENCY_VIOLATION",
                "tools/boundary-check/config/road1.toml",
            ),
            (
                Code::Clippy,
                "BC7009_CANONICAL_ORDER",
                "tools/boundary-check/src/text_rules.rs",
            ),
            (
                Code::Control,
                "BC7012_CONTROL_SEAL",
                "tools/boundary-check/src/seal_rules.rs",
            ),
            (
                Code::Construction,
                "BC7013_CERTIFICATION_CONSTRUCTION_SEAL",
                "tools/boundary-check/config/certification-construction-callers.txt",
            ),
            (
                Code::DocumentRegion,
                "BC8008_CONSUMER_DOC_MARKER",
                "tools/boundary-check/config/consumer-docs.toml",
            ),
            (
                Code::DocumentLink,
                "BC8009_CONSUMER_DOC_LINK",
                "tools/boundary-check/config/consumer-docs.toml",
            ),
            (
                Code::OneBuild,
                "BC9001_ONE_BUILD",
                "tools/boundary-check/src/graph_rules.rs",
            ),
            (
                Code::Topology,
                "BC9002_TEST_TOPOLOGY",
                "docs/coding-guidelines/iteration_laws.md",
            ),
            (
                Code::InputFailure,
                "BOUNDARY_INPUT_FAILURE",
                "tools/boundary-check/src/inputs.rs",
            ),
            (
                Code::DomainValue,
                "BC9019_DOMAIN_VALUE_REFERENCE",
                "tools/boundary-check/config/domain-values.toml",
            ),
            (
                Code::TestNaming,
                "BC9020_SEMANTIC_TEST_NAMING",
                "scripts/ci/check_test_naming.py",
            ),
        ] {
            let json = serde_json::to_value(diagnostic(code, "subject", "message")).unwrap();
            assert_eq!(json.as_object().unwrap().len(), 4);
            assert_eq!(json["code"], wire);
            assert_eq!(json["subject"], "subject");
            assert_eq!(json["message"], "message");
            assert!(json["legal_home"].as_str().unwrap().starts_with(owner));
        }
    }
}
#[derive(Default)]
pub struct Metadata {
    pub packages: Vec<Package>,
    pub workspace_members: Vec<String>,
    pub resolve: Option<Resolve>,
}
#[derive(Default)]
pub struct Package {
    pub id: String,
    pub name: String,
    pub manifest_path: String,
    pub dependencies: Vec<Dependency>,
    pub targets: Vec<Target>,
}
#[derive(Default)]
pub struct Dependency {
    pub name: String,
    pub kind: Option<String>,
    pub req: String,
    pub uses_default_features: bool,
    pub features: Vec<String>,
}
#[derive(Default)]
pub struct Target {
    pub name: String,
    pub kind: Vec<String>,
    pub src_path: String,
}
#[derive(Default)]
pub struct Resolve {
    pub nodes: Vec<Node>,
}
#[derive(Default)]
pub struct Node {
    pub id: String,
    pub deps: Vec<Edge>,
}
#[derive(Default)]
pub struct Edge {
    pub pkg: String,
    pub dep_kinds: Vec<Kind>,
}
#[derive(Default)]
pub struct Kind {
    pub kind: Option<String>,
}

impl Serialize for Diagnostic {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("Diagnostic", 4)?;
        state.serialize_field("code", self.code.as_str())?;
        state.serialize_field("subject", &self.subject)?;
        state.serialize_field("message", &self.message)?;
        state.serialize_field("legal_home", &self.legal_home)?;
        state.end()
    }
}
