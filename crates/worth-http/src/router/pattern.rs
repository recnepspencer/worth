//! Route patterns: `/literal/{param}/...`. A parameter matches one
//! non-empty segment of unreserved characters; nothing is decoded, so a
//! path names exactly what it spells.

use std::collections::BTreeMap;

use crate::error::Error;

#[derive(Clone, Debug, Eq, PartialEq)]
enum Segment {
    Literal(String),
    Param(String),
}

/// One parsed route pattern.
#[derive(Clone, Debug)]
pub(super) struct Pattern {
    text: String,
    segments: Vec<Segment>,
}

fn unreserved(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
}

fn param_name(text: &str) -> bool {
    text.bytes()
        .next()
        .is_some_and(|b| b.is_ascii_lowercase() || b == b'_')
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl Pattern {
    pub(super) fn parse(text: &str) -> Result<Self, Error> {
        let refuse = |why| Error::Route {
            pattern: text.to_owned(),
            why,
        };
        let rest = text
            .strip_prefix('/')
            .ok_or_else(|| refuse("a pattern starts with `/`"))?;
        let mut segments = Vec::new();
        for part in rest.split('/').filter(|_| !rest.is_empty()) {
            let segment = match part.strip_prefix('{').and_then(|p| p.strip_suffix('}')) {
                Some(name) if param_name(name) => Segment::Param(name.to_owned()),
                Some(_) => return Err(refuse("a parameter is `{lowercase_name}`")),
                None if unreserved(part) => Segment::Literal(part.to_owned()),
                None => return Err(refuse("a segment is non-empty [A-Za-z0-9-._~]")),
            };
            if matches!(segment, Segment::Param(_)) && segments.contains(&segment) {
                return Err(refuse("a parameter repeats"));
            }
            segments.push(segment);
        }
        Ok(Self {
            text: text.to_owned(),
            segments,
        })
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }

    pub(super) fn has_param(&self, name: &str) -> bool {
        self.segments
            .iter()
            .any(|s| matches!(s, Segment::Param(p) if p == name))
    }

    /// The parameters `path` binds, when it matches.
    pub(super) fn matches(&self, path: &str) -> Option<BTreeMap<String, String>> {
        let rest = path.strip_prefix('/')?;
        let parts: Vec<&str> = match rest.is_empty() {
            true => Vec::new(),
            false => rest.split('/').collect(),
        };
        if parts.len() != self.segments.len() {
            return None;
        }
        let mut params = BTreeMap::new();
        for (segment, part) in self.segments.iter().zip(parts) {
            match segment {
                Segment::Literal(literal) if literal == part => {}
                Segment::Literal(_) => return None,
                Segment::Param(name) if unreserved(part) => {
                    params.insert(name.clone(), part.to_owned());
                }
                Segment::Param(_) => return None,
            }
        }
        Some(params)
    }
}
