//! The history-tree registry: every live line (a branch the tree forked to
//! keep an undone future, or to return to a bookmark) with the line it
//! forked from and the commit both share last; the named bookmarks, each
//! pinned by a branch of its own; and one boundary below which a line that
//! is gone was truncated. A truncated line leaves no record behind, so the
//! registry holds only what retention keeps. All are host home records,
//! written in the delta that forks or deletes the branch they describe;
//! the line and bookmark records live with every other record naming a
//! branch, which a close forgets for each branch it discards.

use crate::home::Core;
use crate::{Error, Unknown};
use worth_id::BranchId;
pub use worth_relational::{Bookmark, HistoryLine};
use worth_relational::{DeleteNote, RecordChange};

pub(crate) fn lines(core: &Core) -> Result<Vec<HistoryLine>, Error> {
    Ok(core.rel.home_records()?.history_lines()?)
}

pub(crate) fn truncated(core: &Core, line: BranchId) -> Result<bool, Error> {
    Ok(core.rel.home_records()?.truncated(line)?)
}

pub(crate) fn bookmarks(core: &Core) -> Result<Vec<Bookmark>, Error> {
    Ok(core.rel.home_records()?.bookmarks()?)
}

pub(crate) fn bookmark(core: &Core, name: &str) -> Result<Bookmark, Error> {
    core.rel
        .home_records()?
        .bookmark(name)?
        .ok_or(Error::UnknownBookmark)
}

pub(crate) fn remove_bookmark(core: &Core, mark: &Bookmark) -> Result<(), Error> {
    let name = mark.name().to_owned();
    let pin = mark.pin();
    match core
        .rel
        .delete_branch(pin, None, DeleteNote::Bookmark(name.clone()))
        .map_err(Error::from)
    {
        Ok(_) => Ok(()),
        Err(refused) if Unknown::Branch.says(&refused) => {
            let receipt = core
                .rel
                .change_records(RecordChange::RemoveBookmarkIfPinned { name, pin })?;
            if receipt.changed() {
                Ok(())
            } else {
                Err(Error::UnknownBookmark)
            }
        }
        Err(other) => Err(other),
    }
}
