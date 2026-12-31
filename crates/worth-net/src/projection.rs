//! An audience shares the host watch, on which each stream holds its own
//! interest: a commit wakes only the streams whose query reads what it
//! changed. Each stream tracks its own disclosed page and delivery count. Identical disclosed rows can share storage.
mod rows;
use crate::{lease, Error, ProjectedRow, ProjectionValue as Data, Scalar, WorthBin, WorthFrame};
use mio::Waker;
use rows::{Baseline, Pool};
use std::{
    collections::BTreeMap,
    marker::PhantomData,
    sync::{Arc, Mutex, Weak},
};
use worth_http::{Declares, Query, WorthQuery};
use worth_query_decl::lowering::{ProgramScope, Value};
use worth_query_decl::{lowering::DisclosedField, EntityId, PurposeId, Timestamp};
use worth_query_host::{
    DisclosedEntity, Frame, LiveDelivery, LiveStreamController, QueryPage, RelayedPage, RowDelta,
    Session,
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

type Open<P> = dyn Fn(&[u8], &Arc<LiveStreamController<P>>, Arc<Waker>) -> Result<Box<Stream>, Error>
    + Send
    + Sync;
/// Evaluates one query's page, whatever its row type, and answers the
/// fence that evaluation stands behind.
type Poll = dyn FnMut(bool) -> Result<(Option<Snapshot>, LiveDelivery), worth_http::Error> + Send;
pub(crate) struct Routes<P: ProgramScope> {
    open: BTreeMap<&'static str, Box<Open<P>>>,
    /// One live watch per audience: one principal acting for two purposes
    /// may be shown different rows, so it never shares a page across them.
    audiences: BTreeMap<(EntityId, Option<PurposeId>), Weak<LiveStreamController<P>>>,
}
impl<P: ProgramScope> Routes<P> {
    pub fn new() -> Self {
        Self {
            open: BTreeMap::new(),
            audiences: BTreeMap::new(),
        }
    }
    pub fn register<Q: WorthQuery>(
        &mut self,
        decode: impl Fn(&[u8]) -> Option<Q> + Send + Sync + 'static,
    ) -> Result<(), Error>
    where
        P: Declares<Query, Q>,
    {
        let name = Q::QUERY.name();
        if self.open.contains_key(name) {
            return Err(Error::Configuration);
        }
        let recent = Arc::new(Mutex::new(BTreeMap::new()));
        self.open.insert(
            name,
            Box::new(move |params, shared, waker| {
                let query = decode(params).ok_or(Error::Invalid)?;
                let page = shared.relayed(query, move || drop(waker.wake()))?;
                Ok(Box::new(Stream {
                    fence: page.delivery(),
                    boundary: page.next_posture_boundary()?,
                    hash: None,
                    sequence: 0,
                    resume: None,
                    poll: projection(page, recent.clone()),
                }))
            }),
        );
        Ok(())
    }
    pub(crate) fn join(
        &mut self,
        session: Session<P>,
        path: &str,
        params: &[u8],
        waker: &Arc<Waker>,
    ) -> Result<Slot, Error> {
        let audience = (session.principal(), session.purpose());
        let open = self.open.get(path).ok_or(Error::Invalid)?;
        self.audiences.retain(|_, a| a.strong_count() > 0);
        let shared = match self.audiences.get(&audience).and_then(Weak::upgrade) {
            Some(shared) => shared,
            None => {
                let shared = Arc::new(session.live_streams()?);
                self.audiences.insert(audience, Arc::downgrade(&shared));
                shared
            }
        };
        let stream = open(params, &shared, waker.clone())?;
        Ok(Slot { stream })
    }
}
/// A peer's stream, parked behind one pointer.
pub(crate) struct Slot {
    pub stream: Box<Stream>,
}
/// One stream, in a single allocation with the page it tells.
pub(crate) struct Stream<S: ?Sized = Poll> {
    fence: LiveDelivery,
    /// When its reader's authority next moves with no commit.
    pub boundary: Option<Timestamp>,
    pub hash: Option<[u8; 32]>,
    pub sequence: u64,
    /// The page a resuming peer already holds, until the first answer.
    pub resume: Option<Box<[u8; 32]>>,
    poll: S,
}
pub(crate) struct Snapshot {
    pub page: Data,
    pub changes: Option<Vec<Data>>,
    pub hash: [u8; 32],
}
impl Slot {
    pub fn withdrawn(&self) -> bool {
        self.stream.fence.assignment_withdrawn().unwrap_or(false)
    }
    pub fn authorized(&self) -> bool {
        matches!(self.stream.fence.is_continuous(), Ok(true))
    }
    pub fn wake_deadline(&self) -> Option<Timestamp> {
        self.stream.fence.wake_deadline()
    }
    pub fn evaluate(&mut self, reset: bool) -> Result<Option<Snapshot>, Error> {
        let (update, fence) = (self.stream.poll)(reset)?;
        self.stream.fence = fence;
        if !self.authorized() {
            return Err(Error::Unauthorized);
        }
        let Some(next) = update.filter(|next| reset || self.stream.hash != Some(next.hash)) else {
            return Ok(None);
        };
        self.stream.hash = Some(next.hash);
        Ok(Some(next))
    }
}

// The host and the wire encoder use the same disclosed baseline. Only
// the peer-local identifiers are specific to this stream. A reset for a
// renewed lease reuses the identifiers, even when the host is quiet.
struct Page<E> {
    rows: Baseline<E>,
    ids: Box<[u64]>,
    next: u64,
}
impl<E> Page<E> {
    fn insert(&mut self, ids: &mut Vec<u64>, at: usize) -> Result<[u8; 16], worth_http::Error> {
        use worth_http::Error::Encoding;
        if at > ids.len() {
            return Err(Encoding);
        }
        self.next = self.next.checked_add(1).ok_or(Encoding)?;
        ids.insert(at, self.next);
        Ok(u128::from(self.next).to_be_bytes())
    }

    fn update<Q: WorthQuery<From = E>>(
        &mut self,
        frame: Frame<QueryPage<E>, Vec<RowDelta<E>>>,
        rows: Vec<DisclosedEntity<E>>,
        reset: bool,
    ) -> Result<Option<Snapshot>, worth_http::Error> {
        use worth_http::Error::Encoding;
        if matches!(frame, Frame::Pending { .. }) || (!reset && matches!(frame, Frame::Quiet)) {
            return Ok(None);
        }
        let mut ids = std::mem::take(&mut self.ids).into_vec();
        if ids.is_empty() && !matches!(frame, Frame::Reset(_)) {
            let len = self.rows.current().ok_or(Encoding)?.len();
            let count = u64::try_from(len).map_err(|_| Encoding)?;
            let base = self.next.checked_sub(count).ok_or(Encoding)?;
            ids.extend((1..=count).map(|i| base + i));
        }
        let changes = match frame {
            Frame::Quiet | Frame::Pending { .. } => None,
            Frame::Reset(_) => {
                ids.clear();
                for at in 0..rows.len() {
                    self.insert(&mut ids, at)?;
                }
                self.rows.replace(rows)?;
                None
            }
            Frame::Delta(deltas) => {
                let changes = self.apply::<Q>(deltas, &mut ids)?;
                self.rows.replace(rows)?;
                Some(changes)
            }
        };
        let rows = self.rows.current().ok_or(Encoding)?;
        if ids.len() != rows.len() {
            return Err(Encoding);
        }
        let page = Data::Page(
            rows.iter()
                .zip(&ids)
                .map(|(row, id)| {
                    Ok(ProjectedRow {
                        id: u128::from(*id).to_be_bytes(),
                        fields: fields::<Q>(row.fields())?,
                    })
                })
                .collect::<Result<_, worth_http::Error>>()?,
        );
        // A consecutive suffix is fully determined by next and page length.
        // Keep explicit IDs only for pages with gaps or reordered inserts.
        if !ids
            .iter()
            .rev()
            .copied()
            .eq((1..=self.next).rev().take(rows.len()))
        {
            self.ids = ids.into_boxed_slice();
        }
        let bytes = WorthBin::encode(&WorthFrame::Reset {
            page: page.clone(),
            cursor: "0".repeat(lease::CURSOR_LEN),
        })?;
        Ok(Some(Snapshot {
            page,
            changes,
            hash: lease::digest(&[&bytes]),
        }))
    }

    fn apply<Q: WorthQuery<From = E>>(
        &mut self,
        deltas: Vec<RowDelta<E>>,
        ids: &mut Vec<u64>,
    ) -> Result<Vec<Data>, worth_http::Error> {
        use worth_http::Error::Encoding;
        let prior = self.rows.current().ok_or(Encoding)?;
        let mut order: Vec<_> = prior.iter().map(|row| row.entity()).collect();
        let mut changes = Vec::new();
        for delta in deltas {
            let change = match delta {
                RowDelta::Enter { at, row } => {
                    let id = self.insert(ids, at)?;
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
                    Data::Leave(u128::from(ids.remove(at)).to_be_bytes())
                }
                RowDelta::Update {
                    entity,
                    fields: patch,
                } => {
                    let at = order.iter().position(|e| *e == entity).ok_or(Encoding)?;
                    let id = *ids.get(at).ok_or(Encoding)?;
                    let old = self
                        .rows
                        .current()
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

fn projection<P: 'static, Q: WorthQuery>(
    mut relayed: RelayedPage<P, Q>,
    recent: Pool<Q::From>,
) -> impl FnMut(bool) -> Result<(Option<Snapshot>, LiveDelivery), worth_http::Error> + Send {
    let mut page = Page {
        rows: Baseline::new(recent),
        ids: Box::default(),
        next: 0,
    };
    move |reset| {
        let (frame, rows) = relayed.evaluate(page.rows.current())?;
        let update = page.update::<Q>(frame, rows, reset)?;
        Ok((update, relayed.delivery()))
    }
}
