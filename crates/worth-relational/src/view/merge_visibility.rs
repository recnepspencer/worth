//! Disclosure of a proposed merge across its two pinned views.
use super::{DisclosedLookup, ReadView};
use crate::naming::{is_lineage_row, LineageSource, Record};
use crate::rows::{ClusterSpec, RowKey, PRESENCE};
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
    pub fn merge_choice_visible(views: [&ReadView; 2], key: &RowKey) -> Result<bool, Error> {
        if is_lineage_row(key) {
            return Self::lineage_visible(key, &views, true);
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
                        view.schema()
                            .aspect(key.aspect())?
                            .observed_by(disclosure, at.row())
                            .map_err(Error::from)
                    } else {
                        Ok(view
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
