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

pub(crate) type Group = (EntityId, i64);
pub(crate) type Contribution = ((EntityId, i64, EntityId), i64);
pub(crate) type GroupEdit = (Option<Contribution>, Option<Contribution>);
pub(crate) type Total = (u64, i128);
type Root = TreeWire<Vec<u8>>;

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
            signed: R::SIGNED.is_some(),
            fingerprint: R::Summary::FINGERPRINT.wire_tag(),
            open: Tree::<R>::open,
        }
    }
    pub(crate) fn prefix(&self) -> usize {
        1usize.saturating_add(self.keys).saturating_add(self.order)
    }
    pub(crate) fn signed_sources(&self) -> Result<[SchemaAspectId; 3], Error> {
        match self.sources.as_slice() {
            &[a, b, c]
                if self.signed
                    && self.keys == 1
                    && self.order == 0
                    && a != b
                    && a != c
                    && b != c =>
            {
                Ok([a, b, c])
            }
            _ => Err(Error::Schema("expected a signed bucket reduction")),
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
struct Tree<R: ReductionSource>(Members<R::Summary>);

pub(crate) type Rows<'a> =
    std::collections::BTreeMap<EntityId, (Option<&'a [Value]>, Option<&'a [Value]>)>;
pub(crate) trait Index: Send + Sync {
    fn wire(&self, out: &mut Outgoing<'_>) -> Result<Root, Error>;
    fn apply(&self, plan: &ReductionPlan, changes: Rows<'_>) -> Result<Arc<dyn Index>, Error>;
    fn staged(&self, changes: Vec<GroupEdit>) -> Result<Arc<dyn Index>, Error>;
    fn total(&self, group: Group) -> Result<Total, Error>;
    fn read(
        &self,
        owner: EntityId,
        key: &[u8],
        members: Option<&mut Vec<EntityId>>,
    ) -> Result<Vec<u8>, Error>;
}

impl<R: ReductionSource> Tree<R> {
    fn open(root: Root, input: &mut Incoming<'_>) -> Result<Arc<dyn Index>, Error> {
        Ok(Arc::new(Self(take_tree(root, input)?)))
    }
    fn edited(&self, edits: Vec<Edit<Member, Leaf<R::Summary>>>) -> Result<Arc<dyn Index>, Error> {
        let tree = self.0.edit_batch(edits)?;
        if !tree.is_empty() {
            tree.summary().validate_length(tree.len())?;
        }
        Ok(Arc::new(Self(tree)))
    }
}

impl<R: ReductionSource> Index for Tree<R> {
    fn wire(&self, out: &mut Outgoing<'_>) -> Result<Root, Error> {
        put_tree(&self.0, out)
    }
    fn apply(&self, plan: &ReductionPlan, changes: Rows<'_>) -> Result<Arc<dyn Index>, Error> {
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
            let old = before.map(member).transpose()?;
            let new = after.map(member).transpose()?;
            if old != new
                && let Some(key) = old
            {
                removes.push(Edit::Remove(key));
            }
            if let (Some(key), Some(fields)) = (new, after) {
                let values = fields
                    .get(plan.prefix()..)
                    .ok_or(Error::Corrupt("reduction leaf"))?;
                let summary = R::leaf(values)?;
                encode(&summary)?;
                puts.push(Edit::Put(key, Leaf(summary)));
            }
        }
        removes.extend(puts);
        self.edited(removes)
    }
    fn staged(&self, changes: Vec<GroupEdit>) -> Result<Arc<dyn Index>, Error> {
        let member = |(owner, bucket, id)| {
            Ok::<_, Error>(Member(
                owner,
                key_bytes(&[Value::Int(bucket)])?,
                Vec::new(),
                id,
            ))
        };
        let mut edits = Vec::new();
        for (old, new) in changes {
            if let Some((key, _)) = old
                && !new.is_some_and(|(next, _)| next == key)
            {
                edits.push(Edit::Remove(member(key)?));
            }
            if let Some((key, amount)) = new {
                edits.push(Edit::Put(
                    member(key)?,
                    Leaf(R::leaf(&[Value::Int(amount)])?),
                ));
            }
        }
        self.edited(edits)
    }
    fn total(&self, (owner, bucket): Group) -> Result<Total, Error> {
        let pair = R::SIGNED.ok_or(Error::Schema("not a signed reduction"))?;
        let result = self
            .0
            .range_summary(range(owner, &key_bytes(&[Value::Int(bucket)])?))?;
        pair(&result.value().0).ok_or(Error::AggregateOverflow)
    }
    fn read(
        &self,
        owner: EntityId,
        key: &[u8],
        members: Option<&mut Vec<EntityId>>,
    ) -> Result<Vec<u8>, Error> {
        if let Some(ids) = members {
            self.0
                .visit(range(owner, key), |_| true, |k, _| ids.push(k.3))?;
        }
        encode(&self.0.range_summary(range(owner, key))?.value().0)
    }
}

/// A checkpoint is decoded before its schema is available. Attach the
/// matching typed root once, sharing it across snapshots and clones.
pub(crate) struct ReductionSlot {
    pub(crate) binding: [u8; 32],
    root: Root,
    link: Option<PageRef>,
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
        Ok(schema.group_binding(hash, position, aspect, unit)?.finish())
    }
    pub(crate) fn new(binding: [u8; 32], root: Root, link: Option<PageRef>) -> Self {
        Self {
            binding,
            root,
            link,
            tree: OnceLock::new(),
        }
    }
    pub(crate) fn attach(&self, plan: &ReductionPlan, pages: &Pages) -> Result<(), Error> {
        if self.tree.get().is_none() {
            let mut input = Incoming::new(pages, self.link.into_iter().collect());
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
            root: None,
            link: None,
            tree: OnceLock::from(self.index()?.apply(plan, changes)?),
        })
    }
    pub(crate) fn wire(&self, out: &mut Outgoing<'_>) -> Result<Root, Error> {
        if let Some(tree) = self.tree.get() {
            return tree.wire(out);
        }
        if let Some(link) = self.link {
            out.link(link);
        }
        Ok(self.root.clone())
    }
}
