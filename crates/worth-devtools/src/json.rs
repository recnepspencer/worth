//! The tools' one output tree: every report and panel model lowers to a
//! [`Json`] value, which encodes as compact JSON for `--json` and for
//! panels, and as indented `key: value` text for terminals.

use std::fmt::{self, Write as _};

use worth_store::{MediaCounterSnapshot, StorageBudgetEnvelope};

/// A JSON value with ordered object keys.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(&'static str, Json)>),
}

impl Json {
    pub(crate) fn str(text: impl Into<String>) -> Self {
        Self::Str(text.into())
    }

    pub(crate) fn opt<T>(value: Option<T>, lower: impl FnOnce(T) -> Json) -> Self {
        value.map_or(Self::Null, lower)
    }

    pub(crate) fn arr<T>(items: impl IntoIterator<Item = T>, lower: impl Fn(T) -> Json) -> Self {
        Self::Arr(items.into_iter().map(lower).collect())
    }

    pub(crate) fn usize(value: usize) -> Self {
        Self::UInt(u64::try_from(value).unwrap_or(u64::MAX))
    }

    /// Indented `key: value` lines for a terminal.
    pub(crate) fn to_text(&self) -> String {
        let mut out = String::new();
        self.text_into(&mut out, 0);
        out
    }

    fn text_into(&self, out: &mut String, depth: usize) {
        let pad = "  ".repeat(depth);
        match self {
            Self::Obj(fields) => {
                for (key, value) in fields {
                    match value {
                        Self::Obj(_) | Self::Arr(_) if !value.is_empty_container() => {
                            out.push_str(&format!("{pad}{key}:\n"));
                            value.text_into(out, depth + 1);
                        }
                        Self::Obj(_)
                        | Self::Arr(_)
                        | Self::Null
                        | Self::Bool(_)
                        | Self::Int(_)
                        | Self::UInt(_)
                        | Self::Str(_) => {
                            out.push_str(&format!("{pad}{key}: {}\n", value.scalar()))
                        }
                    }
                }
            }
            Self::Arr(items) => {
                for item in items {
                    match item {
                        Self::Obj(_) | Self::Arr(_) => {
                            out.push_str(&format!("{pad}-\n"));
                            item.text_into(out, depth + 1);
                        }
                        Self::Null
                        | Self::Bool(_)
                        | Self::Int(_)
                        | Self::UInt(_)
                        | Self::Str(_) => {
                            out.push_str(&format!("{pad}- {}\n", item.scalar()));
                        }
                    }
                }
            }
            Self::Null | Self::Bool(_) | Self::Int(_) | Self::UInt(_) | Self::Str(_) => {
                out.push_str(&format!("{pad}{}\n", self.scalar()));
            }
        }
    }

    fn is_empty_container(&self) -> bool {
        match self {
            Self::Obj(fields) => fields.is_empty(),
            Self::Arr(items) => items.is_empty(),
            Self::Null | Self::Bool(_) | Self::Int(_) | Self::UInt(_) | Self::Str(_) => false,
        }
    }

    fn scalar(&self) -> String {
        match self {
            Self::Str(text) => text.clone(),
            Self::Obj(_) => "{}".to_owned(),
            Self::Arr(_) => "[]".to_owned(),
            Self::Null | Self::Bool(_) | Self::Int(_) | Self::UInt(_) => self.to_string(),
        }
    }
}

impl fmt::Display for Json {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("null"),
            Self::Bool(value) => write!(f, "{value}"),
            Self::Int(value) => write!(f, "{value}"),
            Self::UInt(value) => write!(f, "{value}"),
            Self::Str(text) => quote(f, text),
            Self::Arr(items) => {
                f.write_char('[')?;
                for (at, item) in items.iter().enumerate() {
                    if at > 0 {
                        f.write_char(',')?;
                    }
                    write!(f, "{item}")?;
                }
                f.write_char(']')
            }
            Self::Obj(fields) => {
                f.write_char('{')?;
                for (at, (key, value)) in fields.iter().enumerate() {
                    if at > 0 {
                        f.write_char(',')?;
                    }
                    quote(f, key)?;
                    write!(f, ":{value}")?;
                }
                f.write_char('}')
            }
        }
    }
}

/// Writes `text` as a JSON string, escaping quotes, backslashes and every
/// control character.
fn quote(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    f.write_char('"')?;
    for c in text.chars() {
        match c {
            '"' => f.write_str("\\\"")?,
            '\\' => f.write_str("\\\\")?,
            '\n' => f.write_str("\\n")?,
            '\r' => f.write_str("\\r")?,
            '\t' => f.write_str("\\t")?,
            c if u32::from(c) < 0x20 => write!(f, "\\u{:04x}", u32::from(c))?,
            c => f.write_char(c)?,
        }
    }
    f.write_char('"')
}

pub(crate) fn budget_json(budget: &StorageBudgetEnvelope) -> Json {
    Json::Obj(vec![
        ("cache_bytes", Json::UInt(budget.cache_bytes())),
        ("pinned_bytes", Json::UInt(budget.pinned_bytes())),
        ("dirty_bytes", Json::UInt(budget.dirty_bytes())),
        ("wal_tail_bytes", Json::UInt(budget.wal_tail_bytes())),
    ])
}

pub(crate) fn media_json(media: &MediaCounterSnapshot) -> Json {
    Json::Obj(vec![
        ("reads", Json::UInt(media.reads)),
        ("read_bytes", Json::UInt(media.read_bytes)),
        ("writes", Json::UInt(media.writes)),
        ("write_bytes", Json::UInt(media.write_bytes)),
        ("syncs", Json::UInt(media.syncs())),
    ])
}
