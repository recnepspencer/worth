pub(crate) mod media;
pub use self::media::BlobTarget;
use self::media::Route;
use crate::{
    client::ClientContract,
    codec::{self, ActionShape, Projection, Unsupported},
    live::{Peer, Signal, Source, Streams},
    wire, ActionCodec, ClientContractError, Error, GroupCodec, QueryCodec,
};
use mio::Waker;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use worth_query_decl::{Declares, WorthAction, WorthProgram, WorthQuery};
use worth_query_host::{Acted, Derivation, Domain, Draft, Pace, Run, RunKey, Session};

type Read<P> = dyn Fn(&Session<P>, &Value) -> Result<Value, Error> + Send + Sync;
type Subscribe<P> = dyn Fn(Arc<worth_query_host::LiveStreamController<P>>, &Value, Arc<Signal>) -> Result<Source, Error>
    + Send
    + Sync;
type Validator<P, A, I> = dyn Fn(&mut Draft<'_, P, A>, &I) -> Result<String, Error> + Send + Sync;
type Write<P> =
    dyn Fn(&Session<P>, Action, Option<&ActionShape>) -> Result<Value, Error> + Send + Sync;

pub(crate) struct Action {
    pub path: String,
    pub input: Value,
    pub key: Option<String>,
    pub expected: Option<String>,
}

struct Query<P> {
    name: &'static str,
    projection: Result<Projection, Unsupported>,
    read: Option<Box<Read<P>>>,
    subscribe: Box<Subscribe<P>>,
}

impl<P: WorthProgram> Query<P> {
    fn page<Q: WorthQuery, C: QueryCodec<Q>>(pace: Pace) -> Self
    where
        P: Declares<Q>,
    {
        let projection = codec::projection::<Q, C>();
        let read = |session: &Session<P>, params: &Value| {
            let page = session.pin()?.query(codec::decode::<Q, C>(params)?)?;
            codec::page::<Q, C>(page.rows())
        };
        let subscribe = move |controller: Arc<worth_query_host::LiveStreamController<P>>,
                              params: &Value,
                              signal: Arc<Signal>| {
            let live = controller.live(codec::decode::<Q, C>(params)?, pace)?;
            let mut held = Vec::new();
            Source::new(
                controller,
                live,
                move || signal.wake(),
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

struct MountedAction<P> {
    shape: Option<ActionShape>,
    write: Box<Write<P>>,
}

pub struct WorthHttpRouter<P> {
    queries: BTreeMap<&'static str, Query<P>>,
    actions: BTreeMap<&'static str, MountedAction<P>>,
    streams: Mutex<Streams<P>>,
    pub(crate) fields: BTreeMap<&'static str, Route<P>>,
}

impl<P> Default for WorthHttpRouter<P> {
    fn default() -> Self {
        Self {
            queries: BTreeMap::new(),
            actions: BTreeMap::new(),
            streams: Mutex::default(),
            fields: BTreeMap::new(),
        }
    }
}

impl<P: WorthProgram> WorthHttpRouter<P> {
    pub(crate) fn mount_field(&mut self, path: &'static str, route: Route<P>) -> Result<(), Error> {
        self.check_path(path)?;
        if self.actions.contains_key(path) || self.queries.contains_key(path) {
            return Err(Error::Configuration);
        }
        insert(&mut self.fields, path, route)
    }

    pub fn new() -> Self {
        Self::default()
    }

    /// Validate the complete mounted surface before handing it to a generator.
    pub fn client_contract(&self) -> Result<ClientContract<'_>, ClientContractError> {
        let queries = self
            .queries
            .iter()
            .map(|(&path, q)| (path, q.projection.as_ref()));
        let fields = self.fields.iter().map(|(&path, route)| match route {
            Route::Blob(field, _) => ("GET", path, *field),
            Route::Secret(_) => ("POST", path, None),
        });
        let actions = self
            .actions
            .iter()
            .map(|(&path, action)| (path, action.shape.as_ref()));
        ClientContract::new(queries, actions, fields)
    }

    pub fn query<Q: WorthQuery, C: QueryCodec<Q>>(
        &mut self,
        path: &'static str,
    ) -> Result<(), Error>
    where
        P: Declares<Q>,
    {
        self.paced_query::<Q, C>(path, Pace::immediate())
    }

    pub fn paced_query<Q: WorthQuery, C: QueryCodec<Q>>(
        &mut self,
        path: &'static str,
        pace: Pace,
    ) -> Result<(), Error>
    where
        P: Declares<Q>,
    {
        self.check_path(path)?;
        insert(&mut self.queries, path, Query::page::<Q, C>(pace))
    }

    /// A live-only route exposing one aggregate per disclosed bucket.
    pub fn grouped<Q: WorthQuery, C: GroupCodec<Q>>(
        &mut self,
        path: &'static str,
        pace: Pace,
    ) -> Result<(), Error>
    where
        P: Declares<Q>,
    {
        let subscribe: Box<Subscribe<P>> = Box::new(move |controller, params, signal| {
            let live = C::group(controller.live(codec::decode::<Q, C>(params)?, pace)?);
            let mut held = BTreeMap::new();
            Source::new(
                controller,
                live,
                move || signal.wake(),
                move |live| codec::groups::<Q, C>(&mut held, live.poll()?),
            )
        });
        self.check_path(path)?;
        insert(
            &mut self.queries,
            path,
            Query {
                name: Q::QUERY.name(),
                projection: codec::group_projection::<Q, C>(),
                read: None,
                subscribe,
            },
        )
    }

    /// An unconditional action rejects every If-Match.
    pub fn action<A: WorthAction, C: ActionCodec<A>>(
        &mut self,
        path: &'static str,
        handler: impl Fn(&mut Draft<'_, P, A>, &C::Input) -> Result<C::Output, Error>
            + Send
            + Sync
            + 'static,
    ) -> Result<(), Error>
    where
        P: Declares<A>,
    {
        self.mount::<A, C>(path, handler, None)
    }

    /// Recompute the disclosed query inside *each* attempt. Draft::query
    /// joins table and authorization reads to the commit fence. Replays
    /// bypass the closure, preserving the original successful precondition.
    pub fn conditional_action<A: WorthAction, C: ActionCodec<A>, Q: WorthQuery, D: QueryCodec<Q>>(
        &mut self,
        path: &'static str,
        query: impl Fn(&C::Input) -> Q + Send + Sync + 'static,
        handler: impl Fn(&mut Draft<'_, P, A>, &C::Input) -> Result<C::Output, Error>
            + Send
            + Sync
            + 'static,
    ) -> Result<(), Error>
    where
        P: Declares<A> + Declares<Q>,
    {
        self.mount::<A, C>(
            path,
            handler,
            Some(Box::new(move |draft, input| {
                let page = draft.query(query(input))?;
                wire::cursor(&codec::page::<Q, D>(page.rows())?)
            })),
        )
    }

    fn mount<A: WorthAction, C: ActionCodec<A>>(
        &mut self,
        path: &'static str,
        handler: impl Fn(&mut Draft<'_, P, A>, &C::Input) -> Result<C::Output, Error>
            + Send
            + Sync
            + 'static,
        validator: Option<Box<Validator<P, A, C::Input>>>,
    ) -> Result<(), Error>
    where
        P: Declares<A>,
    {
        self.check_path(path)?;
        let shape = ActionShape::of::<A, C>(validator.is_some());
        let write: Box<Write<P>> = Box::new(move |session, action, shape| {
            // Reject an unsupported precondition even if a prior mount
            // executed the same keyed request and the handler would not run.
            let expected = action
                .expected
                .as_ref()
                .map(|tag| {
                    validator
                        .as_ref()
                        .map(|check| (tag, check))
                        .ok_or(Error::Precondition)
                })
                .transpose()?;
            if shape.is_some_and(|shape| !ActionShape::accepts(&shape.input, &action.input, true)) {
                return Err(Error::Invalid);
            }
            let input = serde_json::from_value(action.input.clone()).map_err(|_| Error::Invalid)?;
            let subject = C::subject(&input, session.principal());
            let run = action.run(session.principal(), subject, A::ACTION.name())?;
            let acted = session.try_act::<A, _, Error>(run, subject, None, |draft| {
                if let Some((tag, check)) = expected
                    && tag != &check(draft, &input)?
                {
                    return Err(Error::Precondition);
                }
                let output = handler(draft, &input)?;
                let value = serde_json::to_value(output).map_err(|_| Error::Encoding)?;
                if shape.is_some_and(|shape| !ActionShape::accepts(&shape.output, &value, false)) {
                    return Err(Error::Encoding);
                }
                Ok(value)
            })?;
            match acted {
                Acted::Executed(result, _) => Ok(json!({"outcome":"Executed","result":result})),
                Acted::Replayed { .. } => {
                    Ok(json!({"outcome":"Replayed","committed":true,"route":path}))
                }
                Acted::InFlight => Err(Error::InFlight),
                Acted::Conflict => Err(Error::Conflict),
                Acted::Indeterminate(_) => Err(Error::Indeterminate),
            }
        });
        insert(&mut self.actions, path, MountedAction { shape, write })
    }

    fn check_path(&self, path: &str) -> Result<(), Error> {
        if self.fields.contains_key(path)
            || !path.starts_with('/')
            || path.starts_with("//")
            || path == "/ws"
            || path.split('/').any(|s| matches!(s, "." | ".."))
            || !path
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/-._~!$&'()*+,;=:@".contains(&b))
        {
            return Err(Error::Configuration);
        }
        Ok(())
    }

    pub(crate) fn read(
        &self,
        session: &Session<P>,
        path: &str,
        params: &Value,
    ) -> Result<Value, Error> {
        self.queries
            .get(path)
            .and_then(|q| q.read.as_ref())
            .ok_or(Error::Missing)?(session, params)
    }

    pub(crate) fn write(&self, session: &Session<P>, action: Action) -> Result<Value, Error> {
        let route = self
            .actions
            .get(action.path.as_str())
            .ok_or(Error::Missing)?;
        (route.write)(session, action, route.shape.as_ref())
    }

    pub(crate) fn subscribe(
        &self,
        session: Session<P>,
        path: &str,
        params: &Value,
        waker: &Arc<Waker>,
    ) -> Result<Peer, Error> {
        let (route, query) = self.queries.get_key_value(path).ok_or(Error::Missing)?;
        self.streams.lock().map_err(|_| Error::Transport)?.join(
            session,
            (query.name, route),
            params,
            waker,
            |controller, signal| (query.subscribe)(controller, params, signal),
        )
    }
}

fn insert<T>(
    routes: &mut BTreeMap<&'static str, T>,
    path: &'static str,
    route: T,
) -> Result<(), Error> {
    if routes.contains_key(path) {
        return Err(Error::Configuration);
    }
    routes.insert(path, route);
    Ok(())
}

impl Action {
    fn run(
        &self,
        caller: worth_query_host::PrincipalId,
        subject: worth_query_host::EntityId,
        name: &str,
    ) -> Result<Run, Error> {
        let Some(key) = &self.key else {
            return Ok(Run::Fresh);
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
            .framed(name.as_bytes())
            .fixed(&subject.to_le_bytes())
            .framed(&wire::canonical(&self.input)?)
            .framed(&wire::canonical(&json!(self.expected))?)
            .finish();
        Ok(Run::Keyed {
            key: RunKey::unbounded(raw),
            request,
        })
    }
}
