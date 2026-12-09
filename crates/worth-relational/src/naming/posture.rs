//! Lineage posture: whether a split or merge keeps an input's identity or
//! mints a new one, and the commit-time check that the commit's effect on
//! the holders agrees with what was declared. A disagreement refuses the
//! whole commit before anything is published.

use worth_value::PersistentNameId;

use super::name::NameHolder;
use crate::constraints::{locate, out_key};
use crate::rows::Draft;
use crate::Error;

/// Whether a split keeps the parent's identity on one part.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SplitPosture {
    /// Part `keep` (an index into the parts) continues the parent's name.
    KeepParent { keep: usize },
    /// Every part is a new name; the parent retires.
    MintNew,
}

/// What one split or merge declared about its holders.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PostureCheck {
    pub(crate) identity: PersistentNameId,
    /// The holder declared to continue the identity, under `KeepParent`.
    pub(crate) keep: Option<NameHolder>,
    /// The inputs' holders before the operation.
    pub(crate) prior: Vec<NameHolder>,
    /// The outputs' holders.
    pub(crate) results: Vec<NameHolder>,
}

fn exists(rows: &mut Draft, holder: NameHolder) -> Result<bool, Error> {
    Ok(match holder {
        NameHolder::Entity(entity) => locate(rows, entity)?.is_some(),
        NameHolder::Relation(edge) => {
            rows.contains(&out_key(edge.from(), edge.relation(), edge.to()))?
        }
        NameHolder::Group => true,
    })
}

/// Checks every declared posture against the holders as the commit leaves
/// them: a kept identity's holder must exist, and a newly minted identity
/// must not land on an input's holder that survives (that is the input
/// continuing, which `KeepParent` declares).
pub(crate) fn settle_postures(checks: &[PostureCheck], rows: &mut Draft) -> Result<(), Error> {
    for check in checks {
        let holds = match check.keep {
            Some(kept) => exists(rows, kept)?,
            None => {
                let mut continued = false;
                for prior in &check.prior {
                    continued |= check.results.contains(prior) && exists(rows, *prior)?;
                }
                !continued
            }
        };
        if !holds {
            return Err(Error::LineagePostureMismatch {
                identity: check.identity,
            });
        }
    }
    Ok(())
}
