//! Merges join names into one that is minted, or into one of them, whose
//! record then stays on the holder the merge gives it.

use worth_value::PersistentNameId;

use super::name::{Discriminator, Grammar, NameHolder};
use super::ops::Naming;
use super::posture::PostureCheck;
use super::record::{LineageOp, NameState};
use crate::Error;

impl Naming<'_> {
    /// Merges live names into one held by `holder`: into `keeper`'s
    /// identity when one is named, else into a newly minted name.
    pub(crate) fn merge(
        &mut self,
        names: &[PersistentNameId],
        keeper: Option<PersistentNameId>,
        holder: NameHolder,
        origin: Option<&super::MergeOrigin>,
    ) -> Result<PersistentNameId, Error> {
        let mut parents = names.to_vec();
        parents.sort_unstable();
        parents.dedup();
        let mut records = Vec::with_capacity(parents.len());
        for parent in &parents {
            records.push(self.live(*parent)?);
        }
        let (first, _) = records
            .first()
            .ok_or(Error::Naming("a merge needs a name"))?;
        if records.iter().any(|(record, _)| record.kind != first.kind) {
            return Err(Error::Naming("a merge joins names of one kind"));
        }
        let prior: Vec<NameHolder> = records.iter().map(|(_, holder)| *holder).collect();
        let grammar = Grammar {
            kind: first.kind,
            scheme: first.scheme,
            occurrence: &first.occurrence,
            roles: &first.roles,
            parents: &parents,
            discriminator: Discriminator::Finite(0),
        };
        let merged = match keeper {
            Some(keeper) if parents.contains(&keeper) => keeper,
            Some(keeper) => return Err(Error::InvalidMergeKeeper { keeper }),
            None => grammar.mint(),
        };
        for (mut record, held) in records.iter().filter(|(r, _)| r.name != merged).cloned() {
            self.retire_record(&mut record, held, LineageOp::Merge, &[merged])?;
        }
        if keeper.is_some() {
            self.keep(merged, prior, holder)?;
        } else {
            let mut new = Self::born(&grammar, holder);
            new.op = LineageOp::Merge;
            new.origin = origin.cloned().map(super::EmittedOrigin::Merge);
            self.birth(new)?;
            self.checks.push(PostureCheck {
                identity: merged,
                keep: None,
                prior,
                results: vec![holder],
            });
        }
        Ok(merged)
    }

    /// Continues the live `name` on `holder` as the merge of what it
    /// absorbed, whose names the caller retires into it.
    pub(crate) fn keep(
        &mut self,
        name: PersistentNameId,
        prior: Vec<NameHolder>,
        holder: NameHolder,
    ) -> Result<(), Error> {
        let (mut keeper, held) = self.live(name)?;
        self.release(held, name)?;
        (keeper.op, keeper.state) = (LineageOp::Merge, NameState::Live { holder });
        self.write(&keeper)?;
        self.hold(holder, name)?;
        self.checks.push(PostureCheck {
            identity: name,
            keep: Some(holder),
            prior,
            results: vec![holder],
        });
        Ok(())
    }
}
