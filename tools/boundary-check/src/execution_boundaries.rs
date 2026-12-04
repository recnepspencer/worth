//! Query execution split ratchets over the shared source inventory.
mod contracts;
mod item_index;
mod item_rules;
mod mechanisms;
mod public_reach;
mod ratchet;
mod recovery_families;
mod source_twins;
mod split_pub_baseline;
#[cfg(test)]
mod tests;

use ratchet::{Baseline, Findings, Rule};

use std::path::Path;

use crate::{
    config::{diagnostic, string, strings, table, Code, Diagnostic, Files, CONFIG},
    inputs::Inputs,
};
use source_twins::TwinPolicy;

#[derive(Clone, Copy)]
struct ExecutionSource<'a> {
    package: &'a str,
    root: &'a str,
    relative: &'a str,
    path: &'a str,
    text: &'a str,
}

fn family_member(package: &str, prefix: &str) -> bool {
    package == prefix
        || package
            .strip_prefix(prefix)
            .is_some_and(|tail| tail.starts_with('-'))
}

fn source_inventory<'a>(
    files: &'a Files,
    roots: &[(&'a str, &'a str)],
) -> Vec<ExecutionSource<'a>> {
    roots
        .iter()
        .flat_map(|&(package, root)| {
            let prefix = format!("{root}/");
            files
                .range(prefix.clone()..)
                .take_while(move |(path, _)| path.starts_with(&prefix))
                .filter(move |(path, _)| {
                    path.ends_with(".rs")
                        && !roots.iter().any(|&(_, nested)| {
                            nested.len() > root.len() && crate::config::under(path, nested)
                        })
                })
                .map(move |(path, text)| ExecutionSource {
                    package,
                    root,
                    relative: &path[root.len() + 1..],
                    path,
                    text,
                })
        })
        .collect()
}

fn package_roots(manifests: &std::collections::BTreeMap<String, toml::Value>) -> Vec<(&str, &str)> {
    manifests
        .iter()
        .filter_map(|(path, value)| {
            let name = value.get("package")?.get("name")?.as_str()?;
            Some((name, path.strip_suffix("/Cargo.toml")?))
        })
        .collect()
}

const TWIN_POLICY: &str = "execution-source-twins.toml";
const RATCHET_POLICY: &str = "execution-ratchets.toml";
const CONTRACT_REGISTRY: &str = "execution-contracts.toml";
const BASELINE: &str = "execution-ratchet-baseline.toml";

fn read<'a>(f: &'a Files, name: &str) -> Result<&'a str, String> {
    f.get(&format!("{CONFIG}{name}"))
        .map(String::as_str)
        .ok_or_else(|| format!("missing execution check configuration {name}"))
}

fn inventory(
    files: &Files,
    manifests: &std::collections::BTreeMap<String, toml::Value>,
    repository: &Path,
) -> Result<Findings, String> {
    let policy = TwinPolicy::parse(read(files, TWIN_POLICY)?)?;
    let ratchet: toml::Value = toml::from_str(read(files, RATCHET_POLICY)?)
        .map_err(|error| format!("{RATCHET_POLICY}: {error}"))?;
    let facade = required_name(&ratchet, "facade")?;
    let kernel = required_name(&ratchet, "kernel")?;
    let identifiers = ratchet
        .get("source_identifier_denials")
        .ok_or("missing source_identifier_denials")?;
    let patterns = strings(identifiers, "patterns");
    if patterns.is_empty()
        || patterns
            .iter()
            .any(|pattern| pattern.trim_matches('*').is_empty())
    {
        return Err("source_identifier_denials requires nonempty identifier patterns".into());
    }
    let allow = strings(identifiers, "allow");
    let registry = contracts::parse(read(files, CONTRACT_REGISTRY)?)?;
    let packages = package_roots(manifests);
    let roots: Vec<_> = packages
        .iter()
        .copied()
        .filter(|(name, _)| family_member(name, &policy.crate_prefix))
        .collect();
    if roots.is_empty() {
        return Err(format!("no packages matched {}", policy.crate_prefix));
    }
    let sources = source_inventory(files, &roots);
    let consumer_sources = source_inventory(files, &consumer_roots(files, &packages)?);
    let all_roots = packages.iter().map(|(_, root)| *root).collect::<Vec<_>>();

    let mut findings = Findings::default();
    findings.extend(Rule::Modules, mechanisms::split_modules(&sources));
    findings.extend(Rule::Twins, source_twins::copies(&sources, &policy));
    findings.extend(
        Rule::Twins,
        source_twins::foreign_mounts(&sources, &all_roots, repository),
    );
    for source in sources
        .iter()
        .filter(|source| source.relative.starts_with("src/"))
    {
        if ["Any", "downcast", "outer_application_any"]
            .iter()
            .any(|word| source.text.contains(word))
        {
            findings.extend(
                Rule::Erasure,
                mechanisms::erasures(&crate::lexical::tokens(source.text))
                    .into_iter()
                    .map(|detail| format!("{}: {detail}", source.path)),
            );
        }
        if source.package == kernel {
            findings.extend(
                Rule::KernelNames,
                mechanisms::feature_identifiers(source.text, &patterns, &allow)
                    .into_iter()
                    .map(|detail| format!("{}: {detail}", source.path)),
            );
        }
    }
    item_rules::inspect_sources(
        &sources,
        &consumer_sources,
        files,
        &packages,
        facade,
        &registry,
        &mut findings,
    )?;
    Ok(findings)
}

fn consumer_roots<'a>(
    files: &Files,
    packages: &[(&'a str, &'a str)],
) -> Result<Vec<(&'a str, &'a str)>, String> {
    let policy: toml::Value = toml::from_str(read(files, "road1.toml")?)
        .map_err(|error| format!("road1.toml: {error}"))?;
    let audience_policy = policy
        .get("rule_contracts")
        .and_then(|contracts| contracts.get("query_audience"))
        .ok_or("road1.toml lacks Query audience policy")?;
    let audiences = table(audience_policy, "audiences");
    let entry_facades: Vec<_> = audiences
        .into_iter()
        .filter(|audience| {
            strings(audience, "allowed_bands")
                .iter()
                .any(|band| band == "entry")
        })
        .map(|audience| string(audience, "package"))
        .collect();
    if entry_facades.is_empty() {
        return Err("road1.toml requires a Query entry audience".into());
    }
    Ok(packages
        .iter()
        .copied()
        .filter(|(name, _)| entry_facades.contains(name))
        .collect())
}

fn required_name<'a>(policy: &'a toml::Value, name: &str) -> Result<&'a str, String> {
    policy
        .get(name)
        .and_then(toml::Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("{RATCHET_POLICY} requires {name}"))
}

pub(super) fn baseline_counts(input: &Inputs, repository: &Path) -> Result<String, String> {
    inventory(&input.files, &input.manifests, repository).map(|findings| findings.counts())
}

pub fn split_pub_baseline(
    input: &Inputs,
    repository: &Path,
    initialize: bool,
) -> Result<String, String> {
    let findings = inventory(&input.files, &input.manifests, repository)?;
    let current = split_pub_baseline::from_findings(&findings, &input.files);
    let previous = input
        .files
        .get(split_pub_baseline::PATH)
        .map(String::as_str);
    split_pub_baseline::update(&current, previous, initialize)
}

pub fn check(
    input: &Inputs,
    repository: &Path,
    previous_revision: Option<&str>,
) -> Vec<Diagnostic> {
    let result: Result<Vec<Diagnostic>, String> = (|| {
        let baseline = Baseline::parse(read(&input.files, BASELINE)?)?;
        let findings = inventory(&input.files, &input.manifests, repository)?;
        let mut violations = findings.check(&baseline);
        violations.extend(split_pub_baseline::check(&findings, &input.files)?);
        let query = package_roots(&input.manifests)
            .into_iter()
            .filter(|(package, _)| family_member(package, "worth-query"))
            .collect::<Vec<_>>();
        violations.extend(recovery_families::check(
            &source_inventory(&input.files, &query),
            &input.files,
            repository,
            previous_revision,
        )?);
        if let Some(revision) = previous_revision
            && let Some(previous) = crate::inputs::read_at_revision(
                repository,
                revision,
                &format!("{CONFIG}{BASELINE}"),
            )?
        {
            violations.extend(baseline.regressions(&Baseline::parse(&previous)?));
        }
        if let Some(revision) = previous_revision
            && let Some(previous) =
                crate::inputs::read_at_revision(repository, revision, split_pub_baseline::PATH)?
        {
            violations.extend(split_pub_baseline::regressions(&input.files, &previous)?);
        }
        Ok(violations)
    })();
    result.unwrap_or_else(|error| {
        vec![diagnostic(
            Code::InputFailure,
            "execution boundaries",
            error,
        )]
    })
}
