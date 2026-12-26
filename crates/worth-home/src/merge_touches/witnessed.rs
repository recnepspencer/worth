//! A witnessed retirement and its inverse carry no authority to edit the row.
use super::Changes;
use crate::Error;
use worth_relational::{directory_key, RowKey, RowRead, Schema};

impl Changes<'_> {
    /// A row disappears with a contributor only if both leave the source
    /// and the landing. An explicit deletion with intact witnesses is a write.
    pub(crate) fn retired(&self, schema: &Schema, key: &RowKey) -> Result<bool, Error> {
        let row = key.entity();
        if !schema.authored_witnesses(row.table())
            || !(key.bundled() || *key == directory_key(row))
            || self.source.placement(row)?.is_some()
        {
            return Ok(false);
        }
        // Keeping the witness cancels the retirement. Only the
        // untouched target value can be kept without admission.
        let landing = match self.landing {
            Some(draft) if draft.peek(&directory_key(row))?.is_some() => {
                if draft.peek(key)? != draft.base().row(key)? {
                    return Ok(false);
                }
                None
            }
            other => other,
        };
        let mut removed = false;
        for base in self.bases {
            let Some((_, witnesses)) = base.witnessed_action(row)? else {
                continue;
            };
            let mut departed = false;
            for witness in witnesses {
                if self.source.placement(witness)?.is_none()
                    && base.placement(witness)?.is_some()
                    && match landing {
                        Some(draft) => draft.peek(&directory_key(witness))?.is_none(),
                        None => true,
                    }
                {
                    departed = true;
                    break;
                }
            }
            if !departed {
                return Ok(false);
            }
            removed = true;
        }
        Ok(removed)
    }

    /// A retirement and its inverse can overwrite every phase stamp.
    /// An authored change anywhere in the bundle still needs admission.
    pub(crate) fn restored(&self, schema: &Schema, key: &RowKey) -> Result<bool, Error> {
        let row = key.entity();
        if !schema.authored_witnesses(row.table())
            || !(key.bundled() || *key == directory_key(row))
            || self.authored.is_some_and(|rows| rows.contains(&row))
            || self.source.get(key)?.is_none_or(|atom| atom.authored())
        {
            return Ok(false);
        }
        let Some((_, witnesses)) = self.source.witnessed_action(row)? else {
            return Ok(false);
        };
        if let Some(draft) = self.landing
            && draft.peek(key)? != self.source.row(key)?
        {
            return Ok(false);
        }
        let mut restored = false;
        for base in self.bases {
            if base.placement(row)?.is_some() {
                return Ok(false);
            }
            let mut returned = false;
            for &witness in &witnesses {
                if base.placement(witness)?.is_none()
                    && self.source.placement(witness)?.is_some()
                    && match self.landing {
                        Some(draft) => draft.peek(&directory_key(witness))?.is_some(),
                        None => true,
                    }
                {
                    returned = true;
                    break;
                }
            }
            if !returned {
                return Ok(false);
            }
            restored = true;
        }
        Ok(restored)
    }
}
