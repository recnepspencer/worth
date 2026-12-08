use std::collections::BTreeMap;

/// The changes to records disclosed by two consecutive authorized views.
pub struct ProjectionDiff<'view, Key, Row> {
    pub upserts: Vec<(&'view Key, &'view Row)>,
    pub withdraws: Vec<&'view Key>,
}

impl<Key, Row> ProjectionDiff<'_, Key, Row> {
    pub fn is_empty(&self) -> bool {
        self.upserts.is_empty() && self.withdraws.is_empty()
    }

    /// Advance a peer's sequence only for a visible change. `None` indicates
    /// sequence exhaustion and requires the stream to close.
    pub fn next_peer_seq(&self, peer_seq: u64) -> Option<u64> {
        if self.is_empty() {
            Some(peer_seq)
        } else {
            peer_seq.checked_add(1)
        }
    }
}

pub struct ProjectionDiffer;

impl ProjectionDiffer {
    /// Compare keyed views in canonical key order. A key leaving disclosure
    /// is withdrawn regardless of whether its underlying record still exists.
    /// This visits each disclosed row once and allocates only for the delta.
    pub fn between<'view, Key: Ord, Row: PartialEq>(
        previous: &'view BTreeMap<Key, Row>,
        next: &'view BTreeMap<Key, Row>,
    ) -> ProjectionDiff<'view, Key, Row> {
        use std::cmp::Ordering;

        let mut diff = ProjectionDiff {
            upserts: Vec::new(),
            withdraws: Vec::new(),
        };
        let mut previous = previous.iter().peekable();
        let mut next = next.iter().peekable();
        while let (Some(&(old_key, old_row)), Some(&(new_key, new_row))) =
            (previous.peek(), next.peek())
        {
            match old_key.cmp(new_key) {
                Ordering::Less => {
                    diff.withdraws.push(old_key);
                    previous.next();
                }
                Ordering::Equal => {
                    if old_row != new_row {
                        diff.upserts.push((new_key, new_row));
                    }
                    previous.next();
                    next.next();
                }
                Ordering::Greater => {
                    diff.upserts.push((new_key, new_row));
                    next.next();
                }
            }
        }
        diff.withdraws.extend(previous.map(|(key, _)| key));
        diff.upserts.extend(next);
        diff
    }
}
