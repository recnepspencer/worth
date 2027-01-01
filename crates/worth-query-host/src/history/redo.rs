//! Choices describe two observations on a single root. They grant no
//! rights. A decoded choice goes through the same checks as a local one.
use crate::{home::Core, Error};
use worth_id::BranchId;
use worth_relational::{BranchHead, HeadWire};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RedoKind {
    /// Replay the target's next group from the shared head.
    NextGroup,
    /// Switch to the target without moving its head.
    AlreadyAhead,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RedoOffer {
    from: BranchHead,
    to: BranchHead,
}

impl RedoOffer {
    pub fn line(&self) -> BranchId {
        self.to.branch()
    }

    pub fn kind(&self) -> RedoKind {
        if self.from.head() == self.to.head() {
            RedoKind::NextGroup
        } else {
            RedoKind::AlreadyAhead
        }
    }

    pub(crate) fn from(&self) -> &BranchHead {
        &self.from
    }

    /// Encode both positions. Speculative heads cannot travel.
    pub fn to_wire(&self) -> Result<RedoWire, Error> {
        Ok(RedoWire(self.from.to_wire()?, self.to.to_wire()?))
    }

    /// Restore an observation. The session checks authority and both heads on use.
    pub fn from_wire(RedoWire(from, to): RedoWire) -> Self {
        Self {
            from: BranchHead::from_wire(from),
            to: BranchHead::from_wire(to),
        }
    }

    pub(crate) fn to(&self) -> &BranchHead {
        &self.to
    }

    /// Selection has no writer. Check both references and ancestry together
    /// on the snapshot that decides it, even for a transported offer.
    pub(crate) fn selection(&self, core: &Core) -> Result<BranchHead, Error> {
        let futures = futures_at(core, &self.from)?;
        if !futures.iter().any(|(to, _)| *to == self.to) {
            return Err(worth_relational::Error::HeadMoved {
                branch: self.line(),
                heads: None,
            }
            .into());
        }
        Ok(self.to)
    }
}

fn futures_at(
    core: &Core,
    from: &BranchHead,
) -> Result<Vec<(BranchHead, worth_id::CommitId)>, Error> {
    let futures = core.rel.home_records()?.redo_futures(from.branch())?;
    if futures.from != *from {
        return Err(worth_relational::Error::HeadMoved {
            branch: from.branch(),
            heads: None,
        }
        .into());
    }
    Ok(futures.candidates)
}

/// The kind follows from the two heads. There is no separate, editable tag.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RedoWire(HeadWire, HeadWire);

impl std::fmt::Display for RedoWire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "1.{}.{}", self.0, self.1)
    }
}

impl std::str::FromStr for RedoWire {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        let invalid = || worth_value::Error::OutOfRange { what: "redo offer" };
        let (from, to) = text
            .strip_prefix("1.")
            .and_then(|pair| pair.split_once('.'))
            .ok_or_else(invalid)?;
        let wire = Self(from.parse()?, to.parse()?);
        let RedoOffer { from, to } = RedoOffer::from_wire(wire);
        if !from.same_home(&to) || (from.branch() == to.branch() && from != to) {
            return Err(invalid().into());
        }
        Ok(wire)
    }
}

/// Offer each reachable future once, preferring the current line.
pub(crate) fn choices(
    core: &Core,
    expected: &BranchHead,
    visible: &dyn Fn(BranchId) -> Result<bool, Error>,
) -> Result<Vec<RedoOffer>, Error> {
    let candidates = futures_at(core, expected)?;
    let mut choices = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (to, future) in candidates {
        if !seen.contains(&future) && visible(to.branch())? {
            seen.insert(future);
            choices.push(RedoOffer {
                from: *expected,
                to,
            });
        }
    }
    Ok(choices)
}
