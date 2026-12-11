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
    let (target, mut source) = (Record::decode(target)?, Record::decode(source)?);
    if base.is_none() && target.state.holder() != source.state.holder() {
        return Ok(NameResolution::OccurrenceCollision);
    }
    let same_lineage = target.op == source.op
        && target.state.is_live() == source.state.is_live()
        && target.parents == source.parents
        && target.successors == source.successors;
    // The same mint-new split may land at different branch clocks.
    // Retain the target's retirement time if every other field agrees.
    if same_lineage && target.op == LineageOp::Split && !target.state.is_live() {
        source.retired = target.retired;
    }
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
        NamingVerdict::ReconcileFields if target == source => NameResolution::Target,
        NamingVerdict::ReconcileFields | NamingVerdict::Conflict => NameResolution::Conflict,
    })
}
