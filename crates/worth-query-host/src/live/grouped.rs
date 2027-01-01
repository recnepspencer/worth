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
use worth_query_decl::lowering::{FieldRef, FieldType, WorthQuery};
use worth_relational::Reader;

use super::fold::{Bucket, Fold};
use super::page::{advance, Held, State};
use super::{Aggregate, Foldable, Frame, Live, LiveDelivery, LiveStats};
use crate::home::Core;
use crate::Error;
use worth_query_runtime::{admit_page, PageAdmission};

/// How one bucket of a grouped fold changed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GroupDelta<K> {
    /// The bucket of `key` holds rows, whose fold is now `aggregate`.
    Upsert { key: K, aggregate: Aggregate },
    /// The bucket of `key` holds no row any more.
    Remove { key: K },
}

/// A live query folded per value of a key of type `K` ([`Live::grouped`]).
pub struct LiveGroup<P, Q, K> {
    live: Live<P, Q>,
    key: PhantomData<fn() -> K>,
}

impl<P, Q: WorthQuery> Live<P, Q> {
    /// Groups the rows the query admits by the disclosed value of `key` and
    /// folds `field` over each group, watching only the key, `field`, and what
    /// admits a row to the query.
    pub fn grouped<K: FieldType + Ord, T: Foldable, const KI: u16, const FI: u16>(
        self,
        key: FieldRef<Q::From, K, KI>,
        field: FieldRef<Q::From, T, FI>,
    ) -> LiveGroup<P, Q, K> {
        const {
            assert!(
                !K::IDENTITY.evolves(),
                "grouped buckets rows by their key's stored bytes, and a key holding an evolving type keeps earlier layouts as written; group by a field that does not evolve"
            )
        };
        let fold = Fold::grouped(key.index(), field.index());
        LiveGroup {
            live: self.refold(false, fold),
            key: PhantomData,
        }
    }
}

impl<P, Q: WorthQuery, K: FieldType + Ord> LiveGroup<P, Q, K> {
    /// The frame since the last poll, as [`Live::poll`] paces it: a
    /// `Delta` names each bucket whose fold changed, in key order, and
    /// `Quiet` means no bucket's did.
    pub fn poll(&mut self) -> Result<Frame<BTreeMap<K, Aggregate>, Vec<GroupDelta<K>>>, Error> {
        self.live.evaluate(evaluate_groups::<P, Q, K>)
    }

    /// The buckets delivered through the last poll, in typed key order.
    pub fn admitted_groups(&self) -> Result<BTreeMap<K, Aggregate>, Error> {
        let Some(Held::Groups(groups)) = &self.live.held else {
            return Ok(BTreeMap::new());
        };
        groups
            .iter()
            .filter_map(|(bucket, aggregate)| {
                Some(typed::<K>(bucket)?.map(|key| (key, *aggregate)))
            })
            .collect()
    }

    pub fn next_wake(&self) -> Option<worth_signal::Tick> {
        self.live.next_wake()
    }

    /// Underlying live query handle for dirty callbacks and posture bounds.
    pub fn live(&self) -> &Live<P, Q> {
        &self.live
    }

    pub fn delivery(&self) -> Result<LiveDelivery, Error> {
        self.live.delivery()
    }

    pub fn close(&mut self) {
        self.live.close();
    }

    pub(crate) fn stats_inner(&self) -> LiveStats {
        self.live.stats_inner()
    }

    pub(crate) fn id_inner(&self) -> worth_query_runtime::LiveId {
        self.live.id_inner()
    }
}

/// The buckets `Q` admits at the branch's head as the reader observes it;
/// the frame, unless no bucket's fold changed since the last frame, or the
/// reader's posture moved while it ran: then it is discarded and a retry
/// follows. An incremental evaluation compares only the buckets it
/// touched, a rebuild every one.
fn evaluate_groups<P, Q: WorthQuery, K: FieldType + Ord>(
    audience: &(Arc<Core>, BranchId, Reader),
    state: &mut State<'_>,
) -> Result<Option<Frame<BTreeMap<K, Aggregate>, Vec<GroupDelta<K>>>>, Error> {
    let (snapshot, posture, ()) = advance::<P, Q, _>(audience, state, |_, _, _| Ok(()))?;
    let held = snapshot.pinned()?.holds(posture)?;
    let rebuilt = state.admitted.touched.rebuilt;
    let Some(fold) = state.admitted.fold() else {
        return Err(Error::unsupported("live", "a grouped view folds a field"));
    };
    let last = match &*state.held {
        Some(Held::Groups(last)) => Some(last),
        Some(Held::Page { .. }) | None => None,
    };
    let changes: Vec<(Bucket, Option<Aggregate>)> = match last {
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
            // Decode the entire frame before advancing the reader's baseline.
            // A refused key leaves the previous groups intact for the retry.
            if let Some(Held::Groups(groups)) = state.held {
                let delta = changes
                    .iter()
                    .filter_map(|(bucket, now)| {
                        Some(typed::<K>(bucket)?.map(|key| match now {
                            Some(aggregate) => GroupDelta::Upsert {
                                key,
                                aggregate: *aggregate,
                            },
                            None => GroupDelta::Remove { key },
                        }))
                    })
                    .collect::<Result<_, Error>>()?;
                for (bucket, now) in &changes {
                    if let Some(value) = now {
                        groups.insert(bucket.clone(), *value);
                    } else {
                        groups.remove(bucket);
                    }
                }
                Ok(Some(Frame::Delta(by_key(delta))))
            } else {
                let groups = fold
                    .groups()
                    .filter_map(|(bucket, aggregate)| {
                        Some(typed::<K>(bucket)?.map(|key| (key, aggregate)))
                    })
                    .collect::<Result<_, Error>>()?;
                *state.held = Some(Held::Groups(
                    fold.groups()
                        .map(|(bucket, value)| (bucket.clone(), value))
                        .collect(),
                ));
                Ok(Some(Frame::Reset(groups)))
            }
        }
        PageAdmission::Suppress => Ok(Some(Frame::Quiet)),
        PageAdmission::Reevaluate => Ok(None),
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
