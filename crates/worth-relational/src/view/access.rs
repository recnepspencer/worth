//! One reusable head seed per open home. A weak reference identifies the
//! exact immutable publication without retaining any rows or snapshot pins.
//! Historical selections and speculative overlays still resolve independently.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use worth_authz::{Audience, Authorizer, FactReader, PrincipalStatus, RebacPolicy};
use worth_value::Timestamp;

use super::{posture_lanes, upcoming, AuthorityPosture, ReadView, ViewFacts};
use crate::commit::DbRoot;
use crate::constraints::Resolved;
use crate::git::CommitNode;
use crate::rows::{RowCursor, RowKey, Scope, SystemCluster};
use crate::Error;

#[derive(Default)]
pub struct AccessCache {
    slot: Mutex<Option<Seed>>,
    resolutions: AtomicU64,
}

struct Seed {
    root: Weak<DbRoot>,
    audience: Audience,
    until: Option<Timestamp>,
    facts: Arc<Resolved>,
    posture: Option<AuthorityPosture>,
}

impl Seed {
    fn covers(&self, root: &Arc<DbRoot>, audience: Audience) -> bool {
        // The weak pointer prevents address reuse. The root fixes every
        // branch head, including its relation tree, and the home rows.
        self.root
            .upgrade()
            .is_some_and(|held| Arc::ptr_eq(&held, root))
            && self.audience.as_of(audience.at()) == audience
            && self.audience.at() <= audience.at()
            && self.until.is_none_or(|end| audience.at() < end)
    }
}

impl AccessCache {
    /// Pinning and refencing ask for the same digest. Its only time input
    /// is the grant boundaries of the very lanes used by next_boundary.
    /// Never hold the slot lock across a page read. A concurrent replacement
    /// can receive the result only if it covers this exact snapshot and time.
    pub fn posture_window(
        &self,
        root: &Arc<DbRoot>,
        policy: &RebacPolicy,
        audience: Audience,
        head: &CommitNode,
    ) -> Result<(AuthorityPosture, Option<Timestamp>), Error> {
        if let Ok(slot) = self.slot.lock()
            && let Some(seed) = slot.as_ref()
            && seed.covers(root, audience)
            && let Some(posture) = seed.posture
        {
            return Ok((posture, seed.until));
        }
        let (posture, reached) = posture_lanes(root, policy, audience, head)?;
        let until = upcoming(root.authority.of(&root.home_rows)?, &reached, audience.at());
        if let Ok(mut slot) = self.slot.lock()
            && let Some(seed) = slot.as_mut()
            && seed.covers(root, audience)
        {
            // A seed can predate the first digest request. Never serve
            // that digest to a pin from an earlier grant window.
            seed.audience = audience;
            seed.until = until;
            seed.posture = Some(posture);
        }
        Ok((posture, until))
    }

    pub fn resolutions(&self) -> u64 {
        self.resolutions.load(Ordering::Relaxed)
    }
}

impl ReadView {
    pub(super) fn head_facts<'a>(
        &self,
        home: &'a RowCursor<'a>,
        head: &'a RowCursor<'a>,
    ) -> Result<ViewFacts<'a>, Error> {
        let root = &self.root;
        let rows = &self.head.snapshot.rows;
        let facts = ViewFacts::new(home, head);
        let Some(cache) = &self.access else {
            return Ok(facts);
        };
        if let Ok(slot) = cache.slot.lock()
            && let Some(seed) = slot.as_ref()
            && seed.covers(root, self.audience)
        {
            return Ok(facts.with_resolved(seed.facts.clone()));
        }

        // The summary is optional. An unavailable proof must never turn
        // into a voucher, nor make an unrelated cold page a read dependency.
        let Ok(lanes) = root.authority.of(&root.home_rows) else {
            return Ok(facts);
        };
        let principal = self.audience.principal();
        let status = facts.principal_status(principal);
        facts.settle()?;
        cache.resolutions.fetch_add(1, Ordering::Relaxed);
        let mut subjects = std::collections::BTreeSet::from([principal]);
        if status == PrincipalStatus::Active {
            // The authorizer's own resolution, budget included, so a seeded
            // read refuses exactly where an unseeded one would.
            subjects.extend(
                Authorizer::new(&facts, self.schema.policy())
                    .with_membership_closure(root.membership.of(&root.home_rows)?)
                    .groups_of(principal)?,
            );
        }
        let edges = RowKey::cluster_range(Scope::Branch, SystemCluster::RelationOut.id());
        let partition_only = !lanes.has_entity_grants()
            && (self.schema.policy().inheriting().is_empty()
                || rows.range_stamp(&edges).is_ok_and(|stamp| stamp.count == 0));
        let resolved = Arc::new(Resolved {
            principal,
            status,
            subjects: Arc::new(subjects),
            partition_only,
        });
        if let Ok(mut slot) = cache.slot.lock() {
            *slot = Some(Seed {
                root: Arc::downgrade(root),
                audience: self.audience,
                // Resolved holds only root-dependent facts. Every grant
                // decision still uses the requesting audience's instant.
                until: None,
                facts: resolved.clone(),
                posture: None,
            });
        }
        Ok(facts.with_resolved(resolved))
    }
}
