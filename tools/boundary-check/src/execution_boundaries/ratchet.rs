//! Exact, independently capped counts for the split's forbidden mechanisms.
use std::collections::BTreeMap;

use crate::config::{diagnostic, Code, Diagnostic};

#[derive(Clone, Copy, Debug, Ord, PartialOrd, Eq, PartialEq)]
pub(super) enum Rule {
    Modules,
    Twins,
    Traits,
    Erasure,
    Forwarding,
    Reexports,
    Unreachable,
    Compatibility,
    KernelNames,
}

impl Rule {
    pub(super) const ALL: [Self; 9] = [
        Self::Modules,
        Self::Twins,
        Self::Traits,
        Self::Erasure,
        Self::Forwarding,
        Self::Reexports,
        Self::Unreachable,
        Self::Compatibility,
        Self::KernelNames,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::Modules => "F1",
            Self::Twins => "F2",
            Self::Traits => "F3",
            Self::Erasure => "F4",
            Self::Forwarding => "F5",
            Self::Reexports => "F6",
            Self::Unreachable => "F7",
            Self::Compatibility => "F8",
            Self::KernelNames => "F9",
        }
    }
}

#[derive(Default)]
pub(super) struct Findings {
    by_rule: BTreeMap<Rule, Vec<String>>,
    pub(super) unreachable_modules: Vec<String>,
}

impl Findings {
    pub(super) fn add(&mut self, rule: Rule, detail: String) {
        self.by_rule.entry(rule).or_default().push(detail);
    }

    pub(super) fn extend(&mut self, rule: Rule, details: impl IntoIterator<Item = String>) {
        self.by_rule.entry(rule).or_default().extend(details);
    }

    pub(super) fn count(&self, rule: Rule) -> usize {
        self.details(rule).len()
    }

    pub(super) fn details(&self, rule: Rule) -> &[String] {
        self.by_rule.get(&rule).map_or(&[], Vec::as_slice)
    }

    pub(super) fn counts(&self) -> String {
        Rule::ALL
            .iter()
            .map(|rule| format!("{} = {}\n", rule.id(), self.count(*rule)))
            .collect()
    }

    pub(super) fn check(&self, baseline: &Baseline) -> Vec<Diagnostic> {
        let mut diagnostics = Vec::new();
        for rule in Rule::ALL {
            let count = self.count(rule);
            let maximum = baseline.maximum[&rule];
            if count <= maximum {
                continue;
            }
            let examples = self.by_rule[&rule]
                .iter()
                .take(if rule == Rule::Twins { count } else { 5 })
                .cloned()
                .collect::<Vec<_>>()
                .join("\n  ");
            diagnostics.push(diagnostic(
                Code::ExecutionBoundary,
                rule.id(),
                format!("{count} violations exceed the ceiling {maximum}\n  {examples}"),
            ));
        }
        diagnostics
    }
}

pub(super) struct Baseline {
    maximum: BTreeMap<Rule, usize>,
}

impl Baseline {
    pub(super) fn parse(text: &str) -> Result<Self, String> {
        let value: toml::Table =
            toml::from_str(text).map_err(|e| format!("execution-ratchet-baseline.toml: {e}"))?;
        if value.len() != Rule::ALL.len() {
            return Err("execution-ratchet-baseline.toml requires exactly F1 through F9".into());
        }
        let maximum = Rule::ALL
            .into_iter()
            .map(|rule| {
                let count = value
                    .get(rule.id())
                    .and_then(toml::Value::as_integer)
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or_else(|| format!("{} requires a non-negative ceiling", rule.id()))?;
                if rule == Rule::Twins && count != 0 {
                    return Err("F2 is a hard zero rule".to_owned());
                }
                Ok((rule, count))
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { maximum })
    }

    pub(super) fn regressions(&self, previous: &Self) -> Vec<Diagnostic> {
        self.maximum
            .iter()
            .filter_map(|(rule, count)| {
                let old = previous.maximum[rule];
                (*count > old).then(|| {
                    diagnostic(
                        Code::ExecutionBoundary,
                        rule.id(),
                        format!("ratchet ceiling rose from {old} to {count}"),
                    )
                })
            })
            .collect()
    }
}
