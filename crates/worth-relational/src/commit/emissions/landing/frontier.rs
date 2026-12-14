//! The walk from the names a landing seeded to what the target made of them.
use super::{Error, Landing, LineageOp, NameHolder, NameState, Naming, Record};
use std::collections::BTreeSet;

impl Landing<'_> {
    pub(super) fn walk(&mut self, n: &mut Naming<'_>) -> Result<(), Error> {
        let mut seen = BTreeSet::new();
        while let Some(name) = self.pending.pop() {
            if self.from.drafted.landed.contains(&name) || !seen.insert(name) {
                continue;
            }
            (self.pending).extend(self.absorbed.get(&name).into_iter().flatten());
            let mut record = self.record(name)?;
            if self.fallen.contains(&name) {
                record.retire(LineageOp::Retire, n.clock);
            } else if !record.state.is_live() {
                self.landed.ended.insert(name);
            }
            if record.owner != Some(self.owner) {
                return Err(Error::Naming("different emitted owner"));
            }
            let prior = Self::prior(n, name)?;
            match &prior {
                None => self.pending.extend(&record.parents),
                Some(prior) => {
                    let kept = self.keepers.contains_key(&name);
                    if !kept && prior.matches_landing(record.clone()) {
                        continue;
                    }
                    if prior.owner != record.owner || !prior.successors.is_empty() {
                        return Err(Error::Naming("divergent emitted lineage"));
                    }
                }
            }
            self.pending.extend(&record.successors);
            let prior = prior.map(|prior| (prior.state, prior.scopes));
            if record.state.is_live() {
                self.stand(n, record, prior.map(|(state, _)| state))?;
            } else {
                if let Some((NameState::Live { holder }, scopes)) = prior {
                    self.release(holder)?;
                    n.orphan(holder)?;
                    // The row is gone, so keep where the target last placed it.
                    record.scopes = scopes;
                }
                record.retired = n.clock;
                n.write(&record)?;
            }
        }
        Ok(())
    }

    /// Takes the name of a departing row.
    fn release(&mut self, holder: NameHolder) -> Result<(), Error> {
        if holder.entities().iter().any(|id| self.departed.remove(id)) {
            return Ok(());
        }
        Err(Error::Naming("divergent emitted lineage"))
    }

    /// Gives a row here the name `record` holds in the draft.
    fn stand(
        &mut self,
        n: &mut Naming<'_>,
        mut record: Record,
        prior: Option<NameState>,
    ) -> Result<(), Error> {
        let keeper = self.keepers.get(&record.name).copied();
        let next = keeper.map_or(record.state.holder(), NameHolder::Entity);
        if n.placed(next)?.is_none() {
            return Err(Error::Naming("missing emitted successor"));
        }
        let (name, mut from) = (record.name, next);
        record.state = NameState::Live { holder: next };
        match prior {
            None => drop(n.birth(record)?),
            // It returns where it was last, and a merge then moves it.
            Some(NameState::Retired { last_holder }) => {
                if keeper.is_some() {
                    from = last_holder;
                    record.state = NameState::Live { holder: from };
                }
                n.revive(record)?;
            }
            Some(NameState::Live { holder }) if holder == next => {}
            Some(NameState::Live { holder }) => {
                self.release(holder)?;
                from = holder;
                if keeper.is_none() {
                    n.orphan(holder)?;
                    n.revive(record)?;
                }
            }
        }
        if keeper.is_some() {
            n.keep(name, vec![from], next)?;
        }
        self.landed.rows.extend(next.entities());
        Ok(())
    }
}
