use std::collections::BTreeMap;

use http::Method;

use super::HttpRouteBuildError;

/// Segment radix. Matching traverses borrowed URI slices and allocates nothing.
pub(super) struct Radix<Value> {
    literals: BTreeMap<String, Self>,
    parameter: Option<Box<Self>>,
    methods: Vec<(Method, Value)>,
}

impl<Value> Default for Radix<Value> {
    fn default() -> Self {
        Self {
            literals: BTreeMap::new(),
            parameter: None,
            methods: Vec::new(),
        }
    }
}

impl<Value> Radix<Value> {
    pub(super) fn insert(
        &mut self,
        method: Method,
        pattern: &str,
        value: Value,
    ) -> Result<(), HttpRouteBuildError> {
        let mut node = self;
        for segment in segments(pattern).ok_or(HttpRouteBuildError::InvalidPattern)? {
            node = if parameter_name(segment).is_some() {
                node.parameter.get_or_insert_with(Box::default)
            } else {
                node.literals.entry(segment.to_owned()).or_default()
            };
        }
        if node
            .methods
            .iter()
            .any(|(registered, _)| *registered == method)
        {
            return Err(HttpRouteBuildError::DuplicateRoute);
        }
        node.methods.push((method, value));
        Ok(())
    }

    pub(super) fn find(&self, method: &Method, path: &str) -> Option<&Value> {
        self.find_segments(method, segments(path)?)
    }

    fn find_segments<'path>(
        &self,
        method: &Method,
        mut rest: impl Iterator<Item = &'path str> + Clone,
    ) -> Option<&Value> {
        let Some(segment) = rest.next() else {
            return self
                .methods
                .iter()
                .find(|(registered, _)| registered == method)
                .map(|(_, value)| value);
        };
        if segment.is_empty() {
            return None;
        }
        self.literals
            .get(segment)
            .and_then(|next| next.find_segments(method, rest.clone()))
            .or_else(|| self.parameter.as_ref()?.find_segments(method, rest))
    }
}

pub(super) fn segments(path: &str) -> Option<impl Iterator<Item = &str> + Clone> {
    let tail = path.strip_prefix('/')?;
    Some(
        tail.split('/')
            .take(if tail.is_empty() { 0 } else { usize::MAX }),
    )
}

pub(super) fn parameter_name(segment: &str) -> Option<&str> {
    segment.strip_prefix('{')?.strip_suffix('}')
}

pub(super) fn valid_pattern(pattern: &str) -> bool {
    let Some(parts) = segments(pattern) else {
        return false;
    };
    let mut names = std::collections::BTreeSet::new();
    if pattern.len() > 4096 || parts.clone().count() > 64 {
        return false;
    }
    parts.into_iter().all(|segment| {
        if let Some(name) = parameter_name(segment) {
            !name.is_empty()
                && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                && names.insert(name)
        } else {
            !segment.is_empty()
                && segment
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'~'))
        }
    })
}
