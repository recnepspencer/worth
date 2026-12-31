pub(crate) mod dev_feed;
pub(crate) mod media;
mod pagination;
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
    wire, ActionCodec, ClientContractError, Error, GroupCodec, QueryCodec,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as BASE, Engine as _};
use pagination::PageRequest;
use serde::Deserialize as _;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use worth_query_decl::lowering::{Declares, Derivation, WorthAction, WorthQuery};
use worth_query_decl::WorthProgram;
use worth_query_host::{Acted, Domain, Draft, Pace, Run, RunKey, Session, SnapshotRead};

type Read<P> = dyn Fn(&Session<P>, PageRequest) -> Result<(Value, String), Error> + Send + Sync;
type Subscribe<P> = dyn Fn(Arc<worth_query_host::LiveStreamController<P>>, &Value, Arc<Alarm>) -> Result<Source, Error>
    + Send
    + Sync;
type Write<P> =
    dyn Fn(&Session<P>, Action, Option<&ActionShape>) -> Result<Value, Error> + Send + Sync;

pub(crate) struct Action {
    pub path: String,
    pub input: Value,
    pub key: Option<String>,
    pub expected: Option<String>,
}

pub(crate) struct Query<P> {
    name: &'static str,
    projection: Result<Projection, Unsupported>,
    read: Option<Box<Read<P>>>,
    subscribe: Box<Subscribe<P>>,
}

impl<P: WorthProgram> Query<P> {
    fn page<Q: WorthQuery, C: QueryCodec<Q>>(pace: Pace) -> Self
    where
        P: Declares<worth_query_decl::lowering::Query, Q>,
    {
        let projection = codec::projection::<Q, C>();
        let read = |session: &Session<P>, request: PageRequest| {
            let query = codec::decode::<Q, C>(&request.params.0)?;
            let pinned = session.pin()?;
            let page = match (request.cursor.as_ref(), request.limit) {
                (cursor, Some(limit)) => pinned.query_limited(query, cursor, limit)?,
                (Some(cursor), None) => pinned.query_after(query, cursor)?,
                (None, None) => pinned.query(query)?,
            };
            let rows = codec::page::<Q, C>(page.rows())?;
            let next_cursor = page.next().map(|cursor| BASE.encode(cursor.as_bytes()));
            let validator = wire::cursor(&rows)?;
            Ok((json!({"rows":rows,"next_cursor":next_cursor}), validator))
        };
        let subscribe = move |controller: Arc<worth_query_host::LiveStreamController<P>>,
                              params: &Value,
                              dirty: Arc<Alarm>| {
            let live = controller.live(codec::decode::<Q, C>(params)?, pace)?;
            let mut held = Vec::new();
            Source::new(
                controller,
                live,
                move || dirty.publish(()).notify(),
                move |live| codec::rows::<Q, C>(&mut held, live.poll()?),
            )
        };
        Self {
            name: Q::QUERY.name(),
            projection,
            read: Some(Box::new(read)),
            subscribe: Box::new(subscribe),
        }
    }
}

pub(crate) struct MountedAction<P> {
    shape: Option<ActionShape>,
    write: Box<Write<P>>,
}

pub struct WorthHttpRouter<P> {
    routes: BTreeMap<&'static str, RouteEntry<P>>,
    streams: Mutex<Streams<P>>,
}

impl<P> Default for WorthHttpRouter<P> {
    fn default() -> Self {
        Self {
            routes: BTreeMap::new(),
            streams: Mutex::default(),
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
                    actions.extend(post.iter().map(|a| (path, a.shape.as_ref())));
                }
                RouteEntry::Field(Route::Blob(field, _)) => fields.push(("GET", path, *field)),
                RouteEntry::Field(Route::Secret(_)) => fields.push(("POST", path, None)),
                RouteEntry::Feed(_) | RouteEntry::Protocol(_) => {}
            }
        }
        ClientContract::new(queries.into_iter(), actions.into_iter(), fields.into_iter())
    }

    pub fn query<Q: WorthQuery, C: QueryCodec<Q>>(
        &mut self,
        path: &'static str,
    ) -> Result<(), Error>
    where
        P: Declares<worth_query_decl::lowering::Query, Q>,
    {
        self.paced_query::<Q, C>(path, Pace::immediate())
    }

    pub fn paced_query<Q: WorthQuery, C: QueryCodec<Q>>(
        &mut self,
        path: &'static str,
        pace: Pace,
    ) -> Result<(), Error>
    where
        P: Declares<worth_query_decl::lowering::Query, Q>,
    {
        self.insert(
            path,
            RouteEntry::Json(Methods::get(Query::page::<Q, C>(pace))),
        )
    }

    /// A live-only route exposing one aggregate per disclosed bucket.
    pub fn grouped<Q: WorthQuery, C: GroupCodec<Q>>(
        &mut self,
        path: &'static str,
        pace: Pace,
    ) -> Result<(), Error>
    where
        P: Declares<worth_query_decl::lowering::Query, Q>,
    {
        let subscribe: Box<Subscribe<P>> = Box::new(move |controller, params, dirty| {
            let live = C::group(controller.live(codec::decode::<Q, C>(params)?, pace)?);
            let mut held = BTreeMap::new();
            Source::new(
                controller,
                live,
                move || dirty.publish(()).notify(),
                move |live| codec::groups::<Q, C>(&mut held, live.poll()?),
            )
        });
        let query = Query {
            name: Q::QUERY.name(),
            projection: codec::group_projection::<Q, C>(),
            read: None,
            subscribe,
        };
        self.insert(path, RouteEntry::Json(Methods::get(query)))
    }

    /// An unconditional action rejects every If-Match.
    pub fn action<
        A: WorthAction<Basis = worth_query_decl::lowering::Latest>
            + worth_query_decl::lowering::WorthRow,
        C: ActionCodec<A>,
    >(
        &mut self,
        path: &'static str,
        handler: impl Fn(&mut Draft<'_, P, A>, &C::Input) -> Result<C::Output, Error>
            + Send
            + Sync
            + 'static,
    ) -> Result<(), Error>
    where
        P: Declares<worth_query_decl::lowering::Action, A>,
    {
        self.mount::<A, C>(path, handler, |_, _| Err(Error::Precondition))
    }

    /// Recompute the disclosed query inside *each* attempt. Draft::query
    /// joins table and authorization reads to the commit fence. Replays
    /// bypass the closure, preserving the original successful precondition.
    pub fn conditional_action<
        A: WorthAction<Basis = worth_query_decl::lowering::Latest>
            + worth_query_decl::lowering::WorthRow,
        C: ActionCodec<A>,
        Q: WorthQuery,
        D: QueryCodec<Q>,
    >(
        &mut self,
        path: &'static str,
        query: impl Fn(&C::Input) -> Q + Send + Sync + 'static,
        handler: impl Fn(&mut Draft<'_, P, A>, &C::Input) -> Result<C::Output, Error>
            + Send
            + Sync
            + 'static,
    ) -> Result<(), Error>
    where
        P: Declares<worth_query_decl::lowering::Action, A>
            + Declares<worth_query_decl::lowering::Query, Q>,
    {
        self.mount::<A, C>(path, handler, move |draft, input| {
            let page = draft.query(query(input))?;
            wire::cursor(&codec::page::<Q, D>(page.rows())?)
        })
    }

    fn mount<
        A: WorthAction<Basis = worth_query_decl::lowering::Latest>
            + worth_query_decl::lowering::WorthRow,
        C: ActionCodec<A>,
    >(
        &mut self,
        path: &'static str,
        handler: impl Fn(&mut Draft<'_, P, A>, &C::Input) -> Result<C::Output, Error>
            + Send
            + Sync
            + 'static,
        validator: impl Fn(&mut Draft<'_, P, A>, &C::Input) -> Result<String, Error>
            + Send
            + Sync
            + 'static,
    ) -> Result<(), Error>
    where
        P: Declares<worth_query_decl::lowering::Action, A>,
    {
        let shape = ActionShape::of::<A, C>();
        let write: Box<Write<P>> = Box::new(move |session, action, shape| {
            if shape.is_some_and(|shape| !ActionShape::accepts(&shape.input, &action.input)) {
                return Err(Error::Invalid);
            }
            let input = C::Input::deserialize(&action.input).map_err(|_| Error::Invalid)?;
            let subject = C::subject(&input, session.principal());
            let run = action.run::<A>(session.principal(), subject)?;
            let acted = session.try_act::<_, _, Error>(run, |draft, _| {
                if let Some(expected) = &action.expected
                    && expected != &validator(draft, &input)?
                {
                    return Err(Error::Precondition);
                }
                let output = handler(draft, &input)?;
                let value = serde_json::to_value(output).map_err(|_| Error::Encoding)?;
                if shape.is_some_and(|shape| !ActionShape::accepts(&shape.output, &value)) {
                    return Err(Error::Encoding);
                }
                Ok(value)
            })?;
            Ok(match acted_error(acted)? {
                Some(result) => json!({"outcome":"Executed","result":result}),
                None => json!({"outcome":"Replayed","committed":true,"route":path}),
            })
        });
        let action = MountedAction { shape, write };
        self.insert(path, RouteEntry::Json(Methods::post(action)))
    }

    pub(crate) fn read(
        &self,
        session: &Session<P>,
        head: &crate::framing::Head,
    ) -> Result<(Value, String), Error> {
        let (_, query) = self.query_at(head.route())?;
        query.read.as_ref().ok_or(Error::Missing)?(session, PageRequest::parse(head)?)
    }

    pub(crate) fn write(&self, session: &Session<P>, action: Action) -> Result<Value, Error> {
        let route = self.action_at(&action.path)?;
        (route.write)(session, action, route.shape.as_ref())
    }

    pub(crate) fn subscribe(
        &self,
        session: Session<P>,
        path: &str,
        params: &Value,
        reactor: &Arc<Alarm>,
    ) -> Result<Peer, Error> {
        let (route, query) = self.query_at(path)?;
        self.streams.lock().map_err(|_| Error::Transport)?.join(
            session,
            (query.name, route),
            params,
            reactor,
            |controller, dirty| (query.subscribe)(controller, params, dirty),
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
        Acted::Withheld => Err(worth_query_host::Error::ReleaseUnavailable.into()),
        Acted::Indeterminate(_) => Err(Error::Indeterminate),
    }
}

impl Action {
    fn run<
        A: WorthAction<Basis = worth_query_decl::lowering::Latest>
            + worth_query_decl::lowering::WorthRow,
    >(
        &self,
        caller: worth_query_decl::EntityId,
        subject: worth_query_decl::EntityId,
    ) -> Result<Run<'static, A>, Error> {
        let run = Run::fresh(subject, A::from_slots(&[]).map_err(|_| Error::Invalid)?);
        let Some(key) = &self.key else {
            return Ok(run);
        };
        if key.trim().is_empty() || key.len() > 256 {
            return Err(Error::Invalid);
        }
        let raw = Derivation::new(Domain::HttpKey)
            .fixed(&caller.to_le_bytes())
            .framed(key.as_bytes())
            .finish();
        let request = Derivation::new(Domain::HttpRequest)
            .framed(self.path.as_bytes())
            .framed(A::ACTION.name().as_bytes())
            .fixed(&subject.to_le_bytes())
            .framed(&wire::canonical(&self.input)?)
            .framed(&wire::canonical(&json!(self.expected))?)
            .finish();
        Ok(run.with_request_key(RunKey::unbounded(raw).with_request(request)))
    }
}
