//! The reachability delta a head move publishes in the Home journal.
//!
//! Version 1: `[1, count: u32]` then per key `[len: u32, key, before: u64,
//! after: u64]`, little-endian. Unsupported versions are refused.
use worth_query_declaration::facade::cross_branch_projection::CrossBranchKey;
use worth_runtime_world::facade::ReachabilityChange;

const VERSION: u8 = 1;

pub(crate) fn encode<K: CrossBranchKey>(changes: &[ReachabilityChange<K>]) -> Vec<u8> {
    let mut output = vec![VERSION];
    output.extend_from_slice(&(changes.len() as u32).to_le_bytes());
    for change in changes {
        let mut key = Vec::new();
        change.key.encode(&mut key);
        output.extend_from_slice(&(key.len() as u32).to_le_bytes());
        output.extend_from_slice(&key);
        output.extend_from_slice(&(change.before as u64).to_le_bytes());
        output.extend_from_slice(&(change.after as u64).to_le_bytes());
    }
    output
}

/// Decodes one entry; `None` refuses a malformed or unsupported entry whole.
pub(crate) fn decode<K: CrossBranchKey>(bytes: &[u8]) -> Option<Vec<ReachabilityChange<K>>> {
    let (&version, mut rest) = bytes.split_first()?;
    if version != VERSION {
        return None;
    }
    let count = u32::from_le_bytes(take(&mut rest, 4)?.try_into().ok()?);
    let mut changes = Vec::new();
    for _ in 0..count {
        let length = u32::from_le_bytes(take(&mut rest, 4)?.try_into().ok()?) as usize;
        let key = K::decode(take(&mut rest, length)?)?;
        let before = u64::from_le_bytes(take(&mut rest, 8)?.try_into().ok()?);
        let after = u64::from_le_bytes(take(&mut rest, 8)?.try_into().ok()?);
        changes.push(ReachabilityChange {
            key,
            before: usize::try_from(before).ok()?,
            after: usize::try_from(after).ok()?,
        });
    }
    rest.is_empty().then_some(changes)
}

fn take<'a>(bytes: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
    (bytes.len() >= length).then(|| {
        let (head, tail) = bytes.split_at(length);
        *bytes = tail;
        head
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_round_trips_and_a_truncated_entry_is_refused() {
        let changes = vec![
            ReachabilityChange {
                key: 7_u64,
                before: 0,
                after: 1,
            },
            ReachabilityChange {
                key: 9_u64,
                before: 2,
                after: 0,
            },
        ];
        let bytes = encode(&changes);
        assert_eq!(decode::<u64>(&bytes), Some(changes));
        assert_eq!(decode::<u64>(&bytes[..bytes.len() - 1]), None);
        let mut future = bytes.clone();
        future[0] = 2;
        assert_eq!(decode::<u64>(&future), None);
    }
}
