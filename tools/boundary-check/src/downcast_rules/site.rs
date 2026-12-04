//! Source identities and call chains, including Rust written inside macro arguments.
use std::collections::BTreeMap;

use crate::lexical::{close, generic_end, tokens, Token};

pub(super) struct Site<'a> {
    pub path: &'a str,
    pub identity: String,
    line: usize,
    pub panic: Option<&'a str>,
}

impl Site<'_> {
    pub fn location(&self) -> String {
        format!("{}:{}", self.path, self.line)
    }
}

pub(super) fn scan<'a>(
    path: &'a str,
    source: &'a str,
    test_scopes: &[(String, usize, usize)],
) -> Vec<Site<'a>> {
    let stream = tokens(source);
    let scopes = function_scopes(&stream);
    let court_modules: Vec<_> = stream
        .windows(3)
        .enumerate()
        .filter_map(|(at, item)| {
            (item[0].text == "mod" && item[1].text.contains("_for_test") && item[2].text == "{")
                .then(|| at + 2..close(&stream, at + 2))
        })
        .collect();
    let parens: BTreeMap<_, _> = stream
        .iter()
        .enumerate()
        .filter(|(_, token)| token.text == "(")
        .map(|(at, _)| (close(&stream, at), at))
        .collect();
    let mut occurrences = BTreeMap::new();
    let mut sites = Vec::new();
    for (index, token) in stream.iter().enumerate() {
        if !matches!(token.text, "downcast" | "downcast_ref" | "downcast_mut")
            || court_modules.iter().any(|scope| scope.contains(&index))
            || test_scopes
                .iter()
                .any(|(_, start, end)| (*start..*end).contains(&token.start))
        {
            continue;
        }
        let end = call_end(&stream, index);
        let qualified =
            index >= 2 && stream[index - 1].text == ":" && stream[index - 2].text == ":";
        if end.is_none() && !qualified {
            continue;
        }
        let scope = scopes
            .iter()
            .rev()
            .find(|scope| (scope.1..scope.2).contains(&index));
        if scopes
            .iter()
            .any(|(name, start, end)| name.contains("_for_test") && (*start..*end).contains(&index))
        {
            continue;
        }
        let name = scope.map_or("<item>", |(name, ..)| *name);
        let start = if index >= 2 && stream[index - 1].text == "." {
            index - 2
        } else {
            index
        };
        let call = stream[start..=end.unwrap_or(index)]
            .iter()
            .map(|token| token.text)
            .collect::<String>();
        let occurrence = occurrences.entry(format!("{name}::{call}")).or_insert(0);
        *occurrence += 1;
        sites.push(Site {
            path,
            identity: format!("{name}::{call}#{occurrence}"),
            line: source[..token.start]
                .bytes()
                .filter(|byte| *byte == b'\n')
                .count()
                + 1,
            panic: end.and_then(|end| chain_panic(&stream, &parens, end)),
        });
    }
    sites
}

fn call_end(stream: &[Token<'_>], method: usize) -> Option<usize> {
    let mut at = method + 1;
    if stream
        .get(at..at + 3)
        .is_some_and(|t| t[0].text == ":" && t[1].text == ":" && t[2].text == "<")
    {
        at = generic_end(stream, at + 2) + 1;
    }
    (stream.get(at)?.text == "(").then(|| close(stream, at))
}

fn chain_panic<'a>(
    stream: &[Token<'a>],
    parens: &BTreeMap<usize, usize>,
    mut end: usize,
) -> Option<&'a str> {
    loop {
        match stream.get(end + 1)?.text {
            "." => {
                let method = end + 2;
                let name = stream.get(method)?.text;
                end = call_end(stream, method)?;
                let explicit_panic = matches!(name, "unwrap_or_else" | "or_else" | "map_err")
                    && stream[method + 1..end].windows(2).any(|pair| {
                        matches!(
                            pair[0].text,
                            "panic" | "unreachable" | "todo" | "unimplemented"
                        ) && pair[1].text == "!"
                    });
                if matches!(
                    name,
                    "unwrap" | "expect" | "unwrap_err" | "expect_err" | "unwrap_unchecked"
                ) || explicit_panic
                {
                    return Some(name);
                }
            }
            ")" if parens.get(&(end + 1)).is_some_and(|open| {
                // A grouping parenthesis preserves the receiver. A call
                // argument does not, e.g. Some(value.downcast()).unwrap().
                *open == 0
                    || matches!(
                        stream[*open - 1].text,
                        "=" | "(" | "[" | "{" | "," | ";" | "|" | ">" | "return"
                    )
            }) =>
            {
                end += 1
            }
            _ => return None,
        }
    }
}

fn function_scopes<'a>(stream: &[Token<'a>]) -> Vec<(&'a str, usize, usize)> {
    let mut scopes = Vec::new();
    for (at, _) in stream.iter().enumerate().filter(|(_, t)| t.text == "fn") {
        let Some(name) = stream.get(at + 1) else {
            continue;
        };
        if !name
            .text
            .starts_with(|c: char| c.is_alphabetic() || c == '_')
        {
            continue;
        }
        let mut next = at + 2;
        while let Some(token) = stream.get(next) {
            match token.text {
                "{" => {
                    scopes.push((name.text, next, close(stream, next)));
                    break;
                }
                ";" | "}" | "=" => break,
                "<" => next = generic_end(stream, next),
                "(" | "[" => next = close(stream, next),
                _ => {}
            }
            next += 1;
        }
    }
    scopes
}
