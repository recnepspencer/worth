//! How a lineage record both branches changed merges: structural lineage
//! changes (split, merge, retire, restore) take precedence over amendments of
//! the holder, and two different structural changes conflict. The decision
//! is worth-merge's verified naming rule.

use worth_merge::{decide_naming, NamingVerdict};

use super::lineage::Lineage;
use crate::rows::Cell;
use crate::Error;

/// Which side of a twice-changed lineage record a merge keeps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum NameResolution {
    Target,
    Source,
    Conflict,
}

/// Resolves a lineage record changed on both sides since the base.
pub(crate) fn resolve_lineage(
    target: Option<&Cell>,
    source: Option<&Cell>,
) -> Result<NameResolution, Error> {
    let (Some(target), Some(source)) = (target, source) else {
        return Ok(NameResolution::Conflict);
    };
    let (target, source) = (Lineage::decode(target)?, Lineage::decode(source)?);
    let same_lineage =
        target.op == source.op && target.live == source.live && target.parents == source.parents;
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
