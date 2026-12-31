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
use crate::Error;
use worth_home::DeleteNote;
pub use worth_home::{Bookmark, HistoryLine};
use worth_id::{BranchId, EntityId};
use worth_query_runtime::Unknown;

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
        .ok_or(worth_query_runtime::error_from_inner(
            worth_query_runtime::ErrorInner::UnknownBookmark,
        ))
}

/// Removes `mark` for `by`. A bookmark and its pin go together, so a pin
/// that is gone answers that the bookmark is, even when its name marks
/// something else by now.
pub(crate) fn remove_bookmark(core: &Core, mark: &Bookmark, by: EntityId) -> Result<(), Error> {
    let note = DeleteNote::Bookmark(mark.name().to_owned());
    let removed = core.rel.delete_branch(mark.pin(), Some(by), note);
    (Unknown::Branch.absent(removed.map_err(Error::from))?)
        .map(drop)
        .ok_or(worth_query_runtime::error_from_inner(
            worth_query_runtime::ErrorInner::UnknownBookmark,
        ))
}
