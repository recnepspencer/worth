//! A pruned subtree may hold many readers. Only when an operator requests
//! attribution, visit the matching partition separately to count disjoint
//! spatial subscriptions. A diagnostic page fault cannot affect settlement.
use super::{Cover, DerivedState, Image, Key, Posting, Schema, Target, Watch};
use worth_id::EntityId;
use worth_ptree::{NodeStore, PTree};

impl DerivedState {
    /// Only a commit phase can request attribution. Admission, honesty
    /// checks and proposal validation use the pure predicate lookup.
    pub(in crate::derived) fn record_skips(
        &self,
        schema: &Schema,
        rows: (&super::RowSpace, &super::RowSpace),
        changes: &[&super::RowChange],
    ) {
        if !schema.tracing_settlement() {
            return;
        }
        let result = super::changed_postings(schema, rows, changes, |_, id, old, new| {
            disjoint(self, schema, id, old.as_ref(), new.as_ref());
            Ok(())
        });
        if result.is_err() {
            schema.stats_unavailable();
        }
    }
}

fn disjoint(
    state: &DerivedState,
    schema: &Schema,
    id: EntityId,
    old: Option<&Posting>,
    new: Option<&Posting>,
) {
    // Already reached targets are not skips. The live graph owns every
    // admitted watch, the checkpoint only those still outside the subset.
    let clean = |t: &Target| !state.changed_targets.contains(t);
    visit(&state.subscriptions.reverse, schema, id, [old, new], clean);
    if let Some(cold) = &state.subset {
        visit(&cold.index.watches, schema, id, [old, new], |t| {
            clean(t) && !cold.loaded.contains_key(t)
        });
    }
}

fn visit<N: NodeStore<Key, Watch, Cover>>(
    reverse: &PTree<Key, Watch, Cover, N>,
    schema: &Schema,
    id: EntityId,
    posts: [Option<&Posting>; 2],
    eligible: impl Fn(&Target) -> bool,
) {
    let spatial = || {
        posts
            .into_iter()
            .flatten()
            .filter(|p| matches!(p.image, Image::Box(_)))
    };
    if spatial().next().is_none() {
        return;
    }
    let result = reverse.visit(
        ..,
        |cover| {
            cover.0.as_ref().is_some_and(|c| {
                c.area.is_some()
                    && spatial().any(|p| {
                        c.first <= p.partition && p.partition <= c.last && p.rank <= c.limit
                    })
            })
        },
        |key, w| {
            if eligible(&key.2 .1) && spatial().any(|p| {
                p.in_scope(w)
                    && matches!(&w.extent, super::Extent::Box(_, _, key) if key == &p.spatial_key)
            }) && !spatial().any(|p| p.matches(w, id))
            {
                schema.count(key.2 .1, |s| s.footprint_skips += 1);
            }
        },
    );
    if result.is_err() {
        schema.stats_unavailable();
    }
}
