//! The reachability delta a head move publishes in the Home journal.
//!
//! Version 2: `[2, count: u32]` then per live head `[commit ordinal: u64,
//! before: u64, after: u64]`, little-endian: the number of active branches
//! selecting each head the move changes. Other versions are refused.
use worth_runtime_world::facade::{CompositeCommitIdentity, ReachabilityChange};

const VERSION: u8 = 2;

/// One journaled head transition, named by the head's commit ordinal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct JournaledHead {
    pub(crate) ordinal: u64,
    pub(crate) before: usize,
    pub(crate) after: usize,
}

pub(crate) fn encode(changes: &[ReachabilityChange<CompositeCommitIdentity>]) -> Vec<u8> {
    let mut output = Vec::with_capacity(5 + changes.len() * 24);
    output.push(VERSION);
    output.extend_from_slice(&(changes.len() as u32).to_le_bytes());
    for change in changes {
        output.extend_from_slice(&change.head.ordinal().to_le_bytes());
        output.extend_from_slice(&(change.before as u64).to_le_bytes());
        output.extend_from_slice(&(change.after as u64).to_le_bytes());
    }
    output
}

/// Decodes one entry; `None` refuses a malformed or unsupported entry whole.
pub(crate) fn decode(bytes: &[u8]) -> Option<Vec<JournaledHead>> {
    let (&version, mut rest) = bytes.split_first()?;
    if version != VERSION {
        return None;
    }
    let count = u32::from_le_bytes(take(&mut rest, 4)?.try_into().ok()?);
    let mut heads = Vec::new();
    for _ in 0..count {
        let mut word =
            || -> Option<u64> { Some(u64::from_le_bytes(take(&mut rest, 8)?.try_into().ok()?)) };
        let ordinal = word()?;
        let before = usize::try_from(word()?).ok()?;
        let after = usize::try_from(word()?).ok()?;
        heads.push(JournaledHead {
            ordinal,
            before,
            after,
        });
    }
    rest.is_empty().then_some(heads)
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

    fn entry(heads: &[(u64, u64, u64)]) -> Vec<u8> {
        let mut bytes = vec![VERSION];
        bytes.extend_from_slice(&(heads.len() as u32).to_le_bytes());
        for word in heads.iter().flat_map(|&(a, b, c)| [a, b, c]) {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn an_entry_decodes_and_a_truncated_or_foreign_entry_is_refused() {
        let bytes = entry(&[(7, 0, 1), (9, 2, 0)]);
        assert_eq!(
            decode(&bytes),
            Some(vec![
                JournaledHead {
                    ordinal: 7,
                    before: 0,
                    after: 1
                },
                JournaledHead {
                    ordinal: 9,
                    before: 2,
                    after: 0
                },
            ])
        );
        assert_eq!(decode(&bytes[..bytes.len() - 1]), None);
        let mut previous = bytes.clone();
        previous[0] = 1;
        assert_eq!(decode(&previous), None);
    }
}
