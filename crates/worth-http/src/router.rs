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
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use worth_id::Domain;
use worth_query_decl::lowering::{Declares, Derivation, ProgramScope, WorthAction, WorthQuery};
use worth_query_decl::WorthProgram;
use worth_query_host::{Acted, InstalledAction, Pace, Run, RunKey, Session, SnapshotRead};

type Read<P> = dyn Fn(&Session<P>, PageRequest) -> Result<(Value, String), Error> + Send + Sync;
type Subscribe<P> = dyn Fn(Arc<worth_query_host::LiveStreamController<P>>, &Value, Arc<Alarm>) -> Result<Source, Error>
    + Send
    + Sync;
type Write<P> =
    dyn Fn(&Session<P>, Action, Option<&ActionShape>) -> Result<Value, Error> + Send + Sync;
type PreconditionAttacher<P, A> = Box<
    dyn Fn(
            Run<'static, A>,
            &Value,
            &Expected,
            &Session<P>,
            Arc<Mutex<Option<Error>>>,
        ) -> Run<'static, A>
        + Send
        + Sync,
>;

#[derive(Clone)]
pub(crate) enum Expected {
    Page(String),
    Stream(String),
}
impl Expected {
    fn token(&self) -> &str {
        match self {
            Self::Page(token) | Self::Stream(token) => token,
        }
    }
}

pub(crate) struct Action {
    pub path: String,
    pub input: Value,
    pub key: Option<String>,
    pub expected: Option<Expected>,
}

pub(crate) struct Query<P: ProgramScope> {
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
            let options = match (request.cursor.as_ref(), request.limit) {
                (after, Some(limit)) => worth_query_host::QueryOptions::Page { after, limit },
                (Some(cursor), None) => worth_query_host::QueryOptions::After(cursor),
                (None, None) => worth_query_host::QueryOptions::First,
            };
            let page = pinned.query_with(query, options)?;
            let rows = codec::page::<Q, C>(page.rows())?;
            let next_cursor = page.next().map(|cursor| BASE.encode(cursor.as_bytes()));
            let validator = wire::Validator::new(session, Q::QUERY.name())
                .cursor(&rows, next_cursor.as_deref())?;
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

pub(crate) struct MountedAction<P: ProgramScope> {
    shape: Option<ActionShape>,
    write: Box<Write<P>>,
}

pub struct WorthHttpRouter<P: ProgramScope> {
    routes: BTreeMap<&'static str, RouteEntry<P>>,
    streams: Mutex<Streams<P>>,
}

impl<P: ProgramScope> Default for WorthHttpRouter<P> {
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
            Source::new_group(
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
        A: InstalledAction<P, Basis = worth_query_decl::lowering::Latest, Output = C::Output>
            + worth_query_decl::lowering::WorthRow,
        C: ActionCodec<A>,
    >(
        &mut self,
        path: &'static str,
    ) -> Result<(), Error>
    where
        P: Declares<worth_query_decl::lowering::Action, A>,
        Error: From<A::Refusal>,
    {
        self.mount::<A, C>(path, None)
    }

    /// Recompute the disclosed query inside *each* attempt. The precondition
    /// joins table and authorization reads to the commit fence. Replays
    /// bypass the precondition, preserving the original successful attempt.
    pub fn conditional_action<
        A: InstalledAction<P, Basis = worth_query_decl::lowering::Latest, Output = C::Output>
            + worth_query_decl::lowering::WorthRow,
        C: ActionCodec<A>,
        Q: WorthQuery,
        D: QueryCodec<Q>,
    >(
        &mut self,
        path: &'static str,
        query: impl Fn(&A) -> Q + Send + Sync + 'static,
    ) -> Result<(), Error>
    where
        P: Declares<worth_query_decl::lowering::Action, A>
            + Declares<worth_query_decl::lowering::Query, Q>,
        Error: From<A::Refusal>,
    {
        let query = Arc::new(query);
        self.mount::<A, C>(
            path,
            Some(Box::new(
                move |run, input_json, expected, session, failed| {
                    let validator = wire::Validator::new(session, Q::QUERY.name());
                    let query = query.clone();
                    let input_json = input_json.clone();
                    let expected = expected.to_owned();
                    let failed_make = failed.clone();
                    let failed_check = failed;
                    run.require_query(
                        move || match C::decode_input(&input_json) {
                            Ok(a) => Ok(query(&a)),
                            Err(e) => {
                                if let Ok(mut slot) = failed_make.lock() {
                                    *slot = Some(e);
                                }
                                Err(worth_query_host::Error::unsupported(
                                    "precondition",
                                    "input decode failed",
                                ))
                            }
                        },
                        move |page| match codec::page::<Q, D>(page.rows()).and_then(|rows| {
                            let next = match &expected {
                                Expected::Page(_) => {
                                    page.next().map(|cursor| BASE.encode(cursor.as_bytes()))
                                }
                                Expected::Stream(_) => None,
                            };
                            validator.cursor(&rows, next.as_deref())
                        }) {
                            Ok(actual) if actual == expected.token() => Ok(true),
                            Ok(_) => {
                                if let Ok(mut slot) = failed_check.lock() {
                                    *slot = Some(Error::Precondition);
                                }
                                Ok(false)
                            }
                            Err(e) => {
                                if let Ok(mut slot) = failed_check.lock() {
                                    *slot = Some(e);
                                }
                                Ok(false)
                            }
                        },
                    )
                },
            )),
        )
    }

    fn mount<
        A: InstalledAction<P, Basis = worth_query_decl::lowering::Latest, Output = C::Output>
            + worth_query_decl::lowering::WorthRow,
        C: ActionCodec<A>,
    >(
        &mut self,
        path: &'static str,
        attach_precondition: Option<PreconditionAttacher<P, A>>,
    ) -> Result<(), Error>
    where
        P: Declares<worth_query_decl::lowering::Action, A>,
        Error: From<A::Refusal>,
    {
        // Neither JSON transport can present a fresh proof or an approved plan.
        if A::ACTION.fresh_auth_policy().is_some() || A::ACTION.approval_rule().is_some() {
            return Err(Error::Configuration);
        }
        let shape = ActionShape::of::<A, C>()?;
        let write: Box<Write<P>> = Box::new(move |session, action, shape| {
            if shape.is_some_and(|shape| !ActionShape::accepts(&shape.input, &action.input)) {
                return Err(Error::Invalid);
            }
            let input = C::decode_input(&action.input)?;
            let subject = input.subject(session.principal()).into();
            let mut run = action.run::<A>(session.principal(), subject, input)?;
            let precondition_err = Arc::new(Mutex::new(None));
            let reject_if_match = action.expected.is_some();
            let mut unconditional_if_match = false;
            if let Some(expected) = &action.expected {
                if let Some(attach) = &attach_precondition {
                    run = attach(
                        run,
                        &action.input,
                        expected,
                        session,
                        precondition_err.clone(),
                    );
                } else {
                    unconditional_if_match = true;
                }
            }
            let mut encoded: Option<Value> = None;
            let outcome = session.act_checked::<A, Error>(run, |output| {
                if unconditional_if_match {
                    return Err(Error::Precondition);
                }
                let value = serde_json::to_value(output).map_err(|_| Error::Encoding)?;
                if shape.is_some_and(|shape| !ActionShape::accepts(&shape.output, &value)) {
                    return Err(Error::Encoding);
                }
                encoded = Some(value);
                Ok(())
            });
            let acted = match outcome {
                Ok(acted) => acted,
                Err(err) => {
                    if let Ok(mut slot) = precondition_err.lock()
                        && let Some(pre) = slot.take()
                    {
                        return Err(pre);
                    }
                    if reject_if_match
                        && matches!(&err, Error::Host(h) if h.spec().code == "EXPECTATION_FAILED" || h.spec().http_status == 412)
                    {
                        return Err(Error::Precondition);
                    }
                    return Err(err);
                }
            };
            Ok(match acted_error(acted)? {
                Some(output) => {
                    let result = match encoded {
                        Some(v) => v,
                        None => serde_json::to_value(&output).map_err(|_| Error::Encoding)?,
                    };
                    json!({"outcome":"Executed","result":result})
                }
                None => json!({"outcome":"Replayed","replayed":true,"committed":true,"route":path}),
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
        Acted::Withheld => Err(worth_query_host::Error::release_unavailable().into()),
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
        input: A,
    ) -> Result<Run<'static, A>, Error> {
        let run = Run::fresh(input);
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
            .framed(&wire::canonical(&json!(self
                .expected
                .as_ref()
                .map(Expected::token)))?)
            .finish();
        Ok(run.with_request_key(RunKey::unbounded(raw).with_request(request)))
    }
}
