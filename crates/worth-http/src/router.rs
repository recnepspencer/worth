mod actions;
pub(crate) mod dev_feed;
pub(crate) mod media;
mod pagination;
mod representation;
pub use actions::ActionRoute;
use representation::Representation;
pub(crate) mod protocol;
pub(crate) mod table;
pub use self::media::BlobTarget;
use self::{
    media::Route,
    table::{Methods, RouteEntry},
};
use crate::{
    client::ClientContract,
    codec::{self, ActionShape, Projection, Unsupported},
    live::{Alarm, Peer, Source, Streams},
    ClientContractError, Error,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as BASE, Engine as _};
use pagination::PageRequest;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use worth_query_decl::lowering::{Declares, FieldType, ProgramScope, WorthQuery};
use worth_query_decl::WorthProgram;
use worth_query_host::{Acted, Live, LiveGroup, Pace, QueryCondition, Session, SnapshotRead};

type Read<P> = dyn Fn(&Session<P>, PageRequest) -> Result<(Value, String), Error> + Send + Sync;
type Subscribe<P> = dyn Fn(Arc<worth_query_host::LiveStreamController<P>>, &Value, Arc<Alarm>) -> Result<Source, Error>
    + Send
    + Sync;
type Write<P> = dyn Fn(&WorthHttpRouter<P>, &Session<P>, Action, &ActionShape) -> Result<Value, Error>
    + Send
    + Sync;
type Condition<P> = for<'a> fn(
    &'a Session<P>,
    Representation,
    String,
    Option<worth_query_decl::EntityId>,
    &'a mut bool,
) -> Result<QueryCondition<'a>, Error>;
type Issue = dyn Fn(
        worth_query_decl::EntityId,
        &crate::StepUpChallenge,
        &str,
    ) -> Option<worth_query_host::FreshAuthProof>
    + Send
    + Sync;

pub(crate) struct Action {
    pub path: String,
    pub input: Value,
    pub key: Option<String>,
    pub expected: Option<String>,
    pub credential: Option<String>,
}

pub(crate) struct Query<P: ProgramScope> {
    name: &'static str,
    projection: Result<Projection, Unsupported>,
    read: Option<Box<Read<P>>>,
    condition: Option<Condition<P>>,
    subscribe: Box<Subscribe<P>>,
}

impl<P: WorthProgram> Query<P> {
    fn page<Q: WorthQuery>(path: &'static str, pace: Pace) -> Self
    where
        P: Declares<worth_query_decl::lowering::Query, Q>,
    {
        let projection = codec::projection::<Q>();
        let read = move |session: &Session<P>, request: PageRequest| {
            let query = codec::decode::<Q>(&request.params.0)?;
            let pinned = session.pin()?;
            let options = match (request.cursor.as_ref(), request.limit) {
                (after, Some(limit)) => worth_query_host::QueryOptions::Page { after, limit },
                (Some(cursor), None) => worth_query_host::QueryOptions::After(cursor),
                (None, None) => worth_query_host::QueryOptions::First,
            };
            let page = pinned.query_with(query, options)?;
            let rows = codec::page::<Q>(page.rows())?;
            let next_cursor = page.next().map(|cursor| BASE.encode(cursor.as_bytes()));
            let validator = Representation::new(path, request).etag(session, &rows, page.next())?;
            let body = json!({"rows":rows,"next_cursor":next_cursor});
            Ok((body, validator))
        };
        let subscribe = move |controller: Arc<worth_query_host::LiveStreamController<P>>,
                              params: &Value,
                              dirty: Arc<Alarm>| {
            let live = controller.live(codec::decode::<Q>(params)?, pace)?;

            Source::new(
                controller,
                live,
                move || dirty.publish(()).notify(),
                codec::rows,
            )
        };
        Self {
            name: Q::QUERY.name(),
            projection,
            read: Some(Box::new(read)),
            condition: Some(representation::guard::<P, Q>),
            subscribe: Box::new(subscribe),
        }
    }
}

pub(crate) struct MountedAction<P: ProgramScope> {
    shape: ActionShape,
    write: Box<Write<P>>,
}

pub struct WorthHttpRouter<P: ProgramScope> {
    routes: BTreeMap<&'static str, RouteEntry<P>>,
    streams: Mutex<Streams<P>>,
    issue: Option<Box<Issue>>,
}

impl<P: ProgramScope> Default for WorthHttpRouter<P> {
    fn default() -> Self {
        Self {
            routes: BTreeMap::new(),
            streams: Mutex::default(),
            issue: None,
        }
    }
}

impl<P: WorthProgram> WorthHttpRouter<P> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Validate every session mount before handing it to a generator.
    /// Protocol endpoints serve their own peers and are not described.
    pub fn client_contract(&self) -> Result<ClientContract<'_>, ClientContractError> {
        let (mut queries, mut actions, mut fields) = (Vec::new(), Vec::new(), Vec::new());
        for (&path, route) in &self.routes {
            match route {
                RouteEntry::Json(Methods { get, post }) => {
                    queries.extend(get.iter().map(|q| (path, q.projection.as_ref())));
                    actions.extend(post.iter().map(|a| (path, &a.shape)));
                }
                RouteEntry::Field(Route::Blob(field, _)) => fields.push(("GET", path, *field)),
                RouteEntry::Field(Route::Secret(_)) => fields.push(("POST", path, None)),
                RouteEntry::Feed(_) | RouteEntry::Protocol(_) => {}
            }
        }
        ClientContract::new(queries.into_iter(), actions.into_iter(), fields.into_iter())
    }

    pub fn query<Q: WorthQuery>(&mut self, path: &'static str) -> Result<(), Error>
    where
        P: Declares<worth_query_decl::lowering::Query, Q>,
    {
        self.paced_query::<Q>(path, Pace::immediate())
    }

    pub fn paced_query<Q: WorthQuery>(
        &mut self,
        path: &'static str,
        pace: Pace,
    ) -> Result<(), Error>
    where
        P: Declares<worth_query_decl::lowering::Query, Q>,
    {
        self.insert(
            path,
            RouteEntry::Json(Methods::get(Query::page::<Q>(path, pace))),
        )
    }

    /// A live-only route exposing one aggregate per disclosed bucket.
    pub fn grouped<Q: WorthQuery, K: FieldType + Ord + Clone + Send + 'static>(
        &mut self,
        path: &'static str,
        pace: Pace,
        group: fn(Live<P, Q>) -> LiveGroup<P, Q, K>,
    ) -> Result<(), Error>
    where
        P: Declares<worth_query_decl::lowering::Query, Q>,
    {
        let subscribe: Box<Subscribe<P>> = Box::new(move |controller, params, dirty| {
            let live = group(controller.live(codec::decode::<Q>(params)?, pace)?);

            Source::new_group(
                controller,
                live,
                move || dirty.publish(()).notify(),
                codec::groups,
            )
        });
        let query = Query {
            name: Q::QUERY.name(),
            projection: codec::Scalar::of(K::SHAPE.kind())
                .map(Projection::Group)
                .ok_or(Unsupported::Shape("group key")),
            condition: None,
            read: None,
            subscribe,
        };
        self.insert(path, RouteEntry::Json(Methods::get(query)))
    }

    pub(crate) fn read(
        &self,
        session: &Session<P>,
        head: &crate::framing::Head,
    ) -> Result<(Value, String), Error> {
        let (route, query) = self.query_at(head.route())?;
        let mut request = PageRequest::parse(head)?;
        query.bind(route, head.route(), &mut request.params.0)?;
        query.read.as_ref().ok_or(Error::Missing)?(session, request)
    }

    pub(crate) fn subscribe(
        &self,
        session: Session<P>,
        path: &str,
        mut params: Value,
        reactor: &Arc<Alarm>,
    ) -> Result<Peer, Error> {
        let (route, query) = self.query_at(path)?;
        query.bind(route, path, &mut params)?;
        self.streams.lock().map_err(|_| Error::Transport)?.join(
            session,
            (query.name, route),
            &params,
            reactor,
            |session| {
                let read = Representation::new(
                    route,
                    PageRequest {
                        params: codec::QueryParams(params.clone()),
                        cursor: None,
                        limit: None,
                    },
                );
                Box::new(move |rows, next| read.etag(&session, rows, next))
            },
            |controller, dirty| (query.subscribe)(controller, &params, dirty),
        )
    }
}

/// What a committed action returned, `None` for a replay of an earlier
/// commit, or the refusal for one that did not commit.
pub(crate) fn acted_error<T>(outcome: Acted<T>) -> Result<Option<T>, Error> {
    match outcome {
        Acted::Executed(result, _) => Ok(Some(result)),
        Acted::Replayed { .. } => Ok(None),
        Acted::InFlight => Err(Error::InFlight),
        Acted::Conflict => Err(Error::Conflict),
        Acted::Withheld => Err(worth_query_host::Error::release_unavailable().into()),
        Acted::Indeterminate(_) => Err(Error::Indeterminate),
    }
}
