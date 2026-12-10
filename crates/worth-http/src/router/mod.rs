//! Typed route registration. Each route kind names what its handler gets
//! from the home: a query reads one pinned head, an action writes one
//! batch (once per `Idempotency-Key`), a stream follows disclosed changes,
//! a webhook runs a verified delivery once per message, an upload stages
//! bytes and a download reads one disclosed blob field. Registration
//! boxes each handler at once, so the generic surface stays a thin shell.

mod dispatch;
mod handlers;
mod pattern;
mod uploads;

use std::collections::BTreeMap;
use std::sync::Arc;

use http::Method;
use worth_query_decl::{EntityRef, FieldRef, WorthEntity, WorthRow};
use worth_query_host::{
    BlobRef, BlobSlot, EntityId, Error as HostError, PinnedSnapshot, Session, Write,
};

pub(crate) use dispatch::{dispatch, Shared};

use crate::blobs::{Opener, UploadTable};
use crate::branch::RouteClass;
use crate::error::Error;
use crate::message::{HttpResponse, RouteRequest};
use crate::webhook::WebhookRoute;
use pattern::Pattern;

type QueryFn<P> =
    dyn Fn(&RouteRequest, &PinnedSnapshot<P>) -> Result<HttpResponse, HostError> + Send + Sync;
type ActionFn<P> =
    dyn Fn(&RouteRequest, &mut Write<'_, P>) -> Result<HttpResponse, HostError> + Send + Sync;
type FinishFn<P> = dyn Fn(&RouteRequest, &mut Write<'_, P>, BlobRef) -> Result<HttpResponse, HostError>
    + Send
    + Sync;

/// The step of the upload protocol a route serves.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum UploadOp {
    /// `POST <base>`: stage a new upload with the body's first bytes.
    Begin,
    /// `PATCH <base>/{lease}` with `Upload-Offset`: append the body.
    Append,
    /// `DELETE <base>/{lease}`: abort.
    Abort,
    /// `POST <base>/{lease}/commit`: seal it and run the finishing write.
    Commit,
}

/// An upload family: its parked uploads and its finishing write.
struct UploadRoute<P> {
    table: Arc<UploadTable>,
    finish: Arc<FinishFn<P>>,
}

enum Route<P> {
    Query(Arc<QueryFn<P>>),
    Action(Arc<ActionFn<P>>),
    Stream,
    Webhook(Arc<WebhookRoute<P>>),
    Upload(UploadOp, Arc<UploadRoute<P>>),
    Download(Arc<Opener<P>>),
}

impl<P> Clone for Route<P> {
    fn clone(&self) -> Self {
        match self {
            Self::Query(handler) => Self::Query(handler.clone()),
            Self::Action(handler) => Self::Action(handler.clone()),
            Self::Stream => Self::Stream,
            Self::Webhook(route) => Self::Webhook(route.clone()),
            Self::Upload(op, route) => Self::Upload(*op, route.clone()),
            Self::Download(open) => Self::Download(open.clone()),
        }
    }
}

impl<P> Route<P> {
    /// What the route does with the branch headers.
    fn class(&self) -> RouteClass {
        match self {
            Self::Query(_) | Self::Stream => RouteClass::Read,
            Self::Action(_) | Self::Upload(..) | Self::Download(_) => RouteClass::Write,
            Self::Webhook(_) => RouteClass::Webhook,
        }
    }
}

struct Entry<P> {
    method: Method,
    pattern: Pattern,
    route: Route<P>,
}

/// What a request's method and path select.
enum Found<P> {
    Matched(Route<P>, BTreeMap<String, String>),
    WrongMethod,
    Unmatched,
}

/// The routes of one server over program `P`.
pub struct HttpRouter<P> {
    entries: Vec<Entry<P>>,
}

impl<P> Default for HttpRouter<P> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<P: 'static> HttpRouter<P> {
    pub fn new() -> Self {
        Self::default()
    }

    /// `GET pattern`: `handler` reads one pinned head of the request's
    /// branch; the response carries that head as its `ETag`, and an
    /// `If-Match` naming another head is refused `412`.
    pub fn query(
        self,
        pattern: &str,
        handler: impl Fn(&RouteRequest, &PinnedSnapshot<P>) -> Result<HttpResponse, HostError>
            + Send
            + Sync
            + 'static,
    ) -> Result<Self, Error> {
        self.with(Method::GET, pattern, Route::Query(Arc::new(handler)))
    }

    /// `POST pattern`: `handler` writes one batch, committed as one
    /// commit. With an `Idempotency-Key` header it runs at most once per
    /// key, principal and request.
    pub fn action(
        self,
        pattern: &str,
        handler: impl Fn(&RouteRequest, &mut Write<'_, P>) -> Result<HttpResponse, HostError>
            + Send
            + Sync
            + 'static,
    ) -> Result<Self, Error> {
        self.with(Method::POST, pattern, Route::Action(Arc::new(handler)))
    }

    /// `GET pattern`: server-sent events of the changes the principal may
    /// see on the request's branch.
    pub fn stream(self, pattern: &str) -> Result<Self, Error> {
        self.with(Method::GET, pattern, Route::Stream)
    }

    /// `POST pattern`: signed inbound webhook deliveries. The envelope
    /// authenticates them, so they carry no TLS peer or bearer credential.
    pub fn webhook(self, pattern: &str, route: WebhookRoute<P>) -> Result<Self, Error> {
        self.with(Method::POST, pattern, Route::Webhook(Arc::new(route)))
    }

    /// Resumable uploads under `base`: `POST base` stages one (`201`,
    /// `Location: base/{lease}`, `Upload-Offset`), `PATCH base/{lease}`
    /// appends at `Upload-Offset`, `DELETE base/{lease}` aborts and
    /// `POST base/{lease}/commit` seals it and runs `finish` with the blob
    /// in one batch.
    pub fn uploads(
        self,
        base: &str,
        finish: impl Fn(&RouteRequest, &mut Write<'_, P>, BlobRef) -> Result<HttpResponse, HostError>
            + Send
            + Sync
            + 'static,
    ) -> Result<Self, Error> {
        self.upload_family(base, Arc::new(finish))
    }

    fn upload_family(self, base: &str, finish: Arc<FinishFn<P>>) -> Result<Self, Error> {
        let family = Arc::new(UploadRoute {
            table: Arc::new(UploadTable::default()),
            finish,
        });
        let lease = format!("{}/{{lease}}", base.trim_end_matches('/'));
        let commit = format!("{lease}/commit");
        let routes = [
            (Method::POST, base, UploadOp::Begin),
            (Method::PATCH, lease.as_str(), UploadOp::Append),
            (Method::DELETE, lease.as_str(), UploadOp::Abort),
            (Method::POST, commit.as_str(), UploadOp::Commit),
        ];
        routes
            .into_iter()
            .try_fold(self, |router, (method, pattern, op)| {
                router.with(method, pattern, Route::Upload(op, family.clone()))
            })
    }

    /// `GET pattern` (with an `{id}` parameter): the blob `field` of row
    /// `{id}` holds, ranged by `Range`, read only when the row and field
    /// are disclosed to the principal.
    pub fn download<E: WorthEntity + WorthRow + 'static, F: BlobSlot + 'static>(
        self,
        pattern: &str,
        field: FieldRef<E, F>,
    ) -> Result<Self, Error> {
        let open: Arc<Opener<P>> = Arc::new(move |session: &Session<P>, id: EntityId| {
            session.blobs().open(EntityRef::<E>::new(id)?, field)
        });
        self.with(Method::GET, pattern, Route::Download(open))
    }

    fn with(mut self, method: Method, pattern: &str, route: Route<P>) -> Result<Self, Error> {
        let pattern = Pattern::parse(pattern)?;
        if matches!(route, Route::Download(_)) && !pattern.has_param("id") {
            return Err(Error::Route {
                pattern: pattern.text().to_owned(),
                why: "a download pattern names the row as {id}",
            });
        }
        if self
            .entries
            .iter()
            .any(|e| e.method == method && e.pattern.text() == pattern.text())
        {
            return Err(Error::Route {
                pattern: pattern.text().to_owned(),
                why: "the method and pattern are already routed",
            });
        }
        self.entries.push(Entry {
            method,
            pattern,
            route,
        });
        Ok(self)
    }
}

impl<P> HttpRouter<P> {
    /// The route `method` and `path` select, first registered first.
    fn find(&self, method: &Method, path: &str) -> Found<P> {
        let mut found = Found::Unmatched;
        for entry in &self.entries {
            if let Some(params) = entry.pattern.matches(path) {
                if entry.method == *method {
                    return Found::Matched(entry.route.clone(), params);
                }
                found = Found::WrongMethod;
            }
        }
        found
    }

    /// Every upload family's parked uploads, for the drain.
    pub(crate) fn upload_tables(&self) -> Vec<Arc<UploadTable>> {
        let mut tables: Vec<Arc<UploadTable>> = Vec::new();
        for entry in &self.entries {
            if let Route::Upload(UploadOp::Begin, family) = &entry.route {
                tables.push(family.table.clone());
            }
        }
        tables
    }
}
