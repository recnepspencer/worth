//! A grouped live view: a declared query's admitted rows folded per
//! disclosed value of a key field ([`Live::group_by`]). An evaluation moves
//! each changed row out of its old bucket and into its new one, so `k`
//! changed rows touch at most `2k` buckets and a row whose bucket and value
//! are as they were touches none; a frame tells only the buckets whose
//! fold changed, and a bucket left with no row is removed. A row whose key
//! is withheld from the principal joins no bucket, exactly as one with no
//! key, so the two are told alike. It shows no row, so it reads and
//! watches only the fields admitting a row, the key and the folded field:
//! never one the query only selects or orders by.

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::Arc;

use worth_id::BranchId;
use worth_query_decl::{FieldRef, FieldType, WorthQuery};
use worth_relational::Reader;

use super::fold::{Bucket, FoldTree};
use super::page::{advance, Held, State};
use super::{Aggregate, Foldable, Frame, Live};
use crate::home::Core;
use crate::kernel::{admit_page, PageAdmission};
use crate::Error;

/// A live query folded per value of a key of type `K`
/// ([`Live::group_by`]).
pub struct Grouped<K>(PhantomData<fn() -> K>);

/// How one bucket of a grouped fold changed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GroupDelta<K> {
    /// The bucket of `key` holds rows, whose fold is now `aggregate`.
    Upsert { key: K, aggregate: Aggregate },
    /// The bucket of `key` holds no row any more.
    Remove { key: K },
}

/// The frames a grouped live query delivers: every bucket holding a row,
/// by key, or the buckets that changed.
pub type GroupFrame<K> = Frame<BTreeMap<K, Aggregate>, Vec<GroupDelta<K>>>;

/// A grouped frame before its buckets' keys are read as their type.
type Untyped = Frame<Vec<(Bucket, Aggregate)>, Vec<(Bucket, Option<Aggregate>)>>;

/// A live query grouped by a key, waiting for the field it folds.
pub struct GroupBy<P, Q: WorthQuery, K> {
    live: Live<P, Q>,
    key: usize,
    typed: PhantomData<fn() -> K>,
}

impl<P, Q: WorthQuery> Live<P, Q> {
    /// Groups the rows the query admits by the disclosed value of `key`, a
    /// field of the query's own entity; [`GroupBy::fold`] names what each
    /// group folds.
    pub fn group_by<K: FieldType + Ord, const I: u16>(
        self,
        key: FieldRef<Q::From, K, I>,
    ) -> GroupBy<P, Q, K> {
        GroupBy {
            live: self,
            key: key.index(),
            typed: PhantomData,
        }
    }
}

impl<P, Q: WorthQuery, K: FieldType + Ord> GroupBy<P, Q, K> {
    /// Folds `field`, an integer or a counter, over each group's rows, and
    /// from now on watches only the key, `field` and what admits a row to
    /// the query; the next poll delivers a `Reset` with every group.
    pub fn fold<T: Foldable, const I: u16>(
        self,
        field: FieldRef<Q::From, T, I>,
    ) -> Live<P, Q, Grouped<K>> {
        let fold = FoldTree::grouped(self.key, field.index());
        self.live.refold(false, fold)
    }
}

impl<P, Q: WorthQuery, K: FieldType + Ord> Live<P, Q, Grouped<K>> {
    /// The frame since the last poll, as [`Live::poll`] paces it: a
    /// `Delta` names each bucket whose fold changed, in key order, and
    /// `Quiet` means no bucket's did.
    pub fn poll(&mut self) -> Result<GroupFrame<K>, Error> {
        Ok(match self.drive(evaluate_groups::<P, Q>)? {
            Frame::Reset(groups) => Frame::Reset(
                (groups.iter())
                    .filter_map(|(bucket, aggregate)| {
                        Some(typed::<K>(bucket)?.map(|key| (key, *aggregate)))
                    })
                    .collect::<Result<_, Error>>()?,
            ),
            Frame::Delta(changes) => Frame::Delta(by_key(
                (changes.iter())
                    .filter_map(|(bucket, now)| {
                        Some(typed::<K>(bucket)?.map(|key| match now {
                            Some(aggregate) => GroupDelta::Upsert {
                                key,
                                aggregate: *aggregate,
                            },
                            None => GroupDelta::Remove { key },
                        }))
                    })
                    .collect::<Result<_, Error>>()?,
            )),
            Frame::Pending { until } => Frame::Pending { until },
            Frame::Quiet => Frame::Quiet,
        })
    }
}

/// The buckets `Q` admits at the branch's head as the reader observes it;
/// the frame, unless no bucket's fold changed since the last frame, or the
/// reader's posture moved while it ran: then it is discarded and a retry
/// is owed. An incremental evaluation compares only the buckets it
/// touched, a rebuild every one; superseding a frame the consumer has not
/// been handed, it resets.
fn evaluate_groups<P, Q: WorthQuery>(
    audience: &(Arc<Core>, BranchId, Reader),
    state: &mut State<'_>,
    superseding: bool,
) -> Result<Option<Untyped>, Error> {
    let (snapshot, posture, ()) = advance::<P, Q, _>(audience, state, |_, _, _| Ok(()))?;
    // The fold now stands at the head, so an evaluation refused before its
    // buckets are compared leaves them to be rebuilt and compared in full.
    let held = match snapshot.pinned().posture() {
        Ok(now) => now == posture,
        Err(refused) => {
            state.admitted.invalidate();
            return Err(refused);
        }
    };
    let rebuilt = state.admitted.touched().rebuilt;
    let Some(fold) = state.admitted.fold() else {
        return Err(Error::unsupported("live", "a grouped view folds a field"));
    };
    let last = match state.held.take() {
        Some(Held::Groups(last)) => Some(last),
        Some(Held::Page { .. }) | None => None,
    };
    let changes: Vec<(Bucket, Option<Aggregate>)> = match &last {
        None => Vec::new(),
        Some(last) => {
            let compared: Vec<&Bucket> = match rebuilt {
                true => last.keys().chain(fold.groups().map(|(b, _)| b)).collect(),
                false => fold.touched().iter().collect(),
            };
            let mut changes: BTreeMap<Bucket, Option<Aggregate>> = BTreeMap::new();
            for bucket in compared {
                let now = fold.aggregate(bucket);
                if last.get(bucket).copied() != now {
                    changes.insert(bucket.clone(), now);
                }
            }
            changes.into_iter().collect()
        }
    };
    let repeats = last.is_some() && changes.is_empty();
    match admit_page(held, repeats) {
        PageAdmission::Deliver => {
            let groups: BTreeMap<Bucket, Aggregate> = (fold.groups())
                .map(|(bucket, aggregate)| (bucket.clone(), aggregate))
                .collect();
            let frame = match last.filter(|_| !superseding) {
                Some(_) => Frame::Delta(changes),
                None => Frame::Reset(
                    (groups.iter())
                        .map(|(bucket, aggregate)| (bucket.clone(), *aggregate))
                        .collect(),
                ),
            };
            *state.held = Some(Held::Groups(groups));
            Ok(Some(frame))
        }
        PageAdmission::Suppress => {
            *state.held = last.map(Held::Groups);
            Ok(None)
        }
        PageAdmission::Reevaluate => {
            *state.held = last.map(Held::Groups);
            state.admitted.invalidate();
            *state.retry = true;
            Ok(None)
        }
    }
}

/// The key of `bucket` read as `K`; every bucket of a grouped fold has one.
fn typed<K: FieldType>(bucket: &Bucket) -> Option<Result<K, Error>> {
    (bucket.key()).map(|value| K::from_value(value).map_err(Error::from))
}

/// `changes` in key order.
fn by_key<K: Ord>(mut changes: Vec<GroupDelta<K>>) -> Vec<GroupDelta<K>> {
    changes.sort_by(|a, b| a.key().cmp(b.key()));
    changes
}

impl<K> GroupDelta<K> {
    /// The key of the bucket that changed.
    pub fn key(&self) -> &K {
        match self {
            Self::Upsert { key, .. } | Self::Remove { key } => key,
        }
    }
}
