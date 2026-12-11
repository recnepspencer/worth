//! How a lineage record both branches changed merges: structural lineage
//! changes (split, merge, retire, restore) take precedence over amendments
//! of the holder, and two different structural changes conflict. The
//! decision is worth-merge's verified naming rule. Two branches that each
//! birthed one identity on different holders collide on the occurrence,
//! which no precedence can settle.

use worth_merge::{decide_naming, NamingVerdict};

use super::record::{LineageOp, Record};
use crate::rows::Cell;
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
    base: Option<&Cell>,
    target: Option<&Cell>,
    source: Option<&Cell>,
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
    /// A mint-new split retires its parent at the receiving branch's
    /// clock. Compare every other field without rewriting either history.
    pub(crate) fn matches_landing(&self, mut other: Self) -> bool {
        if self.op == LineageOp::Split && !self.state.is_live() {
            other.retired = self.retired;
        }
        *self == other
    }

    /// A single-parent replay takes no history from the source. A new
    /// retirement belongs to this landing. Rewriting an already retired
    /// name leaves its historical clock alone.
    pub(crate) fn replay_retirement(
        cell: &mut Cell,
        prior: Option<&Cell>,
        clock: u64,
    ) -> Result<(), Error> {
        let mut record = Self::decode(cell)?;
        if !record.state.is_live() {
            let prior = prior.map(Self::decode).transpose()?;
            let retired = prior
                .filter(|old| !old.state.is_live())
                .map_or(clock, |old| old.retired);
            if record.retired != retired {
                record.retired = retired;
                *cell = record.cell();
            }
        }
        Ok(())
    }
}
