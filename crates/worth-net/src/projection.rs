//! A shared live evaluation per audience and parameter set. Revisions are
//! private cache positions. Only the peer's delivery counter goes on the wire.
use crate::{lease, Error, ProjectedRow, ProjectionValue as Data, Scalar, WorthBin, WorthFrame};
use mio::Waker;
use std::{
    collections::BTreeMap,
    marker::PhantomData,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, Weak,
    },
};
use worth_http::{Declares, LiveSource, LiveStreamController, WorthQuery};
use worth_query_host::{
    DisclosedField, EntityId, Frame, Pace, PageFrame, PrincipalId, RowDelta, Session, Value,
};

pub struct ProjectionStream<Q> {
    pub(crate) params: Vec<u8>,
    query: PhantomData<fn() -> Q>,
}
impl<Q: WorthQuery> ProjectionStream<Q> {
    /// Parameters use the program's registered binary parameter codec.
    pub fn new(params: Vec<u8>) -> Self {
        Self {
            params,
            query: PhantomData,
        }
    }
}

type Open<P> = dyn Fn(
        &[u8],
        Arc<LiveStreamController<P>>,
        Arc<Signal>,
    ) -> Result<LiveSource<Option<Snapshot>>, Error>
    + Send
    + Sync;
type Key = (PrincipalId, [u8; 32]);
pub(crate) struct Routes<P> {
    open: BTreeMap<&'static str, Box<Open<P>>>,
    slots: BTreeMap<Key, Weak<Slot>>,
    controllers: BTreeMap<PrincipalId, Weak<LiveStreamController<P>>>,
}
impl<P: 'static> Routes<P> {
    pub fn new() -> Self {
        Self {
            open: BTreeMap::new(),
            slots: BTreeMap::new(),
            controllers: BTreeMap::new(),
        }
    }
    pub fn register<Q: WorthQuery>(
        &mut self,
        decode: impl Fn(&[u8]) -> Option<Q> + Send + Sync + 'static,
    ) -> Result<(), Error>
    where
        P: Declares<Q>,
    {
        let name = Q::QUERY.name();
        if self.open.contains_key(name) {
            return Err(Error::Configuration);
        }
        self.open.insert(
            name,
            Box::new(move |params, controller, signal| {
                let live =
                    controller.live(decode(params).ok_or(Error::Invalid)?, Pace::immediate())?;
                let mut page = Page::default();
                Ok(LiveSource::new(
                    controller,
                    live,
                    move || signal.wake(),
                    move |live| page.update::<Q>(live.poll()?),
                )?)
            }),
        );
        Ok(())
    }
    pub(crate) fn join(
        &mut self,
        session: Session<P>,
        path: &str,
        params: &[u8],
        audience: [u8; 32],
        waker: &Arc<Waker>,
    ) -> Result<Arc<Slot>, Error> {
        let principal = session.principal();
        let key = (principal, audience);
        self.slots.retain(|_, s| s.strong_count() > 0);
        if let Some(slot) = self.slots.get(&key).and_then(Weak::upgrade)
            && slot.authorized()
        {
            return Ok(slot);
        }
        let open = self.open.get(path).ok_or(Error::Invalid)?;
        self.controllers.retain(|_, c| c.strong_count() > 0);
        let controller = match self.controllers.get(&principal).and_then(Weak::upgrade) {
            Some(c) => c,
            None => {
                let c = Arc::new(session.live_streams()?);
                self.controllers.insert(principal, Arc::downgrade(&c));
                c
            }
        };
        let signal = Arc::new(Signal {
            dirty: AtomicBool::new(false),
            waker: waker.clone(),
        });
        let mut source = open(params, controller, signal.clone())?;
        let (first, boundary) = source.evaluate()?;
        let latest = first.ok_or(Error::Busy)?;
        let slot = Arc::new(Slot {
            principal,
            audience,
            signal,
            boundary,
            state: Mutex::new(Some(State {
                source,
                latest,
                revision: 1,
            })),
        });
        self.slots.insert(key, Arc::downgrade(&slot));
        Ok(slot)
    }
}

struct Signal {
    dirty: AtomicBool,
    waker: Arc<Waker>,
}
impl Signal {
    fn wake(&self) {
        self.dirty.store(true, Ordering::Release);
        drop(self.waker.wake());
    }
}

pub(crate) struct Slot {
    pub principal: PrincipalId,
    pub audience: [u8; 32],
    signal: Arc<Signal>,
    pub boundary: Option<i64>,
    state: Mutex<Option<State>>,
}
struct State {
    source: LiveSource<Option<Snapshot>>,
    latest: Snapshot,
    revision: u64,
}
pub(crate) struct Snapshot {
    pub page: Data,
    pub changes: Option<Vec<Data>>,
    pub hash: [u8; 32],
}
impl Slot {
    pub fn authorized(&self) -> bool {
        self.state.lock().is_ok_and(|s| {
            s.as_ref()
                .is_some_and(|s| matches!(s.source.posture(), Ok(Some(_))))
        })
    }
    pub fn visit(
        &self,
        send: impl FnOnce(u64, &Snapshot) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut held = self.state.lock().map_err(|_| Error::Transport)?;
        let s = held.as_mut().ok_or(Error::Unauthorized)?;
        if self.signal.dirty.swap(false, Ordering::AcqRel) {
            let update = match s.source.evaluate() {
                Ok((update, _)) => update,
                Err(e) => {
                    *held = None;
                    self.signal.wake();
                    return Err(e.into());
                }
            };
            if let Some(next) = update
                && next.hash != s.latest.hash
            {
                s.latest = next;
                s.revision = s.revision.checked_add(1).ok_or(Error::Busy)?;
            }
        }
        send(s.revision, &s.latest)
    }
}

#[derive(Default)]
struct Page {
    rows: Vec<(EntityId, ProjectedRow)>,
    next: u128,
}
impl Page {
    fn insert<Q: WorthQuery>(
        &mut self,
        at: usize,
        row: &worth_query_host::DisclosedEntity<Q::From>,
    ) -> Result<ProjectedRow, worth_http::Error> {
        self.next = self
            .next
            .checked_add(1)
            .ok_or(worth_http::Error::Encoding)?;
        let projected = ProjectedRow {
            id: self.next.to_be_bytes(),
            fields: fields::<Q>(row.fields())?,
        };
        if at > self.rows.len() {
            return Err(worth_http::Error::Encoding);
        }
        self.rows.insert(at, (row.entity(), projected.clone()));
        Ok(projected)
    }
    fn update<Q: WorthQuery>(
        &mut self,
        frame: PageFrame<Q::From>,
    ) -> Result<Option<Snapshot>, worth_http::Error> {
        let changes = match frame {
            Frame::Quiet => return Ok(None),
            Frame::Pending { .. } => return Err(worth_http::Error::Busy),
            Frame::Reset(page) => {
                self.rows.clear();
                for (at, row) in page.rows().iter().enumerate() {
                    self.insert::<Q>(at, row)?;
                }
                None
            }
            Frame::Delta(deltas) => {
                let mut changes = Vec::new();
                for delta in deltas {
                    if let Some(change) = self.apply::<Q>(delta)? {
                        changes.push(change);
                    }
                }
                Some(changes)
            }
        };
        let page = Data::Page(self.rows.iter().map(|(_, row)| row.clone()).collect());
        let bytes = WorthBin::encode(&WorthFrame::Reset {
            page: page.clone(),
            cursor: String::new(),
        })?;
        Ok(Some(Snapshot {
            page,
            changes,
            hash: lease::digest(&[&bytes]),
        }))
    }
    fn apply<Q: WorthQuery>(
        &mut self,
        delta: RowDelta<Q::From>,
    ) -> Result<Option<Data>, worth_http::Error> {
        use worth_http::Error::Encoding;
        Ok(Some(match delta {
            RowDelta::Enter { at, row } => Data::Enter {
                at: u32::try_from(at).map_err(|_| Encoding)?,
                row: self.insert::<Q>(at, &row)?,
            },
            RowDelta::Leave(id) => {
                let at = self
                    .rows
                    .iter()
                    .position(|(e, _)| *e == id)
                    .ok_or(Encoding)?;
                Data::Leave(self.rows.remove(at).1.id)
            }
            RowDelta::Update {
                entity,
                fields: patch,
            } => {
                let (_, row) = self
                    .rows
                    .iter_mut()
                    .find(|(e, _)| *e == entity)
                    .ok_or(Encoding)?;
                let mut changed = Vec::new();
                for (index, value) in fields::<Q>(patch.iter())? {
                    let (_, held) = row
                        .fields
                        .iter_mut()
                        .find(|(i, _)| *i == index)
                        .ok_or(Encoding)?;
                    if *held != value {
                        *held = value.clone();
                        changed.push((index, value));
                    }
                }
                if changed.is_empty() {
                    return Ok(None);
                }
                Data::Update(ProjectedRow {
                    id: row.id,
                    fields: changed,
                })
            }
        }))
    }
}
fn fields<'a, Q: WorthQuery>(
    slots: impl Iterator<Item = (usize, Option<&'a DisclosedField>)>,
) -> Result<Vec<(u16, Scalar)>, worth_http::Error> {
    use worth_http::Error::Encoding;
    let selected = Q::QUERY.selected();
    slots
        .filter(|(i, _)| selected.is_empty() || selected.iter().any(|f| f.index() == *i))
        .map(|(i, f)| {
            let scalar = match f.and_then(DisclosedField::value) {
                None => Scalar::Null,
                Some(Value::Bool(v)) => Scalar::Bool(*v),
                Some(Value::Int(v)) => Scalar::Int(*v),
                Some(Value::UInt(v)) => Scalar::UInt(*v),
                Some(Value::Text(v)) => Scalar::Text(v.to_string()),
                Some(Value::Timestamp(v)) => Scalar::Timestamp(v.unix_micros()),
                Some(Value::Bytes(v)) => Scalar::Bytes(v.as_bytes().to_vec().into()),
                Some(Value::Decimal(v)) => Scalar::Decimal(v.to_string()),
                Some(Value::Entity(v)) => Scalar::Entity(v.to_le_bytes()),
                Some(
                    Value::Stamp(_)
                    | Value::Secret(_)
                    | Value::Float(_)
                    | Value::Date(_)
                    | Value::BigInt(_)
                    | Value::Name(_)
                    | Value::Blob(_),
                ) => return Err(Encoding),
            };
            Ok((u16::try_from(i).map_err(|_| Encoding)?, scalar))
        })
        .collect()
}
