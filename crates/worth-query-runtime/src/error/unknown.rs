//! Recognise refusals that say only "no such commit" or "no such branch".

use worth_relational::Error as Rel;

use super::{Error, ErrorInner};

/// What a refusal says is unknown.
#[derive(Clone, Copy, Debug)]
pub enum Unknown {
    /// A commit outside the history it was looked for in.
    Commit,
    /// A branch the home does not hold.
    Branch,
}

impl Unknown {
    /// Whether `error` says only that this is unknown.
    pub fn says(self, error: &Error) -> bool {
        let ErrorInner::Relational(refused) = error.inner() else {
            return false;
        };
        match self {
            Self::Commit => matches!(**refused, Rel::UnknownCommit(_)),
            Self::Branch => matches!(**refused, Rel::UnknownBranch(_)),
        }
    }

    /// `result`'s answer, or `None` when it refused only because this is
    /// unknown.
    pub fn absent<T>(self, result: Result<T, Error>) -> Result<Option<T>, Error> {
        match result {
            Ok(answer) => Ok(Some(answer)),
            Err(error) if self.says(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }
}
