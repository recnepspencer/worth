//! An audience shares the host watch. Each stream tracks its own disclosed
//! page and delivery count. Identical immutable pages can share storage.
use crate::{lease, Error, ProjectedRow, ProjectionValue as Data, Scalar, WorthBin, WorthFrame};
use mio::Waker;
use std::{
    collections::BTreeMap,
    marker::PhantomData,
    sync::{Arc, Mutex, Weak},
};
use worth_http::{Declares, WorthQuery};
use worth_query_host::{
    DisclosedEntity, DisclosedField, EntityId, Frame, ImmediatePages, LiveDelivery, PageFrame,
    PrincipalId, RowDelta, Session, Value,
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

type Poll = Box<dyn FnMut(bool) -> Result<Update, worth_http::Error> + Send>;
type Open<P> = dyn Fn(&[u8], &Arc<ImmediatePages<P>>) -> Result<Poll, Error> + Send + Sync;
pub(crate) struct Routes<P> {
    open: BTreeMap<&'static str, Box<Open<P>>>,
    watches: BTreeMap<PrincipalId, Weak<ImmediatePages<P>>>,
}
impl<P: 'static> Routes<P> {
    pub fn new() -> Self {
        Self {
            open: BTreeMap::new(),
            watches: BTreeMap::new(),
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
        let recent = Arc::new(Mutex::new(BTreeMap::new()));
        self.open.insert(
            name,
            Box::new(move |params, watch| {
                let poll = watch.page(decode(params).ok_or(Error::Invalid)?)?;
                let recent = recent.clone();
                Ok(projection::<Q>(poll, recent))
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
    ) -> Result<Slot, Error> {
        let principal = session.principal();
        let open = self.open.get(path).ok_or(Error::Invalid)?;
        self.watches.retain(|_, w| w.strong_count() > 0);
        let watch = match self.watches.get(&principal).and_then(Weak::upgrade) {
            Some(w) if w.delivery()?.posture()?.is_some() => w,
            _ => {
                let wake = waker.clone();
                let w = Arc::new(
                    session
                        .live_streams()?
                        .immediate_pages(move || drop(wake.wake()))?,
                );
                self.watches.insert(principal, Arc::downgrade(&w));
                w
            }
        };
        Ok(Slot {
            principal,
            audience,
            fence: watch.delivery()?,
            boundary: watch.next_posture_boundary()?.map(|t| t.unix_micros()),
            poll: open(params, &watch)?,
            pending: None,
            hash: None,
        })
    }
}
pub(crate) struct Slot {
    pub principal: PrincipalId,
    pub audience: [u8; 32],
    fence: LiveDelivery,
    pub boundary: Option<i64>,
    poll: Poll,
    pub pending: Option<i64>,
    pub hash: Option<[u8; 32]>,
}
enum Update {
    Quiet,
    Pending(i64),
    Current(Snapshot),
}
pub(crate) struct Snapshot {
    pub page: Data,
    pub changes: Option<Vec<Data>>,
    pub hash: [u8; 32],
}
impl Slot {
    pub fn withdrawn(&self) -> bool {
        self.fence.assignment_withdrawn().unwrap_or(false)
    }
    pub fn authorized(&self) -> bool {
        matches!(self.fence.posture(), Ok(Some(_)))
    }
    pub fn evaluate(&mut self, now: i64, reset: bool) -> Result<Option<Snapshot>, Error> {
        if self.pending.is_some_and(|at| now < at) {
            return Ok(None);
        }
        let update = (self.poll)(reset)?;
        if !self.authorized() {
            return Err(Error::Unauthorized);
        }
        self.pending = None;
        match update {
            Update::Pending(until) => {
                self.pending = Some(until);
                Ok(None)
            }
            Update::Quiet => Ok(None),
            Update::Current(next) => {
                if !reset && self.hash == Some(next.hash) {
                    return Ok(None);
                }
                self.hash = Some(next.hash);
                Ok(Some(next))
            }
        }
    }
}

// The host and the wire encoder use the same disclosed baseline. Only
// the peer-local identifiers are specific to this stream. A reset for a
// renewed lease reuses the identifiers, even when the host is quiet.
type Rows<E> = BTreeMap<EntityId, Weak<DisclosedEntity<E>>>;
struct Page<E> {
    rows: Option<Box<[Arc<DisclosedEntity<E>>]>>,
    ids: Vec<u64>,
    next: u64,
}
impl<E> Page<E> {
    fn insert(&mut self, at: usize) -> Result<[u8; 16], worth_http::Error> {
        use worth_http::Error::Encoding;
        if at > self.ids.len() {
            return Err(Encoding);
        }
        self.next = self.next.checked_add(1).ok_or(Encoding)?;
        self.ids.insert(at, self.next);
        Ok(u128::from(self.next).to_be_bytes())
    }

    fn update<Q: WorthQuery<From = E>>(
        &mut self,
        frame: PageFrame<E>,
        rows: Vec<DisclosedEntity<E>>,
        recent: &Mutex<Rows<E>>,
        reset: bool,
    ) -> Result<Update, worth_http::Error> {
        let changes = match frame {
            Frame::Quiet if !reset => return Ok(Update::Quiet),
            Frame::Quiet => None,
            Frame::Pending { until } => {
                return Ok(Update::Pending(
                    i64::try_from(until.get()).unwrap_or(i64::MAX),
                ))
            }
            Frame::Reset(_) => {
                self.ids.clear();
                for at in 0..rows.len() {
                    self.insert(at)?;
                }
                self.replace(rows, recent)?;
                None
            }
            Frame::Delta(deltas) => {
                let changes = self.apply::<Q>(deltas)?;
                self.replace(rows, recent)?;
                Some(changes)
            }
        };
        let rows = self.rows.as_deref().ok_or(worth_http::Error::Encoding)?;
        let page = Data::Page(
            rows.iter()
                .zip(&self.ids)
                .map(|(row, id)| {
                    Ok(ProjectedRow {
                        id: u128::from(*id).to_be_bytes(),
                        fields: fields::<Q>(row.fields())?,
                    })
                })
                .collect::<Result<_, worth_http::Error>>()?,
        );
        let bytes = WorthBin::encode(&WorthFrame::Reset {
            page: page.clone(),
            cursor: "0".repeat(lease::CURSOR_LEN),
        })?;
        Ok(Update::Current(Snapshot {
            page,
            changes,
            hash: lease::digest(&[&bytes]),
        }))
    }

    fn replace(
        &mut self,
        rows: Vec<DisclosedEntity<E>>,
        recent: &Mutex<Rows<E>>,
    ) -> Result<(), worth_http::Error> {
        if self.ids.len() != rows.len() {
            return Err(worth_http::Error::Encoding);
        }
        self.ids.shrink_to_fit();
        // Compare the entire independently disclosed row. A matching entity
        // alone never authorizes reuse of another reader's fields.
        let mut pool = recent.lock().map_err(|_| worth_http::Error::Transport)?;
        self.rows = Some(
            rows.into_iter()
                .map(|row| {
                    if let Some(shared) = pool.get(&row.entity()).and_then(Weak::upgrade)
                        && shared.fields().eq(row.fields())
                    {
                        return shared;
                    }
                    let row = Arc::new(row);
                    pool.insert(row.entity(), Arc::downgrade(&row));
                    row
                })
                .collect(),
        );
        pool.retain(|_, row| row.strong_count() != 0);
        Ok(())
    }

    fn apply<Q: WorthQuery<From = E>>(
        &mut self,
        deltas: Vec<RowDelta<E>>,
    ) -> Result<Vec<Data>, worth_http::Error> {
        use worth_http::Error::Encoding;
        let prior = self.rows.as_deref().ok_or(Encoding)?;
        let mut order: Vec<_> = prior.iter().map(|row| row.entity()).collect();
        let mut changes = Vec::new();
        for delta in deltas {
            let change = match delta {
                RowDelta::Enter { at, row } => {
                    let id = self.insert(at)?;
                    order.insert(at, row.entity());
                    Data::Enter {
                        at: u32::try_from(at).map_err(|_| Encoding)?,
                        row: ProjectedRow {
                            id,
                            fields: fields::<Q>(row.fields())?,
                        },
                    }
                }
                RowDelta::Leave(id) => {
                    let at = order.iter().position(|e| *e == id).ok_or(Encoding)?;
                    order.remove(at);
                    Data::Leave(u128::from(self.ids.remove(at)).to_be_bytes())
                }
                RowDelta::Update {
                    entity,
                    fields: patch,
                } => {
                    let at = order.iter().position(|e| *e == entity).ok_or(Encoding)?;
                    let id = *self.ids.get(at).ok_or(Encoding)?;
                    let old = self
                        .rows
                        .as_deref()
                        .and_then(|rows| rows.iter().find(|row| row.entity() == entity))
                        .ok_or(Encoding)?;
                    // Distinct disclosure states can both encode as Null.
                    // A simultaneous visible edit must not reveal that transition.
                    let changed = fields::<Q>(patch.iter().filter(|(i, field)| {
                        let before = old.fields().nth(*i).and_then(|(_, f)| f);
                        before.and_then(DisclosedField::value)
                            != field.and_then(DisclosedField::value)
                    }))?;
                    if changed.is_empty() {
                        continue;
                    }
                    Data::Update(ProjectedRow {
                        id: u128::from(id).to_be_bytes(),
                        fields: changed,
                    })
                }
            };
            changes.push(change);
        }
        Ok(changes)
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

type Evaluation<E> = Result<(PageFrame<E>, Vec<DisclosedEntity<E>>), worth_query_host::Error>;

fn projection<Q: WorthQuery>(
    mut poll: impl FnMut(Option<&[Arc<DisclosedEntity<Q::From>>]>) -> Evaluation<Q::From>
        + Send
        + 'static,
    recent: Arc<Mutex<Rows<Q::From>>>,
) -> Poll {
    let mut page = Page {
        rows: None,
        ids: Vec::new(),
        next: 0,
    };
    Box::new(move |reset| {
        let (frame, rows) = poll(page.rows.as_deref())?;
        page.update::<Q>(frame, rows, &recent, reset)
    })
}
