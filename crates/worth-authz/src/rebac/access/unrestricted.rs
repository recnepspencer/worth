//! Whole-branch read coverage, certified from grants and declarations
//! alone.

use super::Access;
use crate::facts::{Ability, GrantTarget, Rights};

impl Access<'_> {
    /// Certify coverage without consulting any entity, placement or edge.
    /// A branch allow never supplies row rights. Conversely, any live read
    /// deny can withhold a row, even if its target has never been placed.
    pub fn has_unrestricted_read_disclosure(&self, home_records: bool, sensitive: bool) -> bool {
        let table = self.table();
        let read = table.mask(&Rights::of(&[Ability::Read, Ability::ReadSensitive]));
        let withholdable = self.authorizer.policy().withholdable();
        if !self.is_active() || !withholdable.intersect(read).is_empty() {
            return false;
        }
        let branch = self.tally(&[GrantTarget::Branch(self.audience.branch())]);
        let required = table.mask(&Rights::of(&[Ability::Enter, Ability::ReadSensitive]));
        if !branch.deny.intersect(read).is_empty()
            || !branch.effective().covers(required)
            || (home_records && !table.holds(branch.effective(), Ability::Read))
        {
            return false;
        }
        let (mut scopes, mut grants) = (Vec::new(), Vec::new());
        if !self
            .authorizer
            .facts()
            .disclosure_grants(&mut scopes, &mut grants)
        {
            return false;
        }
        let needed = if sensitive {
            read
        } else {
            table.mask(&Rights::NONE.with(Ability::Read))
        };
        // Walk the ordered grants and declarations together. One tally
        // per target, with the same live rights as a concrete row read.
        let mut scopes = scopes.into_iter();
        for group in grants.chunk_by(|a, b| a.target() == b.target()) {
            let Some(first) = group.first() else { continue };
            let target = first.target();
            let tally = self.fold_grants(target, group);
            if !tally.deny.intersect(read).is_empty() {
                return false;
            }
            if let GrantTarget::Scope(scope) = target
                && (scopes.next() != Some(scope) || !tally.allow.covers(needed))
            {
                return false;
            }
        }
        scopes.next().is_none()
    }
}
