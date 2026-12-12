//! An entry-only interest shares the live authority index, publication
//! lock and interruption latch. It never registers a data route.
use std::collections::BTreeSet;

use worth_authz::{Ability, Audience};
use worth_id::BranchId;
use worth_value::Timestamp;

use super::{authority, Home, Listener, Reader, Subscription, Watch};
use crate::commit::DbRoot;
use crate::constraints::{Lane, Lanes};
use crate::schema::Schema;
use crate::view::require_branch_right;
use crate::Error;

/// A reporter can keep using this generation only while Enter has held
/// continuously. Dropping it retires the underlying live interest.
pub struct EntryWatch(Subscription);

impl Home {
    pub fn watch_entry(&self, branch: BranchId, reader: Reader) -> Result<EntryWatch, Error> {
        self.watch(branch, reader, None, Listener::Entry)
            .map(EntryWatch)
    }
}

impl EntryWatch {
    pub fn continuous(&self) -> Result<bool, Error> {
        self.0.with(|watch| {
            let now = self.0.home.now()?;
            Ok(watch.entry_continuous(now))
        })
    }
}

impl Watch {
    pub(super) fn entry_only(&self) -> bool {
        self.first
            .as_ref()
            .is_some_and(|(_, interest)| matches!(interest.listener, Listener::Entry))
    }

    fn entry_continuous(&mut self, now: Timestamp) -> bool {
        let Some((_, interest)) = &mut self.first else {
            return false;
        };
        if self
            .inputs
            .as_ref()
            .and_then(|i| i.next)
            .is_some_and(|end| now >= end)
        {
            interest.interrupted = true;
        }
        !interest.interrupted
    }
}

impl authority::WatchIndex {
    pub(super) fn recheck_entry(
        &mut self,
        id: u64,
        watch: &mut Watch,
        root: &DbRoot,
        schema: &Schema,
        audience: Option<Audience>,
    ) {
        // Check the old deadline before replacing the inputs. Even a grant
        // that restores entry cannot undo a gap before this publication.
        let state = audience
            .filter(|a| watch.entry_continuous(a.at()))
            .and_then(|a| authority::observe(root, schema, a, true).ok());
        if let Some(state) = state {
            watch.posture = state.posture;
            self.update(id, watch, Some(state));
        } else if let Some((_, interest)) = &mut watch.first {
            interest.interrupted = true;
        }
    }
}

// Between authority publications the branch decision can change only
// at grant window boundaries. Check the actual branch right at each one,
// including simultaneous starts and expiries, so a whole denied interval
// cannot pass unnoticed between socket turns.
pub(super) fn first_loss(
    root: &DbRoot,
    schema: &Schema,
    audience: Audience,
    lanes: &Lanes,
    reached: &BTreeSet<Lane>,
) -> Result<Option<Timestamp>, Error> {
    let enter = |a| require_branch_right(root, schema, Some(a), Ability::Enter);
    enter(audience)?;
    if !lanes.has_windows() {
        return Ok(None);
    }
    let boundaries = reached
        .iter()
        .flat_map(|&lane| lanes.lane(lane))
        .flat_map(|(_, row)| row.window)
        .flatten()
        .filter(|&at| at > audience.at())
        .collect::<BTreeSet<_>>();
    for at in boundaries {
        match enter(audience.as_of(at)) {
            Ok(()) => {}
            Err(Error::Authz(worth_authz::Error::MissingRight { .. })) => return Ok(Some(at)),
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}
