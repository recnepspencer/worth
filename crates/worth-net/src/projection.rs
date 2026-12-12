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
    DisclosedField, EntityId, Frame, ImmediatePages, LiveDelivery, PageFrame, PrincipalId,
    RowDelta, Session, Value,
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

type Poll = Box<dyn FnMut() -> Result<Update, worth_http::Error> + Send>;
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
        let recent = Arc::new(Mutex::new(Weak::<Page>::new()));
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
    pub fn evaluate(&mut self, now: i64) -> Result<Option<Snapshot>, Error> {
        if self.pending.is_some_and(|at| now < at) {
            return Ok(None);
        }
        let update = (self.poll)()?;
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
                if self.hash == Some(next.hash) {
                    return Ok(None);
                }
                self.hash = Some(next.hash);
                Ok(Some(next))
            }
        }
    }
}

#[derive(Default, Clone, PartialEq)]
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
        page: &mut Arc<Self>,
        frame: PageFrame<Q::From>,
    ) -> Result<Update, worth_http::Error> {
        let changes = match frame {
            Frame::Quiet => return Ok(Update::Quiet),
            Frame::Pending { until } => {
                return Ok(Update::Pending(
                    i64::try_from(until.get()).unwrap_or(i64::MAX),
                ))
            }
            Frame::Reset(rows) => {
                let current = Arc::make_mut(page);
                current.rows.clear();
                for (at, row) in rows.rows().iter().enumerate() {
                    current.insert::<Q>(at, row)?;
                }
                None
            }
            Frame::Delta(deltas) => {
                let current = Arc::make_mut(page);
                let mut changes = Vec::new();
                for delta in deltas {
                    if let Some(change) = current.apply::<Q>(delta)? {
                        changes.push(change);
                    }
                }
                Some(changes)
            }
        };
        Arc::make_mut(page).rows.shrink_to_fit();
        let page = Data::Page(page.rows.iter().map(|(_, row)| row.clone()).collect());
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

fn projection<Q: WorthQuery>(
    mut poll: impl FnMut() -> Result<PageFrame<Q::From>, worth_query_host::Error> + Send + 'static,
    recent: Arc<Mutex<Weak<Page>>>,
) -> Poll {
    let mut page = Arc::new(Page::default());
    Box::new(move || {
        let frame = poll()?;
        let update = Page::update::<Q>(&mut page, frame)?;
        if !matches!(update, Update::Current(_)) {
            return Ok(update);
        }
        let mut held = recent.lock().map_err(|_| worth_http::Error::Transport)?;
        if let Some(shared) = held.upgrade().filter(|other| *other == page) {
            page = shared;
        } else {
            *held = Arc::downgrade(&page);
        }
        Ok(update)
    })
}
