//! Closed caller sets for named test controls and certification factories.
mod reconstruction;
use crate::{
    config::*,
    inputs::Inputs,
    lexical::{close, generic_end, tokens, Token},
};
use std::collections::{BTreeMap, BTreeSet};
mod factory_ownership;
use factory_ownership::FACTORIES;
fn owner(input: &Inputs, path: &str) -> Option<String> {
    input
        .manifests
        .iter()
        .filter(|(_, value)| value.get("package").is_some())
        .filter_map(|(p, _)| p.strip_suffix("Cargo.toml"))
        .filter(|p| path.starts_with(p))
        .max_by_key(|p| p.len())
        .map(str::to_owned)
        .or_else(|| path.split_once("/src/").map(|(p, _)| format!("{p}/")))
}
fn test_name(name: &str) -> bool {
    (name.ends_with("_for_test") || name.ends_with("ForTest"))
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || !c.is_ascii())
}
fn permitted(path: &str, owners: &BTreeSet<String>, callers: &BTreeSet<(&str, &str)>) -> bool {
    owners.iter().any(|o| {
        if o.ends_with('/') {
            path.starts_with(o)
        } else {
            path == o
        }
    }) || owners.iter().any(|o| callers.contains(&(o.as_str(), path)))
}
#[derive(Clone, Copy)]
struct Definition {
    name: usize,
    end: usize,
    module: bool,
}

impl Definition {
    fn at(name: usize) -> Self {
        Self {
            name,
            end: name,
            module: false,
        }
    }
}

// Definition positions establish ownership but cannot establish use.
fn declarations(t: &[Token<'_>]) -> (Vec<Definition>, Vec<Definition>) {
    let (mut names, mut aliases) = (Vec::new(), Vec::new());
    let mut generic_until = 0;
    for (i, w) in t.windows(2).enumerate() {
        match w[0].text {
            "fn" | "struct" | "enum" | "trait" | "type" | "const" | "static" | "mod" | "union"
            | "macro" | "!" | "use" | "extern" | "impl" => {}
            _ => continue,
        }
        if w[0].end - w[0].start != w[0].text.len() || i > 0 && t[i - 1].text == "'" {
            continue; // Raw identifiers and lifetime names are not item keywords.
        }
        let header = i + if w[0].text == "impl" { 1 } else { 2 };
        if ["fn", "struct", "enum", "trait", "type", "union", "impl"].contains(&w[0].text)
            && t.get(header).is_some_and(|t| t.text == "<")
        {
            generic_until = generic_until.max(generic_end(t, header));
        }
        if w[0].text != "use"
            && !w[1]
                .text
                .chars()
                .next()
                .is_some_and(|c| c == '_' || c.is_alphabetic() || !c.is_ascii())
        {
            continue;
        }
        if w[0].text == "const"
            && (i < generic_until
                || i > 0 && t[i - 1].text == "*"
                || t.get(i + 2).is_none_or(|t| t.text != ":"))
        {
            continue;
        }
        if [
            "fn", "struct", "enum", "trait", "type", "const", "static", "mod", "union", "macro",
        ]
        .contains(&w[0].text)
            || w[0].text == "!" && i > 0 && t[i - 1].text == "macro_rules"
        {
            let name = i + if w[0].text == "static" && w[1].text == "mut" {
                2
            } else {
                1
            };
            if t.get(name).is_some_and(|t| test_name(t.text)) {
                let mut definition = Definition::at(name);
                definition.module = w[0].text == "mod";
                if !definition.module {
                    definition.end = definition_end(t, name, w[0].text);
                }
                names.push(definition);
            }
        }
        if ["struct", "enum", "union"].contains(&w[0].text) {
            let mut at = i + 2;
            while at < t.len() && t[at].text != ";" {
                match t[at].text {
                    "<" => at = generic_end(t, at),
                    "{" => {
                        members(t, at, w[0].text == "enum", &mut names);
                        break;
                    }
                    "(" | "[" => at = close(t, at),
                    _ => {}
                }
                at += 1;
            }
        }
        if w[0].text == "use" || w[0].text == "extern" && w[1].text == "crate" {
            let end = (i + 1..t.len())
                .find(|j| t[*j].text == ";")
                .unwrap_or(t.len());
            aliases.extend(
                (i..end.saturating_sub(1))
                    .filter(|&j| t[j].text == "as" && test_name(t[j + 1].text))
                    .map(|j| Definition::at(j + 1)),
            );
        }
    }
    names.extend(
        t.windows(5)
            .enumerate()
            .filter(|(_, w)| {
                w[0].text == "#"
                    && w[1].text == "["
                    && w[2].text == "proc_macro_derive"
                    && w[3].text == "("
                    && test_name(w[4].text)
            })
            .map(|(i, _)| Definition::at(i + 4)),
    );
    (names, aliases)
}

fn definition_end(t: &[Token<'_>], name: usize, kind: &str) -> usize {
    let mut at = name + 1;
    let mut expression = false;
    while at < t.len() {
        match t[at].text {
            ";" => return at,
            "{" if matches!(
                kind,
                "fn" | "struct" | "enum" | "union" | "trait" | "macro" | "!"
            ) =>
            {
                return close(t, at);
            }
            "(" | "[" if kind == "!" => return close(t, at),
            "=" => expression = true,
            "<" if !expression => at = generic_end(t, at),
            _ => at = close(t, at),
        }
        at += 1;
    }
    name
}

fn members(t: &[Token<'_>], open: usize, variants: bool, names: &mut Vec<Definition>) {
    let (mut at, mut first) = (open + 1, true);
    while at < close(t, open) {
        if t[at].text == "<" {
            at = generic_end(t, at) + 1;
            continue;
        }
        if t[at].text == "#" && t.get(at + 1).is_some_and(|t| t.text == "[") {
            at = close(t, at + 1) + 1;
            continue;
        }
        if variants && first && t[at].text != "," {
            if test_name(t[at].text) {
                names.push(Definition::at(at));
            }
            if t.get(at + 1).is_some_and(|t| t.text == "{") {
                members(t, at + 1, false, names);
            }
            first = false;
        } else if !variants
            && test_name(t[at].text)
            && t.get(at + 1).is_some_and(|t| t.text == ":")
            && t.get(at + 2).is_none_or(|t| t.text != ":")
        {
            names.push(Definition::at(at));
        }
        if t[at].text == "," {
            first = true;
        }
        at = close(t, at) + 1;
    }
}
/// Factory caller policies use boundary classes rather than Rust identifiers.
pub(crate) fn listed_public_factories(files: &Files) -> BTreeSet<(&'static str, &'static str)> {
    let classes = |name: &str| {
        files
            .get(&format!("{CONFIG}{name}"))
            .map_or_else(BTreeSet::new, |text| {
                pairs(text).into_iter().map(|(class, _)| class).collect()
            })
    };
    let factories = classes("certification-construction-callers.txt");
    let interim = classes("interim-checkpoint-callers.txt");
    FACTORIES
        .iter()
        .filter_map(|&name| {
            let (class, owner) = factory_ownership::ownership(name);
            let caller_classes = if name == "WorthQueryInterimCheckpointRestore" {
                &interim
            } else {
                &factories
            };
            caller_classes.contains(class).then_some((owner, name))
        })
        .collect()
}

pub fn check(input: &Inputs) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let sources: Vec<_> = input
        .files
        .iter()
        .filter(|(p, s)| {
            p.ends_with(".rs")
                && (s.contains("_for_test")
                    || s.contains("ForTest")
                    || FACTORIES.iter().any(|n| s.contains(n)))
        })
        .map(|(p, s)| (p, tokens(s)))
        .collect();
    let mut doors: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    let mut renamed = Vec::new();
    let declarations: Vec<_> = sources
        .iter()
        .map(|(path, t)| {
            let (mut definitions, aliases) = declarations(t);
            if let Some(owner) = owner(input, path) {
                for definition in &definitions {
                    doors
                        .entry(t[definition.name].text)
                        .or_default()
                        .insert(owner.clone());
                }
                renamed.extend(aliases.iter().map(|d| (t[d.name].text, owner.clone())));
            }
            definitions.extend(aliases);
            definitions
        })
        .collect();
    // Re-exporting an existing name cannot adopt its original owner's door.
    for (name, owner) in renamed {
        doors.entry(name).or_insert_with(|| BTreeSet::from([owner]));
    }
    let controls: BTreeSet<_> = pairs(input.text(&format!("{CONFIG}control-callers.txt")))
        .into_iter()
        .collect();
    let factories: BTreeSet<_> =
        pairs(input.text(&format!("{CONFIG}certification-construction-callers.txt")))
            .into_iter()
            .collect();
    let interim: BTreeSet<_> =
        pairs(input.text(&format!("{CONFIG}interim-checkpoint-callers.txt")))
            .into_iter()
            .collect();
    let mut used = BTreeSet::new();
    for ((path, t), definitions) in sources.iter().zip(&declarations) {
        let mut names = BTreeSet::new();
        for (index, token) in t.iter().enumerate() {
            let name = token.text;
            if !test_name(name) && !FACTORIES.contains(&name) {
                continue;
            }
            names.insert(name);
            if used.contains(name) || !doors.contains_key(name) {
                continue;
            }
            if !definitions
                .iter()
                .any(|d| t[d.name].text == name && (d.name..=d.end).contains(&index))
            {
                used.insert(name);
            }
        }
        for name in &names {
            if let Some(owners) = doors.get(*name)
                && !permitted(path, owners, &controls)
            {
                out.push(diagnostic(
                    Code::Control,
                    path,
                    format!("control `{name}` requires its owner or an exact caller"),
                ));
            }
            if FACTORIES.contains(name) {
                let (class, owner) = factory_ownership::ownership(name);
                let callers = if *name == "WorthQueryInterimCheckpointRestore" {
                    &interim
                } else {
                    &factories
                };
                if !path.starts_with(owner) && !callers.contains(&(class, path.as_str())) {
                    out.push(diagnostic(
                        Code::Construction,
                        path,
                        format!("factory `{name}` requires its owner or an exact caller"),
                    ));
                }
            }
        }
    }
    for ((path, t), definitions) in sources.iter().zip(&declarations) {
        for definition in definitions {
            let name = t[definition.name].text;
            // Modules are mounted by their declarations and may use `super`
            // without a named reference to the module itself.
            if !definition.module && doors.contains_key(name) && !used.contains(name) {
                out.push(diagnostic(
                    Code::Control,
                    path,
                    format!(
                        "test door `{name}` has no references outside its definition; delete it"
                    ),
                ));
            }
        }
    }
    out.extend(reconstruction::check(input));
    out
}
#[cfg(test)]
mod interim_tests;
#[cfg(test)]
mod tests;
