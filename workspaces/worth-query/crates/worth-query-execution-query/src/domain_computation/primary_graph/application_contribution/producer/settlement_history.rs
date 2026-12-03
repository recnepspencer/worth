//! Compare a retained output's Native origin with the selected mainline.
use worth_relational::facade::{history::CommitId, mvcc::RelationalRequiredOutputPublication};

pub(crate) fn predates_settlement(
    cutoff: Option<CommitId>,
    publication: Option<&RelationalRequiredOutputPublication>,
) -> bool {
    cutoff.is_some_and(|cutoff| {
        publication.is_none_or(|origin| origin.authority().publication_coordinate().0 <= cutoff.0)
    })
}
