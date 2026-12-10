//! The one place a refusal that says only "no such commit" or "no such
//! branch" is recognised. Every front door that answers an unknown commit
//! or branch with something else (a resync, a stale snapshot, `None`)
//! asks here, so the shapes it matches cannot drift apart.

use worth_relational::Error as Rel;

use super::Error;

/// What a refusal says is unknown.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Unknown {
    /// A commit outside the history it was looked for in.
    Commit,
    /// A branch the home does not hold.
    Branch,
}

impl Unknown {
    /// Whether `error` says only that this is unknown.
    pub(crate) fn says(self, error: &Error) -> bool {
        let Error::Relational(refused) = error else {
            return false;
        };
        match self {
            Self::Commit => matches!(**refused, Rel::UnknownCommit(_)),
            Self::Branch => matches!(**refused, Rel::UnknownBranch(_)),
        }
    }

    /// `result`'s answer, or `None` when it refused only because this is
    /// unknown.
    pub(crate) fn absent<T>(self, result: Result<T, Error>) -> Result<Option<T>, Error> {
        match result {
            Ok(answer) => Ok(Some(answer)),
            Err(error) if self.says(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }
}
