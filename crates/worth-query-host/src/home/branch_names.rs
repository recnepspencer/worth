//! The host record naming each branch, keyed by its name. Session branch
//! operations claim, look up and forget names; a close forgets the name of
//! every speculative branch it discards.

use worth_id::BranchId;
use worth_relational::RecordEdit;
use worth_value::Value;

use super::{corrupt, HostRecord, RecordTxn};
use crate::Error;

/// The branch a name names.
pub(crate) struct BranchName {
    pub(crate) name: String,
    pub(crate) branch: BranchId,
}

impl HostRecord for BranchName {
    const SPACE: &'static str = "worth.host.branch-name";
    const INDEXED: bool = true;

    fn key(&self) -> Vec<u8> {
        self.name.as_bytes().to_vec()
    }

    fn fields(&self) -> Vec<Value> {
        vec![Value::UInt(self.branch.get())]
    }

    fn decode(key: &[u8], fields: &[Value]) -> Result<Self, Error> {
        let name = String::from_utf8(key.to_vec()).map_err(|_| corrupt("branch name key"))?;
        match fields {
            [Value::UInt(branch)] => Ok(Self {
                name,
                branch: BranchId::new(*branch),
            }),
            _ => Err(corrupt("branch name record")),
        }
    }
}

/// Forgets the name of `branch`, which a close discards: a speculative
/// branch's name is freed with it, in its own delta.
pub(crate) fn forget_name(edit: &mut RecordEdit<'_>, branch: BranchId) -> Result<(), Error> {
    let mut records = RecordTxn::new(edit);
    for key in records.keys::<BranchName>()? {
        if records
            .get::<BranchName>(key.as_bytes())?
            .is_some_and(|named| named.branch == branch)
        {
            records.remove::<BranchName>(key.as_bytes())?;
        }
    }
    Ok(())
}
