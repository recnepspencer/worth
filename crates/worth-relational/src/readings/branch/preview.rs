use super::*;
/// Frozen reverse edges for an unpublished attempt. Only this private
/// frontier is advanced and the branch's confirmation history is untouched.
pub struct Preview {
    held: Held,
    id: ReadingId,
    basis: CommitId,
}

impl Readings {
    pub fn preview(&self, key: &ReadingKey, tried: &[ReadingId]) -> Option<Preview> {
        let branch = self.branches.get(&key.branch)?;
        let node = *branch.candidates(key).find(|&&node| {
            branch.nodes.get(&node).is_some_and(|n| {
                n.live.load(Ordering::Acquire)
                    && !tried
                        .iter()
                        .any(|id| id.node == node && id.generation == n.generation)
            })
        })?;
        let n = branch.nodes.get(&node)?;
        Some(Preview {
            held: branch.graph.peek(n.signal).ok()??.clone(),
            id: ReadingId {
                branch: key.branch,
                node,
                generation: n.generation,
            },
            basis: n.basis,
        })
    }
}

impl Preview {
    pub fn candidate(&self) -> (ReadingId, CommitId) {
        (self.id, self.basis)
    }
    /// One immutable set of changed routes per published basis on this
    /// staged view. Different inspections can share a commit ID, never a cache.
    pub fn advance(
        self,
        old: &ReadView,
        staged: &ReadView,
    ) -> Result<(ReadsToCompare, bool), Error> {
        if !self.held.1.is_empty() {
            return Ok((ReadsToCompare::All, false));
        }
        let cached = staged
            .preview_diffs
            .read()
            .map_err(|_| Error::Poisoned)?
            .get(&old.commit())
            .cloned();
        let (changed, built) = if let Some(changed) = cached {
            (changed, false)
        } else {
            let mut diffs = staged.preview_diffs.write().map_err(|_| Error::Poisoned)?;
            match diffs.entry(old.commit()) {
                std::collections::btree_map::Entry::Occupied(entry) => (entry.get().clone(), false),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let sides = [old.rows(), staged.rows()];
                    let mut changes = crate::commit::diff_rows(old.rows(), staged.rows())?;
                    let (moved, _) = staged.schema().regrounded(&changes, sides)?;
                    changes.extend(moved);
                    let changed = Arc::new(recorded::changed(&changes, staged.rows())?);
                    (entry.insert(changed).clone(), true)
                }
            }
        };
        let mut crossed = BTreeSet::new();
        // Probe the smaller side. A large preview can have many tiny readings.
        let routes = &self.held.0;
        let mut add = |indices: &[usize]| {
            crossed.extend(indices.iter().copied());
            crossed.len() <= 64
        };
        let bounded = if routes.len() < changed.len() {
            routes
                .iter()
                .all(|(key, reads)| changed.binary_search(key).is_err() || add(reads))
        } else {
            changed
                .iter()
                .filter_map(|key| routes.get(key))
                .all(|reads| add(reads))
        };
        if !bounded {
            return Ok((ReadsToCompare::All, built));
        }
        Ok((ReadsToCompare::Crossed(crossed), built))
    }
}
