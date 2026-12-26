//! Conformance with the Lean model in
//! `proofs/lean/composition/relational_signal`, replayed against the real
//! composed stack rather than heap trees: range checks of a signal graph
//! over a paged tree in a `worth-store` store, fail-closed derived
//! settlement of a home on `FsMedia` whose damaged pages are real
//! checksum failures, and fork isolation of a home's branches.
mod home_settlement;
mod paged_range_checks;
mod region_reads;

const MODEL: &str = include_str!(
    "../../../../proofs/lean/composition/relational_signal/RelationalSignalComposition.lean"
);

/// One field of a vector entry: a number, a flag or a list of tuples.
#[derive(Debug)]
enum Field {
    Number(u64),
    Flag(bool),
    List(Vec<Vec<u64>>),
}

impl Field {
    fn number(&self) -> u64 {
        match self {
            Self::Number(number) => *number,
            other => panic!("expected a number, found {other:?}"),
        }
    }

    fn flag(&self) -> bool {
        match self {
            Self::Flag(flag) => *flag,
            other => panic!("expected a flag, found {other:?}"),
        }
    }

    fn tuples(&self) -> &[Vec<u64>] {
        match self {
            Self::List(entries) => entries,
            other => panic!("expected a list, found {other:?}"),
        }
    }

    fn numbers(&self) -> Vec<u64> {
        self.tuples().iter().map(|tuple| tuple[0]).collect()
    }
}

fn numbers(text: &str) -> Vec<u64> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|run| !run.is_empty())
        .map(|run| run.parse().expect("number"))
        .collect()
}

/// Splits `text` at commas outside brackets and parentheses.
fn top_level(text: &str) -> Vec<&str> {
    let (mut depth, mut start, mut parts) = (0_i32, 0, Vec::new());
    for (at, c) in text.char_indices() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(text[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(text[start..].trim());
    parts
}

fn field(text: &str) -> Field {
    match text {
        "true" => Field::Flag(true),
        "false" => Field::Flag(false),
        list if list.starts_with('[') => Field::List(
            top_level(&list[1..list.len() - 1])
                .into_iter()
                .filter(|entry| !entry.is_empty())
                .map(numbers)
                .collect(),
        ),
        number => Field::Number(number.parse().expect("number field")),
    }
}

/// The entries `⟨…⟩` of the Lean list definition `name` in `model`.
fn vector(model: &str, name: &str) -> Vec<Vec<Field>> {
    let start = model
        .find(&format!("def {name}"))
        .unwrap_or_else(|| panic!("model defines {name}"));
    let body = &model[start..];
    let body = &body[..body.find("\n]").expect("vector end")];
    body.split('⟨')
        .skip(1)
        .map(|entry| {
            top_level(&entry[..entry.find('⟩').expect("entry end")])
                .into_iter()
                .map(field)
                .collect()
        })
        .collect()
}
