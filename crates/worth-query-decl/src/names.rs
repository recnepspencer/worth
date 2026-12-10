//! Declaration names.

use crate::Error;

pub(crate) const fn same_name(left: &str, right: &str) -> bool {
    let (mut left, mut right) = (left.as_bytes(), right.as_bytes());
    loop {
        match (left, right) {
            ([], []) => return true,
            ([left_byte, left_rest @ ..], [right_byte, right_rest @ ..])
                if *left_byte == *right_byte =>
            {
                (left, right) = (left_rest, right_rest);
            }
            _ => return false,
        }
    }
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
