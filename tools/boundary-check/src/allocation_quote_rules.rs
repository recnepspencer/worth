//! Retained memory must follow the owning type's quote and shared Arc layout.
use crate::{
    config::{diagnostic, governed, Code, Diagnostic},
    inputs::Inputs,
    lexical::{test_modules, tokens, Token},
};

pub fn check(input: &Inputs) -> Vec<Diagnostic> {
    input
        .files
        .iter()
        .flat_map(|(path, source)| check_file(path, source))
        .collect()
}

fn check_file(path: &str, source: &str) -> Vec<Diagnostic> {
    let Some((package, module)) = path.split_once("/src/") else {
        return Vec::new();
    };
    if !governed(path)
        || !(package.starts_with("crates/") || package.contains("/crates/"))
        || !module.ends_with(".rs")
        || module == "allocation_layout.rs" && package == "crates/worth-foundational"
        || module.split('/').any(|part| {
            matches!(part, "tests" | "tests.rs" | "budget_tests")
                || part.ends_with("_tests.rs")
                || part.ends_with("_oracle.rs")
        })
    {
        return Vec::new();
    }
    let funding = module.split('/').any(is_funding_component)
        && !module
            .rsplit('/')
            .next()
            .is_some_and(|leaf| leaf.ends_with("_work.rs"));
    if !(source.contains("ArcInner")
        || source.contains("Layout")
        || funding && source.contains("as_str"))
    {
        return Vec::new();
    }
    let parsed = tokens(source);
    let tests = test_modules(&parsed);
    parsed
        .iter()
        .enumerate()
        .filter_map(|(index, token)| {
            if tests
                .iter()
                .any(|&(_, start, end)| (start..end).contains(&index))
            {
                return None;
            }
            let tail = &parsed[index..];
            let message =
                if funding && matches_tokens(tail, &[".", "as_str", "(", ")", ".", "len", "("]) {
                    "quote the retained value with owned_retained_bytes()"
                } else if token.text == "ArcInner" || manual_arc_header(tail) {
                    "quote Arc backing through worth_foundational::allocation_layout"
                } else {
                    return None;
                };
            let line = source[..token.start]
                .bytes()
                .filter(|&b| b == b'\n')
                .count()
                + 1;
            Some(diagnostic(
                Code::AllocationQuote,
                &format!("{path}:{line}"),
                message,
            ))
        })
        .collect()
}

fn is_funding_component(component: &str) -> bool {
    let stem = component.strip_suffix(".rs").unwrap_or(component);
    stem == "quote"
        || stem == "memory"
        || stem == "retained_bytes"
        || stem.ends_with("_quote")
        || stem.ends_with("_funding")
}

fn matches_tokens(input: &[Token<'_>], expected: &[&str]) -> bool {
    input.get(..expected.len()).is_some_and(|tokens| {
        tokens
            .iter()
            .zip(expected)
            .all(|(token, text)| token.text == *text)
    })
}

fn manual_arc_header(tokens: &[Token<'_>]) -> bool {
    if !matches_tokens(tokens, &["Layout", ":", ":", "new", ":", ":", "<"]) {
        return false;
    }
    let payload = &tokens[7..];
    const HEADERS: &[&[&str]] = &[
        &["(", "usize", ",", "usize", ")", ">"],
        &["[", "usize", ";", "2", "]", ">"],
        &["[", "AtomicUsize", ";", "2", "]", ">"],
        &[
            "[",
            "std",
            ":",
            ":",
            "sync",
            ":",
            ":",
            "atomic",
            ":",
            ":",
            "AtomicUsize",
            ";",
            "2",
            "]",
            ">",
        ],
    ];
    HEADERS.iter().any(|header| matches_tokens(payload, header))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_retained_byte_arithmetic_fails_the_boundary_gate() {
        let violations = check_file(
            "crates/worth-example/src/memory_funding/quote.rs",
            "let a = field.as_str() /* comment */ .len();\nlet b = Layout::new::<[usize; 2]>();\nlet c: ArcInner<T>;",
        );
        let (diagnostics, exit) = crate::Outcome::Checked(violations).report();
        assert_eq!(exit, 1);
        assert_eq!(diagnostics.len(), 3);
        assert!(diagnostics
            .iter()
            .all(|finding| finding.code == Code::AllocationQuote));
    }

    #[test]
    fn wire_width_and_shared_layout_calls_are_accepted() {
        assert!(check_file(
            "crates/worth-example/src/quote.rs",
            "let a = field.owned_retained_bytes(); let b = arc_slice_bytes::<T>(n);"
        )
        .is_empty());
        assert!(check_file(
            "crates/worth-example/src/comparison_work.rs",
            "let a = field.as_str().len();"
        )
        .is_empty());
    }
}
