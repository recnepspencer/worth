//! How a lineage record both branches changed merges. The verified
//! worth-merge naming rule decides whether to reconcile the fields.
//! Different structural changes conflict. Two branches that each
//! birthed one identity on different holders collide on the occurrence,
//! which no precedence can settle.

use worth_merge::{decide_naming, NamingVerdict};

use super::record::Record;
use crate::rows::StoredCell;
use crate::Error;

/// Which side of a twice-changed lineage record a merge keeps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum NameResolution {
    Target,
    Source,
    Conflict,
    /// Both sides birthed the identity, held differently.
    OccurrenceCollision,
}

/// Resolves a lineage record changed on both sides since `base`.
pub(crate) fn resolve_lineage(
    base: Option<&StoredCell>,
    target: Option<&StoredCell>,
    source: Option<&StoredCell>,
) -> Result<NameResolution, Error> {
    let (Some(target), Some(source)) = (target, source) else {
        return Ok(NameResolution::Conflict);
    };
    let (target, source) = (Record::decode(target)?, Record::decode(source)?);
    if base.is_none() && target.state.holder() != source.state.holder() {
        return Ok(NameResolution::OccurrenceCollision);
    }
    let same_lineage = target.op == source.op
        && target.state.is_live() == source.state.is_live()
        && target.parents == source.parents
        && target.successors == source.successors;
    let verdict = decide_naming(
        target.op.is_structural(),
        source.op.is_structural(),
        same_lineage,
        !target.op.is_structural(),
        !source.op.is_structural(),
    );
    Ok(match verdict {
        NamingVerdict::Keep => NameResolution::Target,
        NamingVerdict::Carry => NameResolution::Source,
        NamingVerdict::ReconcileFields if target.matches_landing(source) => NameResolution::Target,
        NamingVerdict::ReconcileFields | NamingVerdict::Conflict => NameResolution::Conflict,
    })
}

impl Record {
    /// Only a currently retired name has a landing clock. A live name
    /// can still carry the history of an earlier retirement.
    fn current_retirement(&self) -> Option<u64> {
        (!self.state.is_live()).then_some(self.retired)
    }

    /// Across histories the same retirement can land at different clocks.
    /// Compare the complete records after aligning only that clock.
    pub(crate) fn matches_landing(&self, mut other: Self) -> bool {
        if let Some(clock) = self.current_retirement() {
            other.retired = clock;
        }
        *self == other
    }

    /// A single-parent replay takes no history from the source. A new
    /// retirement belongs to this landing. Rewriting an already retired
    /// name leaves its historical clock alone.
    pub fn replay_retirement(
        cell: &mut StoredCell,
        prior: Option<&StoredCell>,
        clock: u64,
    ) -> Result<(), Error> {
        let mut record = Self::decode(cell)?;
        if let Some(current) = record.current_retirement() {
            let prior = prior.map(Self::decode).transpose()?;
            let retired = prior
                .as_ref()
                .and_then(Self::current_retirement)
                .unwrap_or(clock);
            if current != retired {
                record.retired = retired;
                *cell = record.cell();
            }
        }
        Ok(())
    }
}
