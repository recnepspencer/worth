//! Declaration names and the table identities derived from them.

use worth_id::TableId;

use crate::Error;

/// FNV-1a over the entity name: a declared name always lands on the same
/// table, and program assembly refuses two names that collide.
pub(crate) const fn table_of(name: &str) -> TableId {
    let bytes = name.as_bytes();
    let mut state: u32 = 0x811c_9dc5;
    let mut index = 0;
    while index < bytes.len() {
        state = (state ^ bytes[index] as u32).wrapping_mul(0x0100_0193);
        index += 1;
    }
    TableId::new(state)
}

pub(crate) const fn same_name(left: &str, right: &str) -> bool {
    let (left, right) = (left.as_bytes(), right.as_bytes());
    if left.len() != right.len() {
        return false;
    }
    let mut index = 0;
    while index < left.len() {
        if left[index] != right[index] {
            return false;
        }
        index += 1;
    }
    true
}

/// Names are persisted, so they are explicit, lowercase and dotted:
/// `acme.account`, never a Rust path that a refactor renames.
pub(crate) fn check_name(name: &str) -> Result<(), Error> {
    let valid = !name.is_empty()
        && name.split('.').all(|part| {
            part.starts_with(|c: char| c.is_ascii_lowercase())
                && part
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        });
    if valid {
        Ok(())
    } else {
        Err(Error::InvalidName {
            name: name.to_owned(),
        })
    }
}
