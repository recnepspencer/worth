//! What a note edits: the records naming a branch, written as the branch
//! opens and forgotten as it goes.

use worth_id::{BranchId, CommitId};
use worth_value::Value;

use super::{DeleteNote, ForkNote};
use crate::record_edit::{
    at, branch, keys, label, Bookmark, Records, BOOKMARK, INDEX, LABEL, LINE, NAME,
};
use crate::Error;

impl Records<'_> {
    pub(super) fn fork(
        &mut self,
        note: ForkNote,
        id: BranchId,
        from: BranchId,
        head: CommitId,
        history: bool,
    ) -> Result<(), Error> {
        let key = id.get().to_le_bytes();
        match note {
            ForkNote::None => Ok(()),
            ForkNote::Name(name) => {
                if self.get(NAME, name.as_bytes())?.is_some() {
                    return Err(Error::NameTaken);
                }
                self.write(NAME, name.as_bytes(), Some(vec![Value::UInt(id.get())]))?;
                self.write(LABEL, &key, Some(vec![Value::Text(name.into())]))
            }
            ForkNote::HistoryLine { parent, forked_at } if history => self.indexed(
                LINE,
                &key,
                Some(vec![
                    Value::UInt(parent.get()),
                    at(forked_at.unwrap_or(head)),
                ]),
            ),
            ForkNote::Bookmark(name) if history => {
                if self.get(BOOKMARK, name.as_bytes())?.is_some() {
                    return Err(Error::NameTaken);
                }
                self.indexed(
                    BOOKMARK,
                    name.as_bytes(),
                    Some(vec![
                        at(head),
                        Value::UInt(from.get()),
                        Value::UInt(id.get()),
                    ]),
                )
            }
            ForkNote::HistoryLine { .. } | ForkNote::Bookmark(_) => {
                Err(Error::Schema("history note requires a history fork"))
            }
        }
    }

    pub(super) fn delete(&mut self, note: DeleteNote, id: BranchId) -> Result<(), Error> {
        let key = id.get().to_le_bytes();
        let refused = Error::Schema("deletion note does not match the branch");
        match note {
            DeleteNote::None => self.discard(id),
            DeleteNote::Name(name) => {
                if self
                    .get(NAME, name.as_bytes())?
                    .as_deref()
                    .map(branch)
                    .transpose()?
                    != Some(id)
                    || self.get(LABEL, &key)?.as_deref().map(label).transpose()?
                        != Some(name.as_str())
                {
                    return Err(refused);
                }
                self.write(NAME, name.as_bytes(), None)?;
                self.write(LABEL, &key, None)
            }
            DeleteNote::Held => match self.get(LABEL, &key)? {
                Some(row) => self.delete(DeleteNote::Name(label(&row)?.to_owned()), id),
                None => Err(Error::Schema("only a named branch is deleted by its ID")),
            },
            DeleteNote::Bookmark(name) if self.unpin(&name, id)? => Ok(()),
            DeleteNote::Bookmark(_) => Err(refused),
        }
    }

    pub(crate) fn discard(&mut self, id: BranchId) -> Result<(), Error> {
        if let Some(row) = self.get(LABEL, &id.get().to_le_bytes())? {
            self.delete(DeleteNote::Name(label(&row)?.to_owned()), id)?;
        }
        self.forget_line(id, false)?;
        if let Some(mark) = self.pinned_by(id)? {
            self.unpin(mark.name(), id)?;
        }
        Ok(())
    }

    /// The bookmark whose pin is `branch`.
    fn pinned_by(&self, branch: BranchId) -> Result<Option<Bookmark>, Error> {
        for key in keys(self.get(BOOKMARK, INDEX)?)? {
            let name =
                std::str::from_utf8(key.as_bytes()).map_err(|_| Error::Corrupt("bookmark name"))?;
            let mark = self.bookmark(name)?;
            if mark.as_ref().is_some_and(|mark| mark.pin() == branch) {
                return Ok(mark);
            }
        }
        Ok(None)
    }

    /// The line whose history `branch` holds: the one a bookmark was taken
    /// on when `branch` is its pin, and otherwise `branch`.
    pub(super) fn line_of(&self, branch: BranchId) -> Result<BranchId, Error> {
        Ok((self.pinned_by(branch)?).map_or(branch, |mark| mark.origin()))
    }
}
