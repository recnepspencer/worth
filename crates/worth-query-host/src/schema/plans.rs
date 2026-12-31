//! Operations on an admitted index. The plan itself stays in schema lowering.
use super::{IndexPlan, LoweredIndex, Predicate};
use crate::Error;
use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::{IndexProbe, RankOrder};
use worth_value::{decode_admitted, DecodeBudget};

impl LoweredIndex {
    pub(crate) fn table(self) -> TableId {
        self.table
    }
    pub(crate) fn derived_input(self) -> bool {
        self.derived_input
    }
    pub(crate) fn predicate(
        self,
        name: &'static str,
        probe: &IndexProbe,
    ) -> Result<Predicate, Error> {
        Predicate::new(name, self.plan, probe)
    }
    pub(crate) fn spatial(self) -> Option<(SchemaAspectId, usize, Option<usize>, u8)> {
        let IndexPlan::Spatial {
            aspect,
            field,
            partition,
            axes,
        } = self.plan
        else {
            return None;
        };
        Some((aspect, field, partition.map(|p| p.0), axes))
    }

    /// Unpartitioned probes persist the area alone. Only a partitioned
    /// declaration admits the two-value encoding.
    pub(crate) fn stored_spatial(
        self,
        name: &'static str,
        bytes: &[u8],
    ) -> Result<Predicate, Error> {
        let (_, _, partition, _) = self.spatial().ok_or(Error::Undeclared { name })?;
        let probe = match partition {
            Some(_) => {
                let (key, area) = decode_admitted(bytes, DecodeBudget::STORED)?;
                IndexProbe::OverlapsIn(key, area)
            }
            None => IndexProbe::Overlaps(decode_admitted(bytes, DecodeBudget::STORED)?),
        };
        self.predicate(name, &probe)
    }
    pub(crate) fn leading(self) -> Option<(usize, SchemaAspectId)> {
        let IndexPlan::Ordered {
            leading: Some(first),
            aspect,
            ..
        } = self.plan
        else {
            return None;
        };
        Some((first, aspect))
    }
    pub(crate) fn ordered(self) -> Option<SchemaAspectId> {
        let IndexPlan::Ordered { aspect, .. } = self.plan else {
            return None;
        };
        Some(aspect)
    }
    pub(crate) fn text(self) -> Option<(SchemaAspectId, RankOrder)> {
        let IndexPlan::Text { aspect, rank } = self.plan else {
            return None;
        };
        Some((aspect, rank))
    }
    pub(crate) fn reduction(self) -> Option<(SchemaAspectId, usize, usize)> {
        let IndexPlan::Reduction {
            aspect,
            logical,
            slot,
            ..
        } = self.plan
        else {
            return None;
        };
        Some((aspect, logical, slot))
    }
    pub(crate) fn join_aspect(self) -> Option<SchemaAspectId> {
        self.ordered().or_else(|| self.spatial().map(|p| p.0))
    }
    pub(crate) fn dependency_aspect(self, emitted: bool) -> Option<SchemaAspectId> {
        match self.plan {
            IndexPlan::Postings { .. } if !emitted => None,
            IndexPlan::Text { .. } => None,
            IndexPlan::Postings { aspect, .. }
            | IndexPlan::Ordered { aspect, .. }
            | IndexPlan::Interval { aspect, .. }
            | IndexPlan::Spatial { aspect, .. }
            | IndexPlan::Reduction { aspect, .. } => Some(aspect),
        }
    }
    pub(crate) fn join_fields(self) -> (Option<usize>, Vec<usize>) {
        match self.plan {
            IndexPlan::Spatial {
                field, partition, ..
            } => (
                Some(field),
                partition.map(|(at, _)| at).into_iter().collect(),
            ),
            IndexPlan::Ordered { fields, .. } => {
                (None, fields.iter().map(|&at| usize::from(at)).collect())
            }
            IndexPlan::Reduction { .. }
            | IndexPlan::Interval { .. }
            | IndexPlan::Text { .. }
            | IndexPlan::Postings { .. } => (None, Vec::new()),
        }
    }
    /// Membership needs the box followed by the optional partition key.
    pub(crate) fn membership_columns(self) -> Option<Vec<usize>> {
        let (_, field, partition, _) = self.spatial()?;
        Some(std::iter::once(field).chain(partition).collect())
    }
}
