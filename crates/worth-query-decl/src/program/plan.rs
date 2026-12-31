//! How a query's rows are found. Assembly resolves, once per query, which
//! fields its parameters and the constant conjuncts of its filter bound, and
//! which ordered and spatial indexes could answer those bounds or its order.
//! Each call binds its parameters and gets one ranked choice: a page reads
//! through it and a live query is routed by it, so the two never disagree.
//!
//! A bound is necessary for a row to be admitted, never sufficient: the
//! conditions and the filter still decide every disclosed row. Only open
//! fields bound anything, so a choice tells nothing of a withheld value.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use worth_authz::{FieldPolicy, SortDirection};
use worth_value::Value;

use super::access::{IndexListing, ListedOrder, Narrowing, QueryAccess, QueryBound, QuerySource};
use super::bounds::{on_field, FieldRanges, Ranges};
use crate::filter::ExpressionFilter;
use crate::{
    decl::EntityDecl, decl::IndexDecl, decl::IndexKind, decl::ParamOp, decl::QueryDecl,
    decl::QueryParam, row::FieldDecl, Error,
};
use worth_authz::Comparison;

/// One ordered tree: the leading field of an index alone, or its whole key.
#[derive(Clone, Debug)]
struct Tree {
    index: &'static str,
    keys: Vec<usize>,
    whole: bool,
}

/// How a query's rows can be found, resolved when the program assembles.
#[derive(Clone, Debug)]
pub struct QueryAccessPlan {
    params: Vec<(usize, ParamOp)>,
    constants: Vec<(usize, Comparison, Value)>,
    order: Vec<(usize, SortDirection)>,
    /// The fields that may bound rows: open, and stored as one value.
    bounding: Vec<bool>,
    /// The fields every row holds.
    held: Vec<bool>,
    trees: Vec<Tree>,
    spatial: Vec<(&'static str, usize, Option<usize>)>,
}

impl QueryAccessPlan {
    pub(super) fn new(
        query: &QueryDecl,
        entity: &EntityDecl,
        filter: Option<&ExpressionFilter>,
        indexes: &[IndexDecl],
    ) -> Self {
        let fields = entity.field_decls();
        let bounding: Vec<_> = fields.iter().map(bounds_rows).collect();
        let open = |key: u16| bounding.get(usize::from(key)) == Some(&true);
        let mut trees = Vec::new();
        let mut spatial = Vec::new();
        for index in indexes.iter().filter(|index| index.on() == entity.name()) {
            match index.kind() {
                IndexKind::Ordered { fields: keys } => {
                    let Some(first) = index.open_leading_key(fields) else {
                        continue;
                    };
                    let mut tree = |keys, whole| {
                        trees.push(Tree {
                            index: index.name(),
                            keys,
                            whole,
                        })
                    };
                    tree(vec![first], false);
                    if keys.len() > 1 {
                        tree(keys.iter().map(|&key| usize::from(key)).collect(), true);
                    }
                }
                // Like an ordered tree, it answers only from open fields: a
                // probe of a withheld one reads every row.
                IndexKind::Spatial { field, partition } => {
                    if open(field) && partition.is_none_or(open) {
                        spatial.push((index.name(), usize::from(field), partition.map(usize::from)))
                    }
                }
                IndexKind::Interval { .. }
                | IndexKind::Bm25 { .. }
                | IndexKind::Each { .. }
                | IndexKind::Postings { .. } => {}
            }
        }
        Self {
            params: (query.param_decls().iter())
                .map(|param| (param.field().index(), param.op()))
                .collect(),
            constants: filter.map_or(Vec::new(), |filter| filter.bounds().to_vec()),
            order: (query.order_decls().iter())
                .map(|key| (key.field().index(), key.direction()))
                .collect(),
            bounding,
            held: (fields.iter())
                .map(|field| !field.shape().is_optional())
                .collect(),
            trees,
            spatial,
        }
    }

    /// The one choice for a call with `params`, in declaration order. An
    /// omitted parameter bounds nothing.
    pub fn bind(&self, params: &[QueryParam]) -> QueryAccess {
        let mut keyed: BTreeMap<usize, Vec<(Comparison, QueryParam)>> = BTreeMap::new();
        let mut windows = Vec::new();
        for (&(field, op), value) in self.params.iter().zip(params) {
            match (op, value) {
                (_, QueryParam::Scalar(None)) => {}
                (ParamOp::Compare(op), value) => {
                    keyed.entry(field).or_default().push((op, value.clone()));
                }
                (ParamOp::Member, value) => {
                    let member = (Comparison::Eq, value.clone());
                    keyed.entry(field).or_default().push(member);
                }
                (ParamOp::Overlaps { partition }, QueryParam::Scalar(Some(window))) => {
                    windows.push((field, partition.map(usize::from), window));
                }
                (ParamOp::Overlaps { .. }, QueryParam::In(_)) => {}
            }
        }
        for (field, op, value) in &self.constants {
            let value = QueryParam::Scalar(Some(value.clone()));
            keyed.entry(*field).or_default().push((*op, value));
        }
        let bound: FieldRanges = (keyed.into_iter())
            .filter(|(field, _)| self.bounding.get(*field) == Some(&true))
            .filter_map(|(field, bounds)| Some((field, on_field(&bounds)?)))
            .collect();

        let mut route: Option<(Narrowing, QueryBound)> = None;
        let mut rank = |narrowing, found: QueryBound| {
            if route.as_ref().is_none_or(|(held, _)| narrowing < *held) {
                route = Some((narrowing, found));
            }
        };
        let mut source = None;
        for (field, partition, window) in windows {
            let fixed = partition.and_then(|key| bound.get(&key)?.point().cloned());
            let narrowing = match fixed {
                Some(_) => Narrowing::Partitioned,
                None => Narrowing::Box,
            };
            // A partitioned index answers only within one partition.
            if partition.is_none() || fixed.is_some() {
                let index =
                    (self.spatial.iter()).find(|(_, on, key)| *on == field && *key == partition);
                if let Some(&(index, ..)) = index
                    && source.as_ref().is_none_or(|(held, _)| narrowing < *held)
                {
                    let (partition, window) = (fixed.clone(), window.clone());
                    source = Some((
                        narrowing,
                        QuerySource::Spatial {
                            index,
                            partition,
                            window,
                        },
                    ));
                }
            }
            if self.bounding.get(field) == Some(&true) {
                rank(
                    narrowing,
                    QueryBound::Area {
                        field,
                        partition: partition.map(|key| (key, fixed)),
                        window: window.clone(),
                    },
                );
            }
        }
        for (&field, ranges) in &bound {
            // No alternative routes nowhere; another bound may still route.
            if !ranges.ranges.is_empty() {
                let ranges = ranges.clone();
                rank(
                    ranges.narrowing,
                    QueryBound::Keys {
                        field,
                        ranges: ranges.ranges,
                    },
                );
            }
        }
        let listed = (self.trees.iter())
            .filter_map(|tree| self.listing(tree, &bound))
            .min_by_key(|(rank, _)| *rank);
        if let Some((rank, listing)) = listed
            && source.as_ref().is_none_or(|(held, _)| rank.0 < *held)
        {
            let index = listing.index;
            source = Some((rank.0, QuerySource::Ordered { index, listing }));
        }
        let (narrows, source) = match source {
            Some((narrowing, source)) => (narrowing != Narrowing::Listed, source),
            None => (false, QuerySource::Scan),
        };
        QueryAccess {
            route: route.map(|(_, route)| route),
            source,
            narrows,
        }
    }

    /// What `tree` answers of the bounds and the order, with its rank among
    /// trees, best least: how far it narrows, the longest fixed prefix, a
    /// bounded next key, the most of the order, then the shortest key.
    fn listing(&self, tree: &Tree, bound: &FieldRanges) -> Option<(Rank, IndexListing)> {
        // A row without one of the key fields has no entry. It may be
        // missed only when a bound on that field refuses it anyway.
        let covers = |key: &usize| {
            self.bounding.get(*key) == Some(&true)
                && (bound.contains_key(key) || self.held.get(*key) == Some(&true))
        };
        if !tree.keys.iter().all(covers) {
            return None;
        }
        let prefix: Vec<Value> = (tree.keys.iter())
            .map_while(|key| bound.get(key)?.point().cloned())
            .collect();
        let rest = tree.keys.get(prefix.len()..).unwrap_or_default();
        let next: Option<&Ranges> = rest.first().and_then(|key| bound.get(key));
        let order = self.listed_order(rest, bound);
        let narrowing = match (prefix.is_empty(), next) {
            (false, _) => Narrowing::Points,
            (true, Some(next)) => next.narrowing,
            (true, None) if order.is_some() => Narrowing::Listed,
            (true, None) => return None,
        };
        let served = order
            .as_ref()
            .map_or(0, |order| 1 + order.keys.len() + usize::from(order.exact));
        let rank = (
            narrowing,
            Reverse((prefix.len(), next.is_some(), served)),
            tree.keys.len(),
        );
        let listing = IndexListing {
            index: tree.index,
            whole: tree.whole,
            ranges: next.map(|next| next.ranges.clone()),
            prefix,
            order,
        };
        Some((rank, listing))
    }

    /// The part of the query's order that entries sharing a prefix are
    /// listed in, when `rest` are their other key fields. A sort key fixed
    /// to one value orders nothing.
    fn listed_order(&self, rest: &[usize], bound: &FieldRanges) -> Option<ListedOrder> {
        let fixed = |field: &usize| bound.get(field).is_some_and(|b| b.point().is_some());
        let sorted: Vec<_> = (self.order.iter().enumerate())
            .filter(|(_, (field, _))| !fixed(field))
            .collect();
        let direction = sorted
            .first()
            .map_or(SortDirection::Ascending, |key| key.1 .1);
        let keys: Vec<usize> = (sorted.iter().zip(rest))
            .take_while(|((_, key), field)| **key == (**field, direction))
            .map(|((at, _), _)| *at)
            .collect();
        let exact = keys.len() == sorted.len() && keys.len() == rest.len();
        (exact || !keys.is_empty()).then_some(ListedOrder {
            direction,
            keys,
            exact,
        })
    }

    /// Whether every call, whatever it leaves out, reads through an index
    /// that narrows it. An optional field's parameter may be omitted; a
    /// constant of the filter never is.
    pub(super) fn always_narrows(&self) -> bool {
        self.trees.iter().any(|tree| {
            tree.keys.first().is_some_and(|key| {
                let constant = self.constants.iter().any(|(field, ..)| field == key);
                let param = self.held.get(*key) == Some(&true)
                    && self.params.iter().any(|(field, op)| {
                        let bounds = match op {
                            ParamOp::Compare(op) => *op != Comparison::Ne,
                            ParamOp::Member => true,
                            ParamOp::Overlaps { .. } => false,
                        };
                        field == key && bounds
                    });
                constant || param
            })
        }) || self.spatial.iter().any(|(_, field, partition)| {
            let held = |field: &usize| self.held.get(*field) == Some(&true);
            let declared = |field: usize, op: ParamOp| self.params.contains(&(field, op));
            let key = partition.and_then(|key| u16::try_from(key).ok());
            held(field)
                && declared(*field, ParamOp::Overlaps { partition: key })
                // The index answers within one partition, so every call must
                // leave exactly one: a membership may name several.
                && partition.is_none_or(|key| {
                    let fixed = |(field, op, value): &(usize, Comparison, Value)| {
                        *field == key && *op == Comparison::Eq && value.kind().is_ordered()
                    };
                    self.constants.iter().any(fixed)
                        || held(&key) && declared(key, ParamOp::Compare(Comparison::Eq))
                })
        })
    }
}

/// Collect alternatives against the same declared indexes for every query.
/// A query label can break a tie between identical requests, but must never
/// decide which physical keys are installed.
pub(super) fn install_unique_probes(
    indexes: &mut Vec<IndexDecl>,
    queries: &[(&QueryDecl, &EntityDecl, Option<ExpressionFilter>)],
) -> Result<(), Error> {
    let mut requests = BTreeMap::new();
    for (query, entity, filter) in queries {
        let narrows = |indexes: &[IndexDecl]| {
            QueryAccessPlan::new(query, entity, filter.as_ref(), indexes).always_narrows()
        };
        if !query.requires_index() || narrows(indexes) {
            continue;
        }
        let mut keys = Vec::new();
        for unique in entity.unique_decls() {
            let probe = IndexDecl::unique_probe(query.name(), entity.name(), unique.fields);
            if narrows(&[probe]) && probe.validate(entity).is_ok() {
                keys.push(unique.fields);
            }
        }
        keys.sort_unstable();
        let request = (keys.len(), entity.name(), keys);
        let label = requests.entry(request).or_insert(query.name());
        *label = (*label).min(query.name());
    }

    // Satisfy the most constrained requests first. For equal counts the
    // entity and ordered list of candidate keys determine reuse.
    let mut selected = BTreeSet::new();
    for ((_, on, keys), query) in requests {
        let Some(&first) = keys.first() else {
            return Err(Error::QueryRequiresIndex { query });
        };
        if !keys.iter().any(|&key| selected.contains(&(on, key))) {
            selected.insert((on, first));
            indexes.push(IndexDecl::unique_probe(query, on, first));
        }
    }
    Ok(())
}

type Rank = (Narrowing, Reverse<(usize, bool, usize)>, usize);

/// Whether the values of `field` may bound rows. An additive set stores one
/// value per member, none of which is the set a query compares, and an
/// evolving type keeps several encodings of one value.
fn bounds_rows(field: &FieldDecl) -> bool {
    field.shape().policy() == FieldPolicy::Open
        && field.members().is_none()
        && !field.identity().evolves()
}
