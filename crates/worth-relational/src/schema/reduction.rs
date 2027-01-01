//! The slot dispatches once per operation. All node loads, comparisons and
//! combinations below it are monomorphized for the installed summary.
use super::Schema;
use crate::pages::{
    put_tree, take_tree, Incoming, Outgoing, PageCodec, PagedTreeStore, Pages, TreeWire,
};

use crate::Error;
use std::sync::{Arc, OnceLock};
use worth_id::{usize_to_u64, Derivation, Domain, EntityId, SchemaAspectId};
use worth_ptree::{Edit, Folded, PTree};
use worth_store::PageRef;
use worth_value::{
    decode_admitted, encode_column, DecodeBudget, Value, WorthBinaryValue, WorthSummary,
};

pub(crate) type Group = (EntityId, Vec<u8>);
pub(crate) type Contribution = ((EntityId, Vec<u8>, EntityId), i64);
pub(crate) type GroupEdit = (Option<Contribution>, Option<Contribution>);
pub(crate) type Total = (u64, i128);
type Root = (TreeWire<Vec<u8>>, TreeWire<Vec<u8>>);

/// A pure, typed conversion from declared local fields to a member summary.
// v2-guard: law-trait
pub trait ReductionSource: 'static {
    type Summary: WorthSummary;
    fn leaf(values: &[Value]) -> Result<Self::Summary, Error>;
    const SIGNED: Option<fn(&Self::Summary) -> Option<(u64, i128)>> = None;
}

/// Physical input order is owner, group fields, order fields, leaf fields.
pub struct ReductionPlan {
    pub(crate) aspect: SchemaAspectId,
    pub(crate) unit: &'static str,
    pub(crate) fingerprint: u64,
    pub(crate) sources: Vec<SchemaAspectId>,
    pub(crate) keys: usize,
    pub(crate) order: usize,
    pub(crate) reference_owner: Option<worth_id::TableId>,
    signed: bool,
    open: fn(Root, &mut Incoming<'_>) -> Result<Arc<dyn Index>, Error>,
}

impl ReductionPlan {
    pub fn new<R: ReductionSource>(
        aspect: SchemaAspectId,
        unit: &'static str,
        sources: Vec<SchemaAspectId>,
        keys: usize,
        order: usize,
    ) -> Self {
        Self {
            aspect,
            unit,
            sources,
            keys,
            order,
            reference_owner: None,
            signed: R::SIGNED.is_some(),
            fingerprint: R::Summary::FINGERPRINT.wire_tag(),
            open: Tree::<R>::open,
        }
    }
    /// A reference groups rows across disclosure classes. Its target
    /// does not confer permission to read the contributors.
    #[must_use]
    pub fn by_reference(mut self, owner: worth_id::TableId) -> Self {
        self.reference_owner = Some(owner);
        self
    }
    pub(crate) fn prefix(&self) -> usize {
        1usize.saturating_add(self.keys).saturating_add(self.order)
    }
    pub(crate) fn signed_sources(&self) -> Result<&[SchemaAspectId], Error> {
        if self.reference_owner.is_none()
            && self.signed
            && (1..=4).contains(&self.keys)
            && self.order == 0
            && self.sources.len() == self.keys + 2
            // An owner total encodes the same reference as both class and
            // sole key. The amount must still be a separate source.
            && (matches!(self.sources.as_slice(), [owner, key, amount] if owner == key && key != amount)
                || self.sources.iter().enumerate().all(|(i, source)| {
                    !self.sources.iter().take(i).any(|prior| prior == source)
                }))
        {
            Ok(&self.sources)
        } else {
            Err(Error::Schema("expected a signed bucket reduction"))
        }
    }
    pub(crate) fn address(&self, fields: &[Value]) -> Result<(EntityId, Vec<u8>), Error> {
        let Some((Value::Entity(owner), rest)) = fields.split_first() else {
            return Err(Error::Corrupt("reduction owner"));
        };
        let keys = rest
            .get(..self.keys)
            .ok_or(Error::Corrupt("reduction key"))?;
        Ok((*owner, key_bytes(keys)?))
    }
}

pub(crate) fn key_bytes(keys: &[Value]) -> Result<Vec<u8>, Error> {
    encode_column(&keys.to_vec())
        .map(|b| b.into_vec())
        .map_err(|_| Error::Schema("invalid group key"))
}

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
struct Member(EntityId, Vec<u8>, Vec<Vec<u8>>, EntityId);
impl PageCodec for Member {
    type Wire = ((EntityId, Vec<u8>), (Vec<Vec<u8>>, EntityId));
    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok(((self.0, self.1.clone()), (self.2.clone(), self.3)))
    }
    fn unwire(
        ((owner, key), (order, id)): Self::Wire,
        _: &mut Incoming<'_>,
    ) -> Result<Self, Error> {
        Ok(Self(owner, key, order, id))
    }
}

fn range(owner: EntityId, key: &[u8]) -> std::ops::Range<Member> {
    let first = EntityId::new(worth_id::TableId::new(0), 0, 0);
    let mut end = key.to_vec();
    end.push(0);
    Member(owner, key.to_vec(), Vec::new(), first)..Member(owner, end, Vec::new(), first)
}

// Local page codec for application-defined values. The transparent value
// has exactly S's wire representation, including its unit fingerprint.
#[derive(Clone, Eq, PartialEq)]
struct Leaf<S>(S);
impl<S: WorthSummary> WorthBinaryValue for Leaf<S> {
    const FINGERPRINT: worth_value::TypeFingerprint = S::FINGERPRINT;
    const MIN_WIRE_BYTES: usize = S::MIN_WIRE_BYTES;
    fn encode(&self, out: &mut worth_value::ColumnWriter) -> Result<(), worth_value::Error> {
        self.0.encode(out)
    }
    fn decode(input: &mut worth_value::ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        S::decode(input).map(Self)
    }
}
impl<S: WorthSummary> WorthSummary for Leaf<S> {
    const MAX_WIRE_BYTES: usize = S::MAX_WIRE_BYTES;
    fn empty() -> Self {
        Self(S::empty())
    }
    fn combine(&self, later: &Self) -> Self {
        Self(self.0.combine(&later.0))
    }
    fn samples() -> Vec<Self> {
        S::samples().into_iter().map(Self).collect()
    }
}
fn encode<S: WorthSummary>(value: &S) -> Result<Vec<u8>, Error> {
    let bytes = encode_column(value)
        .map_err(|_| Error::Corrupt("invalid reduction encoding"))?
        .into_vec();
    if bytes.len() > S::MAX_WIRE_BYTES.saturating_add(8) {
        return Err(Error::Corrupt("oversized summary"));
    }
    Ok(bytes)
}
fn decode<S: WorthSummary>(bytes: &[u8]) -> Result<S, Error> {
    if bytes.len() > S::MAX_WIRE_BYTES.saturating_add(8) {
        return Err(Error::Corrupt("oversized summary"));
    }
    decode_admitted(bytes, DecodeBudget::STORED)
        .map_err(|_| Error::Corrupt("invalid reduction summary"))
}
impl<S: WorthSummary> PageCodec for Leaf<S> {
    type Wire = S;
    fn wire(&self, _: &mut Outgoing<'_>) -> Result<S, Error> {
        Ok(self.0.clone())
    }
    fn unwire(value: S, _: &mut Incoming<'_>) -> Result<Self, Error> {
        if !value.valid_length(1) {
            return Err(Error::Corrupt("reduction member count"));
        }
        Ok(Self(value))
    }
}
impl<S: WorthSummary> PageCodec for Folded<Leaf<S>> {
    type Wire = Vec<u8>;
    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Vec<u8>, Error> {
        encode(&self.value().0)
    }
    fn unwire(value: Vec<u8>, _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(Self::new(Leaf(decode(&value)?)))
    }
    fn validate_length(&self, len: usize) -> Result<(), Error> {
        if len == 0 || !self.value().0.valid_length(usize_to_u64(len)) {
            return Err(Error::Corrupt("reduction summary length"));
        }
        Ok(())
    }
}

type Members<S> =
    PTree<Member, Leaf<S>, Folded<Leaf<S>>, PagedTreeStore<Member, Leaf<S>, Folded<Leaf<S>>>>;
// The scalar may be noncommutative and must stay in application order.
// Fold deadlines in time order in the same slot. A display can then
// exclude an expired prefix without visiting it or dropping later wakes.
#[derive(Clone, Copy, Eq, PartialEq)]
struct Earliest(Option<i64>);
impl WorthBinaryValue for Earliest {
    const FINGERPRINT: worth_value::TypeFingerprint = Option::<i64>::FINGERPRINT;
    const MIN_WIRE_BYTES: usize = 1;
    fn encode(&self, out: &mut worth_value::ColumnWriter) -> Result<(), worth_value::Error> {
        self.0.encode(out)
    }
    fn decode(input: &mut worth_value::ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        Option::decode(input).map(Self)
    }
}
impl WorthSummary for Earliest {
    const MAX_WIRE_BYTES: usize = 9;
    fn empty() -> Self {
        Self(None)
    }
    fn combine(&self, later: &Self) -> Self {
        Self(crate::kernel::earliest(self.0, later.0))
    }
    fn samples() -> Vec<Self> {
        vec![Self(None), Self(Some(i64::MIN)), Self(Some(i64::MAX))]
    }
    fn valid_length(&self, members: u64) -> bool {
        self.0.is_some() == (members > 0)
    }
}

type DeadlineKey = ((EntityId, Vec<u8>), (i64, EntityId));
type DeadlineLeaf = Leaf<Earliest>;
type Deadlines = PTree<
    DeadlineKey,
    DeadlineLeaf,
    Folded<DeadlineLeaf>,
    PagedTreeStore<DeadlineKey, DeadlineLeaf, Folded<DeadlineLeaf>>,
>;
struct Tree<R: ReductionSource>(Members<R::Summary>, Deadlines);

type Image<'a> = (&'a [Value], Option<i64>);
pub(crate) type Rows<'a> =
    std::collections::BTreeMap<EntityId, (Option<Image<'a>>, Option<Image<'a>>)>;
pub(crate) trait Index: Send + Sync {
    fn wire(&self, out: &mut Outgoing<'_>) -> Result<Root, Error>;
    fn apply(&self, plan: &ReductionPlan, changes: Rows<'_>) -> Result<Arc<dyn Index>, Error>;
    fn staged(&self, changes: Vec<GroupEdit>) -> Result<Arc<dyn Index>, Error>;
    fn total(&self, group: &Group) -> Result<Total, Error>;
    fn every_member(
        &self,
        owner: EntityId,
        key: &[u8],
        allow: &mut dyn FnMut(EntityId) -> Result<bool, Error>,
    ) -> Result<bool, Error>;
    fn read(&self, owner: EntityId, key: &[u8]) -> Result<Vec<u8>, Error>;
    fn deadline(
        &self,
        owner: EntityId,
        key: &[u8],
        sample: Option<i64>,
    ) -> Result<Option<i64>, Error>;
}

impl<R: ReductionSource> Tree<R> {
    fn open(root: Root, input: &mut Incoming<'_>) -> Result<Arc<dyn Index>, Error> {
        Ok(Arc::new(Self(
            take_tree(root.0, input)?,
            take_tree(root.1, input)?,
        )))
    }
    fn edited(
        &self,
        edits: Vec<Edit<Member, Leaf<R::Summary>>>,
        deadlines: Deadlines,
    ) -> Result<Arc<dyn Index>, Error> {
        let tree = self.0.edit_batch(edits)?;
        if !tree.is_empty() {
            tree.summary().validate_length(tree.len())?;
        }
        Ok(Arc::new(Self(tree, deadlines)))
    }
}

impl<R: ReductionSource> Index for Tree<R> {
    fn wire(&self, out: &mut Outgoing<'_>) -> Result<Root, Error> {
        Ok((put_tree(&self.0, out)?, put_tree(&self.1, out)?))
    }
    fn apply(&self, plan: &ReductionPlan, changes: Rows<'_>) -> Result<Arc<dyn Index>, Error> {
        let mut timers = Vec::new();
        let mut removes = Vec::new();
        let mut puts = Vec::new();
        for (id, (before, after)) in changes {
            let member = |fields: &[Value]| {
                let (owner, key) = plan.address(fields)?;
                let order = fields
                    .get(1 + plan.keys..plan.prefix())
                    .ok_or(Error::Corrupt("reduction order"))?
                    .iter()
                    .map(|v| {
                        v.ordered_key()
                            .ok_or(Error::Schema("unordered reduction field"))
                    })
                    .collect::<Result<_, _>>()?;
                Ok::<_, Error>(Member(owner, key, order, id))
            };
            let timer = |(fields, end): Image<'_>| -> Result<_, Error> {
                end.map(|time| Ok((plan.address(fields)?, (time, id))))
                    .transpose()
            };
            let prior = before.map(timer).transpose()?.flatten();
            let next = after.map(timer).transpose()?.flatten();
            if prior != next {
                if let Some(k) = prior {
                    timers.push(Edit::Remove(k));
                }
                if let Some(k) = next {
                    let (_, (end, _)) = k;
                    timers.push(Edit::Put(k, Leaf(Earliest(Some(end)))));
                }
            }
            if before.map(|i| i.0) == after.map(|i| i.0) {
                continue;
            }
            let old = before.map(|i| member(i.0)).transpose()?;
            let new = after.map(|i| member(i.0)).transpose()?;
            if old != new
                && let Some(key) = old
            {
                removes.push(Edit::Remove(key));
            }
            if let (Some(key), Some((fields, _))) = (new, after) {
                let values = fields
                    .get(plan.prefix()..)
                    .ok_or(Error::Corrupt("reduction leaf"))?;
                let summary = R::leaf(values)?;
                encode(&summary)?;
                puts.push(Edit::Put(key, Leaf(summary)));
            }
        }
        removes.extend(puts);
        self.edited(removes, self.1.edit_batch(timers)?)
    }
    fn staged(&self, changes: Vec<GroupEdit>) -> Result<Arc<dyn Index>, Error> {
        let member = |(owner, key, id)| Member(owner, key, Vec::new(), id);
        let mut edits = Vec::new();
        for (old, new) in changes {
            if let Some((key, _)) = old
                && !new.as_ref().is_some_and(|(next, _)| next == &key)
            {
                edits.push(Edit::Remove(member(key)));
            }
            if let Some((key, amount)) = new {
                edits.push(Edit::Put(
                    member(key),
                    Leaf(R::leaf(&[Value::Int(amount)])?),
                ));
            }
        }
        self.edited(edits, self.1.clone())
    }
    fn total(&self, (owner, key): &Group) -> Result<Total, Error> {
        let pair = R::SIGNED.ok_or(Error::Schema("not a signed reduction"))?;
        let result = self.0.range_summary(range(*owner, key))?;
        pair(&result.value().0).ok_or(Error::AggregateOverflow)
    }
    fn every_member(
        &self,
        owner: EntityId,
        key: &[u8],
        allow: &mut dyn FnMut(EntityId) -> Result<bool, Error>,
    ) -> Result<bool, Error> {
        let mut allowed = Ok(true);
        self.0.visit_while(range(owner, key), false, |member, _| {
            allowed = allow(member.3);
            matches!(allowed, Ok(true))
        })?;
        allowed
    }
    fn read(&self, owner: EntityId, key: &[u8]) -> Result<Vec<u8>, Error> {
        encode(&self.0.range_summary(range(owner, key))?.value().0)
    }
    fn deadline(
        &self,
        owner: EntityId,
        key: &[u8],
        sample: Option<i64>,
    ) -> Result<Option<i64>, Error> {
        let Some(start) = crate::kernel::first_deadline(sample) else {
            return Ok(None);
        };
        let first = EntityId::new(worth_id::TableId::new(0), 0, 0);
        let mut end = key.to_vec();
        end.push(0);
        let from = ((owner, key.to_vec()), (start, first));
        let to = ((owner, end), (i64::MIN, first));
        let summary = self.1.range_summary(from..to)?;
        let Leaf(Earliest(end)) = summary.value();
        Ok(*end)
    }
}

/// A checkpoint is decoded before its schema is available. Attach the
/// matching typed root once, sharing it across snapshots and clones.
pub(crate) struct ReductionSlot {
    pub(crate) binding: [u8; 32],
    root: Root,
    links: Vec<PageRef>,
    tree: OnceLock<Arc<dyn Index>>,
}
impl ReductionSlot {
    pub(crate) fn binding(
        schema: &Schema,
        position: usize,
        aspect: SchemaAspectId,
        unit: &str,
    ) -> Result<[u8; 32], Error> {
        let hash = schema.index_binding(Derivation::new(Domain::Declarations), aspect)?;
        let mut binding = schema.group_binding(hash, position, aspect, unit)?;
        // Even a group with no current end must reject a pre-deadline
        // checkpoint that never maintained the time-ordered fold.
        if let Some(deadline) = schema.deadlines().get(&schema.aspect(aspect)?.table()) {
            binding = binding
                .framed(b"valid_until")
                .fixed(&deadline.get().to_le_bytes());
        }
        Ok(binding.finish())
    }
    pub(crate) fn new(binding: [u8; 32], root: Root, links: Vec<PageRef>) -> Self {
        Self {
            binding,
            root,
            links,
            tree: OnceLock::new(),
        }
    }
    pub(crate) fn attach(&self, plan: &ReductionPlan, pages: &Pages) -> Result<(), Error> {
        if self.tree.get().is_none() {
            let mut input = Incoming::new(pages, self.links.clone());
            let tree = (plan.open)(self.root.clone(), &mut input)?;
            input.finish()?;
            drop(self.tree.set(tree));
        }
        Ok(())
    }
    pub(crate) fn index(&self) -> Result<&Arc<dyn Index>, Error> {
        self.tree.get().ok_or(Error::Schema("unbound reduction"))
    }
    pub(crate) fn apply(
        &self,
        plan: &ReductionPlan,
        pages: &Pages,
        changes: Rows<'_>,
    ) -> Result<Self, Error> {
        self.attach(plan, pages)?;
        Ok(Self {
            binding: self.binding,
            root: (None, None),
            links: Vec::new(),
            tree: OnceLock::from(self.index()?.apply(plan, changes)?),
        })
    }
    pub(crate) fn wire(&self, out: &mut Outgoing<'_>) -> Result<Root, Error> {
        if let Some(tree) = self.tree.get() {
            return tree.wire(out);
        }
        for &link in &self.links {
            out.link(link);
        }
        Ok(self.root.clone())
    }
}
