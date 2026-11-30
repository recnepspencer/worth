//! Bounded structural-sharing diffing and counting for [`BranchGroupState`]
//! and [`SchemeGroups`].

use crate::contracts::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use crate::lineage::naming_pages::builder::PageChange;
use crate::lineage::naming_pages::store::ColdNamingStore;
use crate::lineage::naming_pages::BranchNamingRoot;
use crate::lineage::tiered::CowDiff;

use super::branch_state::BranchGroupState;
use super::scheme_groups::{each_table, SchemeGroups};

impl SchemeGroups {
    pub(crate) fn delta_len(&self) -> usize {
        let mut total = 0;
        macro_rules! step {
            ($table:ident . $side:ident) => {
                total += self.$table.$side.delta_len();
            };
        }
        each_table!(step);
        total
    }

    /// Current rows only: the applied commits count the values they replaced.
    fn count_diff_against_bounded(
        &self,
        base: &Self,
        has_cold_base: bool,
        budget: usize,
        visited: &mut usize,
    ) -> Option<usize> {
        let mut total = 0usize;
        macro_rules! step {
            ($table:ident . replaced) => {};
            ($table:ident . $side:ident) => {
                let rem = budget.saturating_sub(total);
                total += self.$table.$side.count_diff_against_bounded(
                    &base.$table.$side,
                    has_cold_base,
                    rem,
                    visited,
                )?;
                if total > budget {
                    return None;
                }
            };
        }
        each_table!(step);
        Some(total)
    }

    fn diff_encoded_against_bounded(
        &self,
        base: &Self,
        cold_base: Option<(&ColdNamingStore, &BranchNamingRoot)>,
        budget: usize,
    ) -> Result<Option<Vec<(Vec<u8>, PageChange)>>, Cause> {
        let mut out = Vec::new();
        macro_rules! step {
            ($table:ident . $side:ident) => {
                let rem = budget.saturating_sub(out.len());
                let Some(part) = self.$table.$side.diff_encoded_against_bounded(
                    &base.$table.$side,
                    cold_base,
                    rem,
                )?
                else {
                    return Ok(None);
                };
                out.extend(part);
            };
        }
        each_table!(step);
        Ok(Some(out))
    }

    fn encoded_puts_bounded(&self, budget: usize) -> Option<Vec<(Vec<u8>, PageChange)>> {
        let mut out = Vec::new();
        macro_rules! step {
            ($table:ident . $side:ident) => {
                let rem = budget.saturating_sub(out.len());
                out.extend(self.$table.$side.encoded_puts_bounded(rem)?);
            };
        }
        each_table!(step);
        Some(out)
    }

    fn encoded_tombstones_bounded(&self, budget: usize) -> Option<Vec<(Vec<u8>, PageChange)>> {
        let mut out = Vec::new();
        macro_rules! step {
            ($table:ident . $side:ident) => {
                let rem = budget.saturating_sub(out.len());
                out.extend(self.$table.$side.encoded_tombstones_bounded(rem)?);
            };
        }
        each_table!(step);
        Some(out)
    }
}

impl BranchGroupState {
    pub(crate) fn delta_len(&self) -> usize {
        self.schemes.values().map(SchemeGroups::delta_len).sum()
    }

    pub(crate) fn count_diff_against_bounded(
        &self,
        base: &Self,
        has_cold_base: bool,
        budget: usize,
        visited: &mut usize,
    ) -> Option<usize> {
        // Commits only one side applied replaced values only it holds: the
        // cheapest way to lose, so counted before any row.
        let mut total = 0usize;
        let applied = &self.history.applied;
        let (within, stats) =
            applied.visit_diff_against_with_stats(&base.history.applied, |diff| {
                total += match diff {
                    CowDiff::Set(_, replaced, None) | CowDiff::Removed(_, replaced) => *replaced,
                    CowDiff::Set(..) => 0,
                };
                total <= budget
            });
        *visited += stats.visited;
        if !within {
            return None;
        }
        for (id, scheme) in &self.schemes {
            let rem = budget.saturating_sub(total);
            match base.schemes.get(id) {
                Some(base_scheme) => {
                    let eff_cold = match (scheme.base().is_some(), base_scheme.base().is_some()) {
                        (true, true) => has_cold_base,
                        (false, false) => false,
                        _ => return None,
                    };
                    total +=
                        scheme.count_diff_against_bounded(base_scheme, eff_cold, rem, visited)?;
                }
                None => {
                    if scheme.base().is_some() || scheme.delta_len() > rem {
                        return None;
                    }
                    total += scheme.delta_len();
                }
            }
            if total > budget {
                return None;
            }
        }
        for (id, base_scheme) in &base.schemes {
            if self.schemes.contains_key(id) {
                continue;
            }
            if base_scheme.base().is_some()
                || base_scheme.delta_len() > budget.saturating_sub(total)
            {
                return None;
            }
            total += base_scheme.delta_len();
        }
        Some(total)
    }

    pub(crate) fn diff_encoded_against_bounded(
        &self,
        base: &Self,
        cold_base: Option<(&ColdNamingStore, &BranchNamingRoot)>,
        budget: usize,
    ) -> Result<Option<Vec<(Vec<u8>, PageChange)>>, Cause> {
        let mut out = Vec::new();
        for (id, scheme) in &self.schemes {
            let rem = budget.saturating_sub(out.len());
            match base.schemes.get(id) {
                Some(base_scheme) => {
                    let eff_cold = match (scheme.base().is_some(), base_scheme.base().is_some()) {
                        (true, true) => cold_base,
                        (false, false) => None,
                        _ => return Ok(None),
                    };
                    let Some(part) =
                        scheme.diff_encoded_against_bounded(base_scheme, eff_cold, rem)?
                    else {
                        return Ok(None);
                    };
                    out.extend(part);
                }
                None => {
                    if scheme.base().is_some() {
                        return Ok(None);
                    }
                    let Some(part) = scheme.encoded_puts_bounded(rem) else {
                        return Ok(None);
                    };
                    out.extend(part);
                }
            }
        }
        for (id, base_scheme) in &base.schemes {
            if self.schemes.contains_key(id) {
                continue;
            }
            if base_scheme.base().is_some() {
                return Ok(None);
            }
            let rem = budget.saturating_sub(out.len());
            let Some(part) = base_scheme.encoded_tombstones_bounded(rem) else {
                return Ok(None);
            };
            out.extend(part);
        }
        Ok(Some(out))
    }

    pub(crate) fn encoded_puts_bounded(&self, budget: usize) -> Option<Vec<(Vec<u8>, PageChange)>> {
        let mut out = Vec::new();
        for scheme in self.schemes.values() {
            if scheme.base().is_some() {
                return None;
            }
            let rem = budget.saturating_sub(out.len());
            out.extend(scheme.encoded_puts_bounded(rem)?);
        }
        Some(out)
    }
}
