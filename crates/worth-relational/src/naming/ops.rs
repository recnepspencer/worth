//! The lineage operations on one transaction's rows: births under the
//! three-way re-minting law, holder amendments, splits and merges under an
//! explicit posture, and retirement. Each keeps the holder index in step
//! with the records and leaves a posture check the commit settles.

use worth_authz::{Audience, RowRef};
use worth_id::ScopeKey;
use worth_value::PersistentNameId;

use super::name::{Discriminator, Grammar, NameHolder, RelationEdge};
use super::posture::PostureCheck;
use super::record::{held_by, holder_key, lineage_key, LineageOp, NameState, Record};
use crate::rows::{locate, Draft, NameHolderRow};
use crate::schema::Schema;
use crate::Error;

/// How a birth landed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Birth {
    /// The name never existed on the branch.
    Fresh,
    /// Retired earlier in the same commit and reminted: the name simply
    /// continues, possibly on a new holder.
    Preserved,
    /// Retired by an earlier commit and reminted: the same lineage row is
    /// restored, on the holder it recorded.
    Restored,
}

/// One transaction's naming state.
pub(crate) struct Naming<'a> {
    pub(crate) schema: &'a Schema,
    pub(crate) rows: &'a mut Draft,
    /// The branch clock the commit lands at.
    pub(crate) clock: u64,
    pub(crate) audience: Option<Audience>,
    pub(crate) authored_edge: &'a mut dyn FnMut(RelationEdge),
    pub(crate) visible: &'a mut dyn FnMut(&mut Draft, Audience, RowRef) -> Result<bool, Error>,
    pub(crate) checks: &'a mut Vec<PostureCheck>,
}

impl Naming<'_> {
    pub(crate) fn read(&mut self, name: PersistentNameId) -> Result<Option<Record>, Error> {
        self.rows
            .get(&lineage_key(name))?
            .map(|cell| Record::decode(&cell))
            .transpose()
    }

    pub(crate) fn record(&mut self, name: PersistentNameId) -> Result<Record, Error> {
        self.read(name)?.ok_or(Error::UnknownName(name))
    }

    /// `name`'s record and the holder it lives on; a retired name refuses.
    pub(crate) fn live(&mut self, name: PersistentNameId) -> Result<(Record, NameHolder), Error> {
        let record = self.record(name)?;
        let NameState::Live { holder } = record.state else {
            return Err(Error::Naming("the name is retired, split or merged away"));
        };
        Ok((record, holder))
    }

    /// Writes `record`, noting the scopes its holder (or last holder) is
    /// placed in now.
    pub(crate) fn write(&mut self, record: &Record) -> Result<(), Error> {
        let mut record = record.clone();
        self.place(&mut record)?;
        self.rows.put(lineage_key(record.name), record.cell())
    }

    fn place(&mut self, record: &mut Record) -> Result<(), Error> {
        if let Some(scopes) = self.placed(record.state.holder())? {
            record.scopes = scopes;
        }
        Ok(())
    }

    /// The scopes of `holder`'s entities, when every one of them exists.
    fn placed(&mut self, holder: NameHolder) -> Result<Option<Vec<ScopeKey>>, Error> {
        let entities = holder.entities();
        let mut scopes = Vec::with_capacity(entities.len());
        for entity in entities {
            match locate(self.rows, entity)? {
                Some(placement) => scopes.push(placement.scope),
                None => return Ok(None),
            }
        }
        Ok((!scopes.is_empty()).then_some(scopes))
    }

    /// Retires the live name `holder` holds, as the holder goes away, and
    /// drops its index row.
    pub(crate) fn orphan(&mut self, holder: NameHolder) -> Result<(), Error> {
        let Some(key) = holder_key(holder) else {
            return Ok(());
        };
        let Some(cell) = self.rows.get(&key)? else {
            return Ok(());
        };
        let mut record = self.record(NameHolderRow::decode(&cell)?.name)?;
        // This release follows the holder's own removal. Only explicit
        // claims and releases count as naming an edge in the action.
        if record.state == (NameState::Live { holder }) {
            record.retire(LineageOp::Retire, self.clock);
            self.write(&record)?;
        }
        self.rows.delete(key)
    }

    /// Points `holder`'s index row at `name`, refusing a holder that
    /// already holds another live name.
    pub(super) fn hold(&mut self, holder: NameHolder, name: PersistentNameId) -> Result<(), Error> {
        self.check_holder(holder, name)?;
        self.claim(holder, name)
    }

    fn check_holder(&mut self, holder: NameHolder, name: PersistentNameId) -> Result<(), Error> {
        if held_by(self.rows, holder)?.is_some_and(|other| other != name) {
            return Err(Error::Naming("the holder already holds another live name"));
        }
        Ok(())
    }

    fn claim(&mut self, holder: NameHolder, name: PersistentNameId) -> Result<(), Error> {
        if let Some(key) = holder_key(holder) {
            if let NameHolder::Relation(edge) = holder {
                (self.authored_edge)(edge);
            }
            self.rows.put(key, NameHolderRow { name }.cell())?;
        }
        Ok(())
    }

    /// Clears `holder`'s index row if it still points at `name`.
    pub(super) fn release(
        &mut self,
        holder: NameHolder,
        name: PersistentNameId,
    ) -> Result<(), Error> {
        let Some(key) = holder_key(holder) else {
            return Ok(());
        };
        match self.rows.get(&key)? {
            Some(cell) if NameHolderRow::decode(&cell)?.name == name => {
                if let NameHolder::Relation(edge) = holder {
                    (self.authored_edge)(edge);
                }
                self.rows.delete(key)
            }
            _ => Ok(()),
        }
    }

    /// Births `new` (a live record whose name its grammar mints) under the
    /// three-way law: a still-live name is a duplicate birth; one retired
    /// in this commit is preserved; one an earlier commit retired is
    /// restored into its lineage row, on its recorded holder.
    pub(crate) fn birth(&mut self, mut new: Record) -> Result<Birth, Error> {
        let birth = self.prepare_birth(&mut new)?;
        self.install_birth(&new)?;
        Ok(birth)
    }

    /// A guessed occurrence grants no authority to see a prior holder.
    /// Retired names retain their last placement. A group is disclosed
    /// through any visible live member, as in the public read view.
    pub(crate) fn require_disclosed(&mut self, old: &Record) -> Result<(), Error> {
        // Trusted actions have no audience. In particular, reviving a
        // dissolved group does not require a surviving former member.
        let Some(reader) = self.audience else {
            return Ok(());
        };
        if old.state.holder() == NameHolder::Group {
            for name in &old.members {
                if let Some(member) = self.read(*name)?
                    && member.state.is_live()
                    && self.holder_visible(reader, &member)?
                {
                    return Ok(());
                }
            }
        } else if self.holder_visible(reader, old)? {
            return Ok(());
        }
        Err(Error::UnknownName(old.name))
    }

    fn holder_visible(&mut self, reader: Audience, record: &Record) -> Result<bool, Error> {
        let holder = record.state.holder();
        let scopes = if record.state.is_live() {
            let Some(scopes) = self.placed(holder)? else {
                return Ok(false);
            };
            scopes
        } else {
            record.scopes.clone()
        };
        let entities = holder.entities();
        if entities.len() != scopes.len() {
            return Ok(false);
        }
        for (entity, scope) in entities.into_iter().zip(scopes) {
            if !(self.visible)(self.rows, reader, RowRef::new(entity, scope))? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// All reads, including both destination keys, precede publication.
    /// A typed split prepares every child before installing any of them.
    pub(super) fn prepare_birth(&mut self, new: &mut Record) -> Result<Birth, Error> {
        let holder = new.state.holder();
        self.place(new)?;
        self.check_holder(holder, new.name)?;
        let Some(old) = self.read(new.name)? else {
            return Ok(Birth::Fresh);
        };
        self.require_disclosed(&old)?;
        if self.schema.scheme(new.scheme)?.entity_table().is_some()
            && (matches!(new.discriminator, Discriminator::Typed(_)) || !old.successors.is_empty())
        {
            // Replaying a root birth must not make a split parent live
            // alongside the children that consumed it.
            return Err(Error::Naming(
                "a typed split needs fresh names and consumes its parent",
            ));
        }
        let last_holder = match old.state {
            NameState::Live { holder: first } => {
                return Err(Error::DuplicateBirth {
                    identity: new.name,
                    first: Box::new(first),
                    second: Box::new(holder),
                });
            }
            NameState::Retired { last_holder } => last_holder,
        };
        let committed = self.rows.get_committed(&lineage_key(new.name))?;
        let restored = match committed {
            Some(cell) => !Record::decode(&cell)?.state.is_live(),
            None => false,
        };
        if restored && holder != last_holder {
            return Err(Error::Naming(
                "a restored name returns to the holder it recorded",
            ));
        }
        new.op = if restored {
            LineageOp::Restore
        } else {
            // Continuing a detached name explicitly releases its old edge,
            // even though orphan already removed the index during cleanup.
            if let NameHolder::Relation(edge) = last_holder {
                (self.authored_edge)(edge);
            }
            LineageOp::Preserve
        };
        (new.successors, new.retired) = (old.successors, old.retired);
        Ok(if restored {
            Birth::Restored
        } else {
            Birth::Preserved
        })
    }

    /// Both puts use the point dependencies recorded by `prepare_birth`.
    pub(super) fn install_birth(&mut self, new: &Record) -> Result<(), Error> {
        self.claim(new.state.holder(), new.name)?;
        self.rows.put(lineage_key(new.name), new.cell())
    }

    /// A fresh live record of `kind`, minted from `grammar`.
    pub(crate) fn born(grammar: &Grammar<'_>, holder: NameHolder) -> Record {
        Record {
            name: grammar.mint(),
            kind: grammar.kind,
            op: if grammar.parents.is_empty() {
                LineageOp::Create
            } else {
                LineageOp::Split
            },
            state: NameState::Live { holder },
            scheme: grammar.scheme,
            occurrence: *grammar.occurrence,
            roles: grammar.roles.to_vec(),
            discriminator: grammar.discriminator.clone(),
            parents: grammar.parents.to_vec(),
            successors: Vec::new(),
            retired: 0,
            members: Vec::new(),
            anchor: None,
            scopes: Vec::new(),
        }
    }

    /// Moves a live name to `holder`.
    pub(crate) fn preserve(
        &mut self,
        name: PersistentNameId,
        holder: NameHolder,
    ) -> Result<(), Error> {
        let (mut record, prior) = self.live(name)?;
        self.release(prior, name)?;
        (record.op, record.state) = (LineageOp::Preserve, NameState::Live { holder });
        self.write(&record)?;
        self.hold(holder, name)
    }

    pub(crate) fn retire(&mut self, name: PersistentNameId) -> Result<(), Error> {
        let (mut record, holder) = self.live(name)?;
        self.retire_record(&mut record, holder, LineageOp::Retire, &[])
    }

    /// Retires `record`, live on `holder`, and drops its index row.
    pub(super) fn retire_record(
        &mut self,
        record: &mut Record,
        holder: NameHolder,
        op: LineageOp,
        successors: &[PersistentNameId],
    ) -> Result<(), Error> {
        self.place(record)?;
        self.release(holder, record.name)?;
        record.retire(op, self.clock);
        record.successors.extend_from_slice(successors);
        self.rows.put(lineage_key(record.name), record.cell())
    }

    /// Merges live names into one held by `holder`: into `keeper`'s
    /// identity when one is named, else into a newly minted name.
    pub(crate) fn merge(
        &mut self,
        names: &[PersistentNameId],
        keeper: Option<PersistentNameId>,
        holder: NameHolder,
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
        let merged = match keeper {
            Some(keeper) if parents.contains(&keeper) => keeper,
            Some(keeper) => return Err(Error::InvalidMergeKeeper { keeper }),
            None => Grammar {
                kind: first.kind,
                scheme: first.scheme,
                occurrence: &first.occurrence,
                roles: &first.roles,
                parents: &parents,
                discriminator: Discriminator::Finite(0),
            }
            .mint(),
        };
        let kept = keeper.is_some();
        for (mut record, held) in records.iter().filter(|(r, _)| r.name != merged).cloned() {
            self.retire_record(&mut record, held, LineageOp::Merge, &[merged])?;
        }
        if kept {
            let (mut keeper, held) = self.live(merged)?;
            self.release(held, merged)?;
            (keeper.op, keeper.state) = (LineageOp::Merge, NameState::Live { holder });
            self.write(&keeper)?;
            self.hold(holder, merged)?;
        } else {
            let mut new = Self::born(
                &Grammar {
                    kind: first.kind,
                    scheme: first.scheme,
                    occurrence: &first.occurrence,
                    roles: &first.roles,
                    parents: &parents,
                    discriminator: Discriminator::Finite(0),
                },
                holder,
            );
            new.op = LineageOp::Merge;
            self.birth(new)?;
        }
        self.checks.push(PostureCheck {
            identity: merged,
            keep: kept.then_some(holder),
            prior,
            results: vec![holder],
        });
        Ok(merged)
    }
}
