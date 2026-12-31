//! The one table of mounted paths. A path has one gate, so no second
//! lookup can reach a handler past a different admission rule.
use super::{dev_feed::Feed, media::Route, protocol::Protocol, MountedAction, Query};
use crate::{
    framing::{Head, Method},
    Error, WorthHttpRouter,
};
use std::collections::{btree_map::Entry, BTreeMap};
use worth_query_decl::lowering::ProgramScope;

pub(crate) enum RouteEntry<P: ProgramScope> {
    Json(Methods<Query<P>, MountedAction<P>>),
    Field(Route<P>),
    Feed(Feed),
    /// One handler per method. Its path may end in one `/*` segment.
    Protocol(BTreeMap<Method, Protocol>),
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
        match self.routes.get_key_value(path) {
            Some((
                path,
                RouteEntry::Json(Methods {
                    get: Some(query), ..
                }),
            )) => Ok((path, query)),
            _ => Err(Error::Missing),
        }
    }

    pub(super) fn action_at(&self, path: &str) -> Result<&MountedAction<P>, Error> {
        match self.routes.get(path) {
            Some(RouteEntry::Json(Methods {
                post: Some(action), ..
            })) => Ok(action),
            _ => Err(Error::Missing),
        }
    }

    pub(crate) fn feed_at(&self, path: &str) -> Result<Option<&Feed>, Error> {
        match self.routes.get(path).ok_or(Error::Missing)? {
            RouteEntry::Feed(feed) => Ok(Some(feed)),
            RouteEntry::Json(_) | RouteEntry::Field(_) | RouteEntry::Protocol(_) => Ok(None),
        }
    }
}
