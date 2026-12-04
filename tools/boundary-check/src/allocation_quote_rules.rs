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
        || source.contains("size_of")
        || source.contains("capacity")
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
    matches!(
        stem,
        "quote"
            | "memory"
            | "funding"
            | "allocation"
            | "sizing"
            | "retained_bytes"
            | "retained_size"
            | "retained_charge"
            | "retention_budget"
    ) || ["_quote", "_funding", "_memory", "_backing", "_construction"]
        .iter()
        .any(|suffix| stem.ends_with(suffix))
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
    const WORD_SIZE: &[&str] = &["size_of", ":", ":", "<", "usize", ">", "(", ")"];
    let word_size = |input: &[Token<'_>]| {
        let prefix = if input
            .first()
            .is_some_and(|t| matches!(t.text, "std" | "core"))
            && matches_tokens(&input[1..], &[":", ":", "mem", ":", ":"])
        {
            6
        } else {
            0
        };
        matches_tokens(&input[prefix..], WORD_SIZE).then_some(prefix + WORD_SIZE.len())
    };
    if matches_tokens(tokens, &["2", "*"]) && word_size(&tokens[2..]).is_some()
        || word_size(tokens).is_some_and(|end| matches_tokens(&tokens[end..], &["*", "2"]))
        || matches_tokens(
            tokens,
            &[
                "Layout", ":", ":", "array", ":", ":", "<", "usize", ">", "(", "2", ")",
            ],
        )
        || matches_tokens(
            tokens,
            &[
                "Charge", ":", ":", "capacity", ":", ":", "<", "usize", ">", "(", "2", ")",
            ],
        )
    {
        return true;
    }
    let header = if matches_tokens(tokens, &["Layout", ":", ":", "new", ":", ":", "<"]) {
        &tokens[7..]
    } else if matches_tokens(tokens, &["size_of", ":", ":", "<"]) {
        &tokens[4..]
    } else {
        return false;
    };
    let ty = |input: &[Token<'_>]| -> Option<usize> {
        if input
            .first()
            .is_some_and(|t| matches!(t.text, "usize" | "AtomicUsize"))
        {
            return Some(1);
        }
        (input
            .first()
            .is_some_and(|t| matches!(t.text, "std" | "core"))
            && matches_tokens(
                &input[1..],
                &[
                    ":",
                    ":",
                    "sync",
                    ":",
                    ":",
                    "atomic",
                    ":",
                    ":",
                    "AtomicUsize",
                ],
            ))
        .then_some(10)
    };
    let Some(first) = header.get(1..).and_then(ty) else {
        return false;
    };
    let tail = &header[1 + first..];
    match header[0].text {
        "[" => matches_tokens(tail, &[";", "2", "]", ">"]),
        "(" if matches_tokens(tail, &[","]) => ty(&tail[1..]).is_some_and(|second| {
            matches_tokens(&tail[1 + second..], &[")", ">"])
                || matches_tokens(&tail[1 + second..], &[",", ")", ">"])
        }),
        _ => false,
    }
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
    fn funding_module_spellings_reject_raw_key_lengths() {
        for stem in [
            "funding",
            "allocation",
            "sizing",
            "retained_size",
            "retained_charge",
            "retention_budget",
            "read_memory",
            "shared_backing",
            "backfill_construction",
        ] {
            let path = format!("crates/worth-example/src/{stem}.rs");
            assert_eq!(check_file(&path, "key.as_str().len()").len(), 1, "{stem}");
        }
    }

    #[test]
    fn alternative_arc_headers_are_rejected() {
        for source in [
            "2 * size_of::<usize>()",
            "size_of::<usize>() * 2",
            "2 * core::mem::size_of::<usize>()",
            "size_of::<[usize; 2]>()",
            "Layout::array::<usize>(2)",
            "Charge::capacity::<usize>(2)",
            "Layout::new::<[core::sync::atomic::AtomicUsize; 2]>()",
            "Layout::new::<(AtomicUsize, AtomicUsize)>()",
        ] {
            let violations = check_file("crates/worth-example/src/funding.rs", source);
            assert_eq!(
                crate::Outcome::Checked(violations).report().1,
                1,
                "{source}"
            );
        }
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
