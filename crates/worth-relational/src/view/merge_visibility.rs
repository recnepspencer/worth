//! Disclosure of a proposed merge across its two pinned views.
use super::{DisclosedLookup, ReadView};
use crate::commit::{DisputePair, Tx};
use crate::naming::{is_lineage_row, LineageSource, Record};
use crate::rows::{ClusterSpec, DerivedDispute, RowKey, PRESENCE};
use crate::Error;
use std::collections::BTreeSet;
impl ReadView {
    /// A lineage key encodes a digest. Only the holders of the records
    /// themselves and the split choices they disclose can reveal the conflict.
    pub fn lineage_visible(
        key: &RowKey,
        views: &[&ReadView],
        subtree: bool,
    ) -> Result<bool, Error> {
        let mut found = false;
        for mut view in views.iter().copied() {
            let Some(row) = view.rows().get(key)? else {
                continue;
            };
            let record = Record::decode(row.cell())?;
            if !view.visible(&record)? {
                return Ok(false);
            }
            // A conflict chooses an entire subtree. For the ordinary list
            // of changed keys each row is already visited independently.
            let mut seen = BTreeSet::new();
            let mut pending = record.successors;
            while let Some(name) = pending.pop() {
                if !seen.insert(name) {
                    continue;
                }
                let Some(child) = view.record(name)? else {
                    return Ok(false);
                };
                if !view.visible(&child)? {
                    return Ok(false);
                }
                if subtree {
                    pending.extend(child.successors);
                }
            }
            found = true;
        }
        Ok(found)
    }
    /// Every endpoint where it stands, including both ends of an edge. A
    /// delete has no row on one side. Whole-row choices need the whole shape.
    pub fn merge_choice_visible(views: &[&ReadView], key: &RowKey) -> Result<bool, Error> {
        if is_lineage_row(key) {
            return Self::lineage_visible(key, views, true);
        }
        let endpoints = ClusterSpec::of(key)?.endpoints.of(key);
        if endpoints == [None, None] {
            return Ok(false);
        }
        for entity in endpoints.into_iter().flatten() {
            let mut stands = false;
            for view in views {
                if view.rows().placement(entity)?.is_none() {
                    continue;
                }
                stands = true;
                let observed = view.disclose(|disclosure| {
                    let DisclosedLookup::Visible(at) = view.locate_in(entity, disclosure)? else {
                        return Ok(false);
                    };
                    if key.bundled() && key.aspect() != PRESENCE {
                        if !view.schema().pick_disclosed(
                            view.rows(),
                            disclosure,
                            entity,
                            key.aspect(),
                        )? {
                            return Ok(false);
                        }
                        view.schema()
                            .aspect(key.aspect())?
                            .observed_by(disclosure, at.row())
                            .map_err(Error::from)
                    } else {
                        Ok(view
                            .schema()
                            .all_picks_disclosed(view.rows(), disclosure, entity)?
                            && view
                                .schema()
                                .observes_subject(disclosure, at.row())?
                                .is_some())
                    }
                })?;
                if !observed {
                    return Ok(false);
                }
            }
            if !stands {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

impl DisputePair {
    /// Every side on which the output or an alternative stands must
    /// disclose it, including the output's folded input policy.
    fn visible(&self, views: &[&ReadView]) -> Result<bool, Error> {
        let output = RowKey::new(crate::rows::Scope::Branch, 0, self.subject, self.output);
        let [a, b] = self.rows;
        Ok(ReadView::merge_choice_visible(views, &output)?
            && ReadView::merge_choice_visible(views, &crate::rows::out_key(a, self.relation, b))?)
    }
}

impl DerivedDispute {
    pub fn visible(&self, views: &[&ReadView]) -> Result<bool, Error> {
        DisputePair {
            subject: self.subject,
            output: self.output,
            relation: self.relation,
            rows: self.rows,
        }
        .visible(views)
    }
}

impl Tx {
    /// A landing must disclose all disputes, including those whose
    /// historical answers could not be compared.
    pub fn require_disclosed_disputes(&self, views: [&ReadView; 2]) -> Result<(), Error> {
        for (pair, _) in self.unreadable_disputes() {
            if !pair.visible(&views)? {
                return Err(Error::ReleaseUnavailable);
            }
        }
        for dispute in self.derived_conflicts() {
            if !dispute.visible(&views)? {
                return Err(Error::ReleaseUnavailable);
            }
        }
        Ok(())
    }

    /// Both kinds of direction require the same output and endpoint disclosure.
    /// A pair exclusive to one head still blocks projection when visible.
    pub fn preview_disputes(
        &self,
        views: Option<[&ReadView; 2]>,
    ) -> Result<(Vec<DerivedDispute>, bool), Error> {
        for (pair, fault) in self.unreadable_disputes() {
            if let Some(views) = views
                && !pair.visible(&views)?
            {
                continue;
            }
            return Err(Error::Store((**fault).clone()));
        }
        let Some(views) = views else {
            return Ok((
                self.derived_conflicts().to_vec(),
                !self.blocked_disputes().is_empty(),
            ));
        };
        let mut choices = Vec::new();
        for &dispute in self.derived_conflicts() {
            if dispute.visible(&views)? {
                choices.push(dispute);
            }
        }
        for pair in self.blocked_disputes() {
            if pair.visible(&views)? {
                return Ok((choices, true));
            }
        }
        Ok((choices, false))
    }
}

impl crate::git::Resolutions {
    /// An earlier choice does not outlive the reader's authority.
    pub fn require_disclosed(&self, views: [&ReadView; 2]) -> Result<(), Error> {
        for dispute in self.derived.keys() {
            if !dispute.visible(&views)? {
                return Err(Error::MergePlanChanged);
            }
        }
        Ok(())
    }
}

impl ReadView {
    /// Recheck the exact dispute against the current views before accepting
    /// an answer. Use the same lowered manual rule as merge escalation.
    pub fn admit_merge_choices(
        &self,
        source: &Self,
        rows: &[&crate::git::MergeConflict],
        derived: Option<&crate::rows::DerivedDispute>,
    ) -> Result<(), Error> {
        use worth_authz::{Ability, GrantTarget};
        let views = [self, source];
        if let Some(dispute) = derived
            && !dispute.visible(&views)?
        {
            return Err(Error::MergePlanChanged);
        }
        for row in rows {
            if !Self::merge_choice_visible(&views, &row.row_key())? {
                return Err(Error::MergePlanChanged);
            }
            if row.kind() == crate::git::ConflictKind::Manual
                && let Some(id) = self
                    .schema()
                    .aspect(row.aspect())?
                    .manual_rule()
                    .and_then(|rule| rule.resolution_ability())
            {
                let ability = Ability::Custom(id);
                if !self.permits_acting(ability, GrantTarget::Entity(row.entity()))? {
                    return Err(worth_authz::Error::RowsOutOfReach {
                        ability,
                        branch: self.branch(),
                        unreachable: 1,
                    }
                    .into());
                }
            }
        }
        Ok(())
    }
}
