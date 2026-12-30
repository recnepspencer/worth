//! Both split alphabets feed the same lineage transition. Typed splits
//! validate every input and reserve every fresh name before releasing the
//! parent, even when an action catches a refusal and continues.

use std::collections::BTreeSet;

use worth_id::EntityId;
use worth_value::{PersistentNameId, WorthBinaryValue};

use super::name::{Discriminator, Grammar, NameHolder};
use super::ops::Naming;
use super::posture::{PostureCheck, SplitPosture};
use super::record::{LineageOp, NameState, Record};
use crate::Error;

impl Record {
    /// Birth and restoration identify a side by exactly the same grammar.
    pub(crate) fn split_grammar(&self, discriminator: Discriminator) -> Grammar<'_> {
        Grammar {
            kind: self.kind,
            scheme: self.scheme,
            occurrence: &self.occurrence,
            roles: &self.roles,
            parents: std::slice::from_ref(&self.name),
            discriminator,
        }
    }
}

impl Naming<'_> {
    pub(crate) fn split_entity<D: WorthBinaryValue + Eq>(
        &mut self,
        parent: Record,
        role: u16,
        parts: &[(&D, EntityId)],
    ) -> Result<Vec<PersistentNameId>, Error> {
        let prior = parent.state.holder();
        let scheme = self.schema.scheme(parent.scheme)?;
        if parts.len() < 2 {
            return Err(Error::Naming("a split needs at least two parts"));
        }
        let mut labels = BTreeSet::new();
        let mut holders = BTreeSet::from([prior]);
        let mut inputs = Vec::with_capacity(parts.len());
        for &(value, entity) in parts {
            let side = scheme.label(role, value)?.into_key();
            if !labels.insert(side.column.clone()) {
                return Err(Error::Naming("a split repeats a discriminator"));
            }
            let holder = NameHolder::Entity(entity);
            if !holders.insert(holder) {
                return Err(Error::Naming("a split needs distinct, unnamed new holders"));
            }
            inputs.push((Discriminator::Typed(side), holder));
        }
        self.split(parent, SplitPosture::MintNew, &inputs, None)
    }

    /// Splits a live name into `parts` (discriminator and holder each).
    /// Answers the parts' names in order; under `KeepParent` the kept part
    /// is the parent's own name.
    pub(crate) fn split(
        &mut self,
        mut parent: Record,
        posture: SplitPosture,
        parts: &[(Discriminator, NameHolder)],
        origin: Option<&super::SplitOrigin>,
    ) -> Result<Vec<PersistentNameId>, Error> {
        let name = parent.name;
        let prior = parent.state.holder();
        let typed = self.schema.scheme(parent.scheme)?.entity_table().is_some();
        // The kept part's position and holder.
        let keep = match posture {
            SplitPosture::KeepParent { keep } => match parts.get(keep) {
                Some((_, holder)) => Some((keep, *holder)),
                None => return Err(Error::Naming("the kept part is not one of the parts")),
            },
            SplitPosture::MintNew => None,
        };
        let mut names = Vec::with_capacity(parts.len());
        let mut minted = Vec::new();
        let mut children = Vec::new();
        if !typed && keep.is_none() {
            self.release(prior, name)?;
        }
        for (at, (discriminator, holder)) in parts.iter().enumerate() {
            if keep.is_some_and(|(kept, _)| kept == at) {
                names.push(name);
                continue;
            }
            let grammar = parent.split_grammar(discriminator.clone());
            let mut child = Self::born(&grammar, *holder);
            child.origin = origin.cloned().map(super::EmittedOrigin::Split);
            names.push(child.name);
            minted.push(child.name);
            if typed {
                self.prepare_birth(&mut child)?;
                children.push(child);
            } else {
                self.birth(child)?;
            }
        }
        if typed {
            // A canonical successor list, independent of the returned order.
            minted.sort_unstable();
        }
        match keep {
            Some((_, kept_holder)) => {
                self.release(prior, name)?;
                parent.op = LineageOp::Split;
                parent.state = NameState::Live {
                    holder: kept_holder,
                };
                parent.successors.extend_from_slice(&minted);
                self.write(&parent)?;
                self.hold(kept_holder, name)?;
            }
            None => self.retire_record(&mut parent, prior, LineageOp::Split, &minted)?,
        }
        for child in children {
            self.install_birth(&child)?;
        }
        self.checks.push(PostureCheck {
            identity: name,
            keep: keep.map(|(_, kept_holder)| kept_holder),
            prior: vec![prior],
            results: parts.iter().map(|(_, holder)| *holder).collect(),
        });
        Ok(names)
    }
}
