//! Index-shaped probes inside a derived producer: boxes meeting a query,
//! intervals stabbed by a point, and rows carrying a key, within one
//! cluster. Each records one tracked dependency on the whole cluster's
//! count and newest stamp — recorded when nothing matches and when every
//! candidate is filtered out, just as when something does — so inserting a
//! matching row re-evaluates the producer, and a write to any other cluster
//! never does. The probe applies the same predicates the head's indexes
//! answer by, over the rows the producer is entitled to read whole.

use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::Aabb;
use worth_value::Value;

use crate::indexes::{aabb_of, ordered_bytes};
use crate::schema::{DerivedReads, Unproduced};

impl DerivedReads<'_, '_> {
    fn matching(
        &mut self,
        cluster: u64,
        aspect: SchemaAspectId,
        matches: impl Fn(&[Value]) -> bool,
    ) -> Result<Vec<EntityId>, Unproduced> {
        let mut found = Vec::new();
        self.scan_cluster(cluster, aspect, |entity, fields| {
            if matches(fields) {
                found.push(entity);
            }
        })?;
        Ok(found)
    }

    /// Entities of `cluster` whose spatial `aspect` box meets `query`, in
    /// entity order.
    pub fn spatial_in(
        &mut self,
        cluster: u64,
        aspect: SchemaAspectId,
        query: &Aabb,
    ) -> Result<Vec<EntityId>, Unproduced> {
        self.matching(cluster, aspect, |fields| {
            aabb_of(fields).is_ok_and(|found| found.intersects(query))
        })
    }

    /// Entities of `cluster` whose interval from field `low` to field
    /// `high` of `aspect` contains `point`, in entity order.
    pub fn stab_in(
        &mut self,
        cluster: u64,
        aspect: SchemaAspectId,
        bounds: (usize, usize),
        point: &Value,
    ) -> Result<Vec<EntityId>, Unproduced> {
        let Some(point) = ordered_bytes(point) else {
            return Ok(Vec::new());
        };
        self.matching(cluster, aspect, |fields| {
            let bound = |at: usize| fields.get(at).and_then(ordered_bytes);
            match (bound(bounds.0), bound(bounds.1)) {
                (Some(low), Some(high)) => {
                    low.first() == high.first() && low <= point && point <= high
                }
                _ => false,
            }
        })
    }

    /// Entities of `cluster` whose `aspect` carries `key` in any field, in
    /// entity order.
    pub fn postings_in(
        &mut self,
        cluster: u64,
        aspect: SchemaAspectId,
        key: &Value,
    ) -> Result<Vec<EntityId>, Unproduced> {
        let Some(key) = ordered_bytes(key) else {
            return Ok(Vec::new());
        };
        self.matching(cluster, aspect, |fields| {
            fields
                .iter()
                .filter_map(ordered_bytes)
                .any(|found| found == key)
        })
    }
}
