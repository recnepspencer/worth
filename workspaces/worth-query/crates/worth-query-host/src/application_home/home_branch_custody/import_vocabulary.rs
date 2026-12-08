//! What a Home records of a review it imported.
use super::vocabulary::{HomeReviewChoice, HomeReviewId};

/// Sides one imported review's record holds.
pub(super) const MAXIMUM_IMPORTED_RESOLUTIONS: usize = 4096;

/// Native commits one import may author.
pub const MAXIMUM_IMPORTED_COMMITS: usize = 16_384;

/// The archive a review came from, and where its source's commits begin here.
/// It is recorded in the review's own frame, so a Home never holds the one
/// without the other.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HomeReviewImport {
    /// The authenticated archive's digest.
    pub archive: [u8; 32],
    /// The first authored commit of the archive, as its authoring Home sealed it.
    pub root: [u8; 32],
    /// Every Native commit this Home authored of it. What this Home authored of
    /// another Home's history only that Home's archive carries on.
    pub commits: Vec<u64>,
    /// The review digest sealed here.
    pub digest: [u8; 32],
    /// The archived side of each conflict, ascending by its canonical index.
    pub resolutions: Vec<(u32, HomeReviewChoice)>,
}

impl HomeReviewImport {
    /// Whether it authored something, within bounds, and its sides are exactly
    /// one for each of `conflicts`.
    pub(super) fn resolves(&self, conflicts: u32) -> bool {
        !self.commits.is_empty()
            && self.commits.len() <= MAXIMUM_IMPORTED_COMMITS
            && self.resolutions.len() <= MAXIMUM_IMPORTED_RESOLUTIONS
            && self.resolutions.len() == conflicts as usize
            && (0..conflicts)
                .zip(&self.resolutions)
                .all(|(index, (conflict, _))| index == *conflict)
    }
}

/// A recorded import and the review it opened.
#[derive(Clone, Debug)]
pub struct HomeImportedReview {
    pub review: HomeReviewId,
    pub import: HomeReviewImport,
}
