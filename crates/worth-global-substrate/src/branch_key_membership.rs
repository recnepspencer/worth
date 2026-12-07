use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use super::ReachabilityDenial;
use worth_foundational::facade::EntityId;

/// The contributing entities of each key in one selected branch.
/// Forking the selection shares the complete root.
pub struct BranchKeyMembership<K, C> {
    root: Link<K, C>,
}

type Link<K, C> = Option<Arc<Node<K, C>>>;
type Entries<K, C> = Vec<(K, Vec<(EntityId, C)>)>;

enum Node<K, C> {
    Split(Link<K, C>, Link<K, C>),
    Bucket(Entries<K, C>),
}

/// One entity's contribution before and after a branch change.
pub type EntityContributionChange<K, C> = (EntityId, Option<(K, C)>, Option<(K, C)>);

impl<K, C> Default for BranchKeyMembership<K, C> {
    fn default() -> Self {
        Self { root: None }
    }
}

impl<K: Clone + Eq + Hash, C: Clone> BranchKeyMembership<K, C> {
    pub fn fork(&self) -> Self {
        Self {
            root: self.root.clone(),
        }
    }

    /// The branch's entity contributions to one key, in update order.
    pub fn contributions(&self, key: &K) -> &[(EntityId, C)] {
        let mut root = self.root.as_deref();
        let mut path = key_hash(key);
        while let Some(node) = root {
            match node {
                Node::Split(left, right) => {
                    root = if path & 1 == 0 { left } else { right }.as_deref();
                    path >>= 1;
                }
                Node::Bucket(entries) => {
                    return entries
                        .iter()
                        .find_map(|(candidate, values)| (candidate == key).then_some(&values[..]))
                        .unwrap_or(&[]);
                }
            }
        }
        &[]
    }

    pub fn contributors(&self, key: &K) -> usize {
        self.contributions(key).len()
    }

    /// Enumerates the keys at a full rebuild or branch retirement boundary.
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        let mut pending = Vec::new();
        if let Some(root) = self.root.as_deref() {
            pending.push(root);
        }
        let mut bucket = [].iter();
        std::iter::from_fn(move || loop {
            if let Some((key, _)) = bucket.next() {
                return Some(key);
            }
            match pending.pop()? {
                Node::Split(left, right) => {
                    pending.extend(right.as_deref());
                    pending.extend(left.as_deref());
                }
                Node::Bucket(entries) => bucket = entries.iter(),
            }
        })
    }

    /// Applies exact entity changes to a forked root. A key gains or loses
    /// membership only when its first contributor arrives or its last leaves.
    pub fn plan(
        &self,
        changes: impl IntoIterator<Item = EntityContributionChange<K, C>>,
    ) -> Result<MembershipPlan<K, C>, ReachabilityDenial> {
        let mut touched = HashMap::<K, Vec<(EntityId, Option<C>)>>::new();
        for (entity, before, after) in changes {
            if let Some((key, _)) = before {
                touched.entry(key).or_default().push((entity, None));
            }
            if let Some((key, value)) = after {
                touched.entry(key).or_default().push((entity, Some(value)));
            }
        }
        let mut next = self.fork();
        let (mut added, mut removed) = (Vec::new(), Vec::new());
        for (key, edits) in touched {
            let mut values = self.contributions(&key).to_vec();
            let before = values.len();
            for (entity, edit) in edits {
                let position = values.iter().position(|(existing, _)| *existing == entity);
                match (position, edit) {
                    (Some(index), None) => drop(values.remove(index)),
                    (Some(index), Some(value)) => values[index].1 = value,
                    (None, Some(value)) => values.push((entity, value)),
                    (None, None) => return Err(ReachabilityDenial::MembershipMissing),
                }
            }
            match (before, values.len()) {
                (0, 0) => continue,
                (0, _) => added.push(key.clone()),
                (_, 0) => removed.push(key.clone()),
                _ => {}
            }
            next.root = replace(&next.root, key_hash(&key), 64, &key, values);
        }
        Ok(MembershipPlan {
            next,
            added,
            removed,
        })
    }
}

/// A complete successor membership and the keys whose membership changed.
pub struct MembershipPlan<K, C> {
    pub next: BranchKeyMembership<K, C>,
    pub added: Vec<K>,
    pub removed: Vec<K>,
}

fn key_hash(key: &impl Hash) -> u64 {
    let mut hash = DefaultHasher::new();
    key.hash(&mut hash);
    hash.finish()
}

fn replace<K: Clone + Eq, C: Clone>(
    root: &Link<K, C>,
    path: u64,
    remaining: u32,
    key: &K,
    values: Vec<(EntityId, C)>,
) -> Link<K, C> {
    if remaining == 0 {
        let mut entries = match root.as_deref() {
            Some(Node::Bucket(entries)) => entries.clone(),
            None => Vec::new(),
            Some(Node::Split(..)) => unreachable!("last level stores membership buckets"),
        };
        entries.retain(|(existing, _)| existing != key);
        if !values.is_empty() {
            entries.push((key.clone(), values));
        }
        return (!entries.is_empty()).then(|| Arc::new(Node::Bucket(entries)));
    }
    let (left, right) = match root.as_deref() {
        Some(Node::Split(left, right)) => (left.clone(), right.clone()),
        None => (None, None),
        Some(Node::Bucket(_)) => unreachable!("membership buckets occupy the last level"),
    };
    let (left, right) = if path & 1 == 0 {
        (replace(&left, path >> 1, remaining - 1, key, values), right)
    } else {
        (left, replace(&right, path >> 1, remaining - 1, key, values))
    };
    (left.is_some() || right.is_some()).then(|| Arc::new(Node::Split(left, right)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use worth_foundational::facade::PartitionId;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct CollidingKey(u8);

    impl Hash for CollidingKey {
        fn hash<H: Hasher>(&self, state: &mut H) {
            state.write_u8(0);
        }
    }

    fn entity(slot: u64) -> EntityId {
        EntityId::new(PartitionId::main(), slot, 0)
    }

    #[test]
    fn removing_a_key_leaves_a_colliding_membership_present() {
        let (left, right) = (CollidingKey(1), CollidingKey(2));
        let plan = BranchKeyMembership::default()
            .plan([
                (entity(1), None, Some((left, ()))),
                (entity(2), None, Some((right, ()))),
            ])
            .unwrap();
        let removal = plan
            .next
            .plan([(entity(1), Some((left, ())), None)])
            .unwrap();
        assert_eq!(removal.removed, vec![left]);
        assert_eq!(
            removal.next.keys().copied().collect::<Vec<_>>(),
            vec![right]
        );
    }

    #[test]
    fn membership_changes_only_when_the_first_or_last_contributor_moves() {
        let shared = BranchKeyMembership::default()
            .plan([
                (entity(1), None, Some(("shared", 3))),
                (entity(2), None, Some(("shared", 4))),
            ])
            .unwrap();
        assert_eq!(shared.added, vec!["shared"]);
        let snapshot = shared.next.fork();

        let one_removed = shared
            .next
            .plan([(entity(1), Some(("shared", 3)), None)])
            .unwrap();
        assert!(one_removed.removed.is_empty());
        assert_eq!(one_removed.next.contributions(&"shared"), &[(entity(2), 4)]);
        assert_eq!(snapshot.contributors(&"shared"), 2);

        let last_removed = one_removed
            .next
            .plan([(entity(2), Some(("shared", 4)), None)])
            .unwrap();
        assert_eq!(last_removed.removed, vec!["shared"]);
    }

    #[test]
    fn a_missing_prior_contribution_refuses_the_plan() {
        let missing =
            BranchKeyMembership::<_, ()>::default().plan([(entity(1), Some(("key", ())), None)]);
        assert!(matches!(
            missing,
            Err(ReachabilityDenial::MembershipMissing)
        ));
    }
}
