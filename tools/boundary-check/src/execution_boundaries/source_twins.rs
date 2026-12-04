//! Same-path source copies and cross-crate module mounts.
use std::{
    collections::{BTreeMap, HashMap},
    path::{Component, Path, PathBuf},
};

use super::ExecutionSource;
use syn::{punctuated::Punctuated, Expr, Item, Lit, Meta, Token};

pub(super) struct TwinPolicy {
    pub crate_prefix: String,
    pub similarity_percent: usize,
    pub minimum_lines: usize,
    pub allow: BTreeMap<String, String>,
}

impl TwinPolicy {
    pub(super) fn parse(source: &str) -> Result<Self, String> {
        let value: toml::Table =
            toml::from_str(source).map_err(|e| format!("execution-source-twins.toml: {e}"))?;
        let prefix = value
            .get("crate_prefix")
            .and_then(toml::Value::as_str)
            .ok_or("execution-source-twins.toml requires crate_prefix")?;
        let integer = |name, default| match value.get(name) {
            None => Ok(default),
            Some(value) => value
                .as_integer()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| format!("invalid execution-source-twins.toml field {name}")),
        };
        let allow = value
            .get("allow")
            .and_then(toml::Value::as_table)
            .ok_or("execution-source-twins.toml requires an allow table")?
            .iter()
            .map(|(name, value)| {
                value
                    .as_str()
                    .map(|reason| (name.clone(), reason.to_owned()))
                    .ok_or_else(|| {
                        format!("source twin exception {name} requires a written reason")
                    })
            })
            .collect::<Result<_, _>>()?;
        let policy = Self {
            crate_prefix: prefix.to_owned(),
            minimum_lines: integer("minimum_lines", 20)?,
            similarity_percent: integer("similarity_percent", 60)?,
            allow,
        };
        policy.validate()?;
        Ok(policy)
    }

    fn validate(&self) -> Result<(), String> {
        if self.crate_prefix.trim().is_empty()
            || !(1..=100).contains(&self.similarity_percent)
            || self.minimum_lines == 0
            || self.allow.iter().any(|(path, reason)| {
                !path.ends_with(".rs")
                    || reason.trim().is_empty()
                    || !Path::new(path)
                        .components()
                        .all(|part| matches!(part, Component::Normal(_)))
            })
        {
            return Err(
                "execution-source-twins.toml has an invalid family, threshold or reason".into(),
            );
        }
        Ok(())
    }
}

pub(super) fn copies(sources: &[ExecutionSource<'_>], policy: &TwinPolicy) -> Vec<String> {
    let mut by_path: BTreeMap<&str, Vec<&ExecutionSource<'_>>> = BTreeMap::new();
    for source in sources {
        if let Some(path) = source.relative.strip_prefix("src/")
            && !policy.allow.contains_key(path)
        {
            by_path.entry(path).or_default().push(source);
        }
    }
    let mut violations = Vec::new();
    for files in by_path.values().filter(|files| files.len() > 1) {
        let comparable = files
            .iter()
            .map(|file| (*file, normalized_lines(file.text)))
            .filter(|(_, lines)| lines.len() >= policy.minimum_lines)
            .collect::<Vec<_>>();
        for (index, (first, left)) in comparable.iter().enumerate() {
            for (second, right) in &comparable[index + 1..] {
                let identical = identical_line_count(left, right);
                let length = left.len().max(right.len());
                if identical * 100 >= policy.similarity_percent * length {
                    violations.push(format!(
                        "{} and {} share {identical}/{length} source lines. Move the responsibility to the lowest crate that needs it and import it, or rename a genuinely distinct responsibility",
                        first.path, second.path
                    ));
                }
            }
        }
    }
    violations
}

fn normalized_lines(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("//"))
        .collect()
}

fn identical_line_count<'a>(left: &[&'a str], right: &[&'a str]) -> usize {
    let mut occurrences = HashMap::new();
    for line in left {
        *occurrences.entry(*line).or_insert(0usize) += 1;
    }
    right
        .iter()
        .filter(|line| {
            if let Some(remaining) = occurrences.get_mut(*line)
                && *remaining > 0
            {
                *remaining -= 1;
                true
            } else {
                false
            }
        })
        .count()
}

pub(super) fn foreign_mounts(
    sources: &[ExecutionSource<'_>],
    roots: &[&str],
    repository: &Path,
) -> Vec<String> {
    let mut violations = Vec::new();
    for source in sources.iter().filter(|source| source.text.contains("path")) {
        let Ok(file) = syn::parse_file(source.text) else {
            continue;
        };
        let physical = repository.join(source.path);
        let parent = physical.parent().expect("source has a directory");
        let module_dir = if matches!(
            physical.file_name().and_then(|name| name.to_str()),
            Some("mod.rs" | "lib.rs" | "main.rs")
        ) {
            parent.to_owned()
        } else {
            physical.with_extension("")
        };
        module_mounts(&file.items, parent, &module_dir, &mut |base, literal| {
            let target = normalized_path(&base.join(literal));
            let actual = target.canonicalize().unwrap_or(target);
            let owner = roots
                .iter()
                .filter(|root| actual.starts_with(repository.join(root)))
                .max_by_key(|root| root.len());
            if owner.is_some_and(|owner| *owner != source.root) {
                violations.push(format!(
                    "{} mounts {literal} from another crate. Import through its facade",
                    source.path
                ));
            }
        });
    }
    violations
}

fn module_mounts(
    items: &[Item],
    path_base: &Path,
    module_dir: &Path,
    visit: &mut impl FnMut(&Path, &str),
) {
    for item in items {
        let Item::Mod(module) = item else { continue };
        for attribute in &module.attrs {
            visit_mount(&attribute.meta, &mut |literal| visit(path_base, literal));
        }
        if let Some((_, children)) = &module.content {
            let inline = module_dir.join(module.ident.to_string());
            module_mounts(children, &inline, &inline, visit);
        }
    }
}

fn visit_mount(meta: &Meta, visit: &mut impl FnMut(&str)) {
    match meta {
        Meta::NameValue(attr) if attr.path.is_ident("path") => {
            if let Expr::Lit(expr) = &attr.value
                && let Lit::Str(literal) = &expr.lit
            {
                visit(&literal.value());
            }
        }
        Meta::List(attr) if attr.path.is_ident("cfg_attr") => {
            if let Ok(args) = attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            {
                for conditional_attribute in args.iter().skip(1) {
                    visit_mount(conditional_attribute, visit);
                }
            }
        }
        _ => {}
    }
}

fn normalized_path(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                result.pop();
            }
            Component::CurDir => (),
            part => result.push(part),
        }
    }
    result
}
