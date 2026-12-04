//! The source ratchet for implicit monotonic observations and Store clock selection.
use crate::{
    config::{diagnostic, under, Code, Diagnostic},
    inputs::Inputs,
    lexical::{test_modules, tokens},
};

const STORE_RUNTIME: &str = "workspaces/worth-store/crates/worth-store/src/physical_runtime";

pub fn check(input: &Inputs) -> Vec<Diagnostic> {
    input
        .files
        .iter()
        .flat_map(|(path, source)| check_file(path, source))
        .collect()
}

fn check_file(path: &str, source: &str) -> Vec<Diagnostic> {
    if !is_production_source(path) {
        return Vec::new();
    }
    let store = under(path, STORE_RUNTIME);
    if !source.contains("elapsed") && !(store && source.contains("system")) {
        return Vec::new();
    }
    let parsed = tokens(source);
    let tests = test_modules(&parsed);
    let store_clock_aliases: Vec<_> = parsed
        .windows(3)
        .filter(|window| store && window[0].text == "MonotonicClock" && window[1].text == "as")
        .map(|window| window[2].text)
        .collect();
    let mut violations = Vec::new();
    for (index, token) in parsed.iter().enumerate() {
        let prior = |offset| index.checked_sub(offset).map(|at| parsed[at].text);
        let message = match token.text {
            "elapsed" if
                prior(1) == Some(".") && parsed.get(index + 1).is_some_and(|next| next.text == "(")
                || prior(1) == Some(":") && prior(2) == Some(":") && prior(3) == Some("Instant")
                => "implicit Instant::elapsed samples the OS clock; use an explicit governed monotonic reading",
            "system" if store && prior(1) == Some(":") && prior(2) == Some(":")
                && prior(3).is_some_and(|owner| owner == "MonotonicClock" || store_clock_aliases.contains(&owner))
                => "Store runtime must use the MonotonicClock injected at admission",
            _ => continue,
        };
        if !tests
            .iter()
            .any(|&(_, start, end)| (start..end).contains(&index))
        {
            violations.push(diagnostic(Code::Clock, path, message));
        }
    }
    violations
}

fn is_production_source(path: &str) -> bool {
    let Some((package, source)) = path.split_once("/src/") else {
        return false;
    };
    if !under(path, "crates") && !under(path, "workspaces") {
        return false;
    }
    let package = package.rsplit('/').next().unwrap_or(package);
    let file = source.rsplit('/').next().unwrap_or(source);
    path.ends_with(".rs")
        && !source
            .split('/')
            .any(|segment| segment == "tests" || segment == "cost" || segment.ends_with("_tests"))
        && !matches!(file, "tests.rs" | "cost.rs" | "test_support.rs")
        && !file.ends_with("_tests.rs")
        && ![
            "-testkit",
            "-test-support",
            "-court-",
            "-certification",
            "-formal-models",
        ]
        .iter()
        .any(|role| package.contains(role))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer_reads_require_an_explicit_observation() {
        let path = "crates/worth-owner/src/deadline.rs";
        assert_eq!(
            check_file(path, "started . elapsed /* ambient */ ()").len(),
            1
        );
        assert_eq!(check_file(path, "Instant :: elapsed(&started)").len(), 1);
        assert!(check_file(path, "clock.now().duration_since(started)").is_empty());
    }

    #[test]
    fn store_can_use_only_its_injected_clock() {
        let path = &format!("{STORE_RUNTIME}/deadline.rs");
        assert_eq!(check_file(path, "MonotonicClock::system().now()").len(), 1);
        assert_eq!(check_file(path, "MonotonicClock::system").len(), 1);
        assert_eq!(
            check_file(
                path,
                "use worth_execution::MonotonicClock as Clock; Clock::system()"
            )
            .len(),
            1,
        );
        assert!(check_file(path, "self.clock.now()").is_empty());
        assert!(check_file(
            path,
            "#[cfg(test)] mod tests { fn fixture() { MonotonicClock::system(); } }"
        )
        .is_empty());
    }
}
