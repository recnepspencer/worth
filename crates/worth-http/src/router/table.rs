//! The one table of mounted paths. A path has one gate, so no second
//! lookup can reach a handler past a different admission rule.
use super::{dev_feed::Feed, media::Route, protocol::Protocol, MountedAction, Query};
use crate::{
    framing::{Head, Method},
    Error, WorthHttpRouter,
};
use std::collections::{btree_map::Entry, BTreeMap};
use worth_query_decl::lowering::ProgramScope;

use crate::codec::QUORUM_VERBS;

fn overlaps(left: &str, right: &str) -> bool {
    let mut right = right.split('/');
    left.split('/').all(|part| {
        right.next().is_some_and(|other| {
            part == other
                || (!part.is_empty()
                    && !other.is_empty()
                    && (part.starts_with('{')
                        || other.starts_with('{')
                        || part == "*"
                        || other == "*"))
        })
    }) && right.next().is_none()
}

pub(crate) enum RouteEntry<P: ProgramScope> {
    Json(Methods<Query<P>, MountedAction<P>>),
    Field(Route<P>),
    Feed(Feed),
    /// One handler per method. Its path may end in one `/*` segment.
    Protocol(BTreeMap<Method, Protocol>),
}

impl<P: ProgramScope> RouteEntry<P> {
    fn quorum(&self) -> bool {
        matches!(self,Self::Json(methods) if methods.post.as_ref().is_some_and(|action|action.shape.quorum))
    }
    fn paths<'a>(
        &self,
        path: &'a str,
    ) -> impl Iterator<Item = std::borrow::Cow<'a, str>> + use<'a, P> {
        std::iter::once(std::borrow::Cow::Borrowed(path)).chain(
            QUORUM_VERBS
                .into_iter()
                .take(if self.quorum() { QUORUM_VERBS.len() } else { 0 })
                .map(move |verb| std::borrow::Cow::Owned(format!("{path}/{verb}"))),
        )
    }
}

/// What stands between a request head and its handler.
pub(crate) enum AuthGate<'a, P: ProgramScope> {
    /// A verified caller in good standing. A field route starts at the head.
    Session(Option<&'a Route<P>>),
    /// The handler authenticates the raw message and gets no session.
    Protocol(&'a Protocol),
}

pub(crate) struct Methods<G, W> {
    pub get: Option<G>,
    pub post: Option<W>,
}

impl<G, W> Methods<G, W> {
    pub fn get(route: G) -> Self {
        Self {
            get: Some(route),
            post: None,
        }
    }

    pub fn post(route: W) -> Self {
        Self {
            get: None,
            post: Some(route),
        }
    }

    fn join(&mut self, other: Self) -> Result<(), Error> {
        if self.get.is_some() && other.get.is_some() || self.post.is_some() && other.post.is_some()
        {
            return Err(Error::Configuration);
        }
        self.get = self.get.take().or(other.get);
        self.post = self.post.take().or(other.post);
        Ok(())
    }
}

impl<P: ProgramScope> WorthHttpRouter<P> {
    /// Largest body promised by any mounted protocol handler.
    pub fn required_body_bytes(&self) -> usize {
        self.routes
            .values()
            .filter_map(|entry| {
                if let RouteEntry::Protocol(routes) = entry {
                    routes.values().map(|route| route.max_body_bytes).max()
                } else {
                    None
                }
            })
            .max()
            .unwrap_or(0)
    }

    pub(super) fn insert(&mut self, path: &'static str, route: RouteEntry<P>) -> Result<(), Error> {
        // Only a protocol route may end in one wildcard segment, never at the root.
        let fixed = path
            .strip_suffix("/*")
            .filter(|prefix| !prefix.is_empty() && matches!(route, RouteEntry::Protocol(_)));
        let refused = fixed.unwrap_or(path).contains(['?', '#', '*'])
            || path == "/ws" && !matches!(route, RouteEntry::Json(_));
        if !path.starts_with('/') || refused || self.sealed() {
            return Err(Error::Configuration);
        }
        for (&base, held) in &self.routes {
            // Identical templates can share a gate through Methods::join.
            // Protocol wildcards may still have explicit literal overrides.
            if base == path
                || !(route.quorum() || held.quorum() || path.contains('{') || base.contains('{'))
            {
                continue;
            }
            if route.paths(path).any(|candidate| {
                held.paths(base)
                    .any(|existing| overlaps(&candidate, &existing))
            }) {
                return Err(Error::Configuration);
            }
        }
        match self.routes.entry(path) {
            Entry::Vacant(slot) => drop(slot.insert(route)),
            Entry::Occupied(mut slot) => match (slot.get_mut(), route) {
                (RouteEntry::Json(held), RouteEntry::Json(new)) => held.join(new)?,
                (RouteEntry::Protocol(held), RouteEntry::Protocol(new))
                    if new.keys().all(|method| !held.contains_key(method)) =>
                {
                    held.extend(new)
                }
                _ => return Err(Error::Configuration),
            },
        }
        Ok(())
    }

    /// The first feed describes every mount, so none may follow it.
    fn sealed(&self) -> bool {
        self.routes
            .values()
            .any(|route| matches!(route, RouteEntry::Feed(_)))
    }

    pub(crate) fn gate(&self, head: &Head) -> Result<AuthGate<'_, P>, Error> {
        let route = head.route();
        // An exact path beats a protocol route's wildcard for its last segment.
        let found = self.routes.get(route).or_else(|| {
            let (prefix, last) = route.rsplit_once('/')?;
            let wild = self.routes.get(format!("{prefix}/*").as_str());
            wild.filter(|entry| !last.is_empty() && matches!(entry, RouteEntry::Protocol(_)))
        });
        if let Some(RouteEntry::Protocol(methods)) = found {
            return Ok(AuthGate::Protocol(
                methods.get(&head.method).ok_or(Error::Missing)?,
            ));
        }
        if !matches!(head.method, Method::Get | Method::Post) {
            return Err(Error::Invalid);
        }
        Ok(match found {
            Some(RouteEntry::Field(route)) => AuthGate::Session(Some(route)),
            // An unknown path is refused only after the caller is known.
            Some(RouteEntry::Json(_) | RouteEntry::Feed(_) | RouteEntry::Protocol(_)) | None => {
                AuthGate::Session(None)
            }
        })
    }

    pub(super) fn query_at(&self, path: &str) -> Result<(&'static str, &Query<P>), Error> {
        match self.lookup(path) {
            Some((
                path,
                RouteEntry::Json(Methods {
                    get: Some(query), ..
                }),
            )) => Ok((path, query)),
            _ => Err(Error::Missing),
        }
    }

    fn lookup(&self, path: &str) -> Option<(&'static str, &RouteEntry<P>)> {
        if let Some((key, value)) = self.routes.get_key_value(path) {
            return Some((*key, value));
        }
        self.routes.iter().find_map(|(&key, entry)| {
            if !matches!(entry, RouteEntry::Json(_)) || !key.contains('{') {
                return None;
            }
            let mut segments = path.split('/');
            let matched = key.split('/').all(|part| {
                segments.next().is_some_and(|actual| {
                    part == actual || (part.starts_with('{') && !actual.is_empty())
                })
            });
            (matched && segments.next().is_none()).then_some((key, entry))
        })
    }
    pub(super) fn action_at<'a>(
        &self,
        path: &'a str,
    ) -> Result<(&'static str, &MountedAction<P>, Option<&'a str>), Error> {
        let (found, verb) = match self.lookup(path) {
            Some(entry) => (entry, None),
            None => {
                let (base, verb) = path.rsplit_once('/').ok_or(Error::Missing)?;
                if !QUORUM_VERBS.contains(&verb) {
                    return Err(Error::Missing);
                }
                (self.lookup(base).ok_or(Error::Missing)?, Some(verb))
            }
        };
        match found {
            (
                path,
                RouteEntry::Json(Methods {
                    post: Some(action), ..
                }),
            ) if action.shape.quorum == verb.is_some() => Ok((path, action, verb)),
            _ => Err(Error::Missing),
        }
    }

    pub(crate) fn feed_at(&self, path: &str) -> Result<Option<&Feed>, Error> {
        match self.lookup(path).ok_or(Error::Missing)?.1 {
            RouteEntry::Feed(feed) => Ok(Some(feed)),
            RouteEntry::Json(_) | RouteEntry::Field(_) | RouteEntry::Protocol(_) => Ok(None),
        }
    }
}

/// Bind each placeholder once. A body or query parameter cannot shadow a path field.
pub(super) fn bind(
    template: &str,
    path: &str,
    fields: &[(&str, crate::codec::Scalar)],
    input: &mut serde_json::Value,
) -> Result<(), Error> {
    use crate::codec::Scalar;
    use serde_json::Value;
    for (part, actual) in template.split('/').zip(path.split('/')) {
        let Some(name) = part.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
            continue;
        };
        let (_, scalar) = fields
            .iter()
            .find(|(field, _)| *field == name)
            .ok_or(Error::Configuration)?;
        let actual = crate::framing::target::decode(actual)?;
        let value = match scalar {
            Scalar::Entity | Scalar::Decimal | Scalar::Text => Value::String(actual),
            Scalar::Signed
            | Scalar::Unsigned
            | Scalar::I8
            | Scalar::U8
            | Scalar::I16
            | Scalar::U16
            | Scalar::I32
            | Scalar::U32
            | Scalar::Timestamp
            | Scalar::Bool => serde_json::from_str(&actual).map_err(|_| Error::Invalid)?,
        };
        if value.is_null() {
            return Err(Error::Invalid);
        }
        if input.is_null() {
            *input = Value::Object(serde_json::Map::new());
        }
        if input
            .as_object_mut()
            .ok_or(Error::Invalid)?
            .insert(name.to_owned(), value)
            .is_some()
        {
            return Err(Error::Invalid);
        }
    }
    Ok(())
}

#[doc(hidden)]
pub const fn path_parameter_eq(a: &str, b: &str) -> bool {
    let mut left = a.as_bytes();
    let mut right = b.as_bytes();
    while let ([x, xs @ ..], [y, ys @ ..]) = (left, right) {
        if *x != *y {
            return false;
        }
        left = xs;
        right = ys;
    }
    left.is_empty() && right.is_empty()
}
