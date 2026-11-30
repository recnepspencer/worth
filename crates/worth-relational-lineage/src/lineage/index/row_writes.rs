//! Journaled index writes and the reverse bindings they replace.
use crate::contracts::history::data::coordinates::CommitId;
use crate::contracts::lineage::data::name_resolution::PersistentNameKey;

use super::journal::IngestionJournal;
use super::{
    HolderEpochs, LineageHolder, NameEntry, PersistentNameBranchIndex, PersistentNameIndexDenial,
};

impl PersistentNameBranchIndex {
    /// Mutable access to an existing entry, journaled before first change.
    pub(super) fn entry_mut(
        &mut self,
        key: PersistentNameKey,
        commit: CommitId,
        journal: &mut IngestionJournal,
    ) -> Result<&mut NameEntry, PersistentNameIndexDenial> {
        self.name_for_write(key, commit, journal)?.ok_or(
            PersistentNameIndexDenial::InvalidTransition {
                name: key,
                detail: "a mutated name has no entry",
            },
        )
    }

    pub(super) fn insert_entry(
        &mut self,
        key: PersistentNameKey,
        commit: CommitId,
        entry: NameEntry,
        journal: &mut IngestionJournal,
    ) -> Result<(), PersistentNameIndexDenial> {
        if self.names.contains_key(&key)? {
            return Err(PersistentNameIndexDenial::DuplicateBirth { name: key });
        }
        journal.save_name(key, commit, &self.names);
        if self.names.hidden().is_some() {
            self.name_for_write(key, commit, journal)?;
        }
        self.names.insert(key, entry);
        Ok(())
    }

    fn name_for_write(
        &mut self,
        key: PersistentNameKey,
        commit: CommitId,
        journal: &mut IngestionJournal,
    ) -> Result<Option<&mut NameEntry>, PersistentNameIndexDenial> {
        journal.save_name(key, commit, &self.names);
        let reverse = &mut self.lineage_names;
        Ok(self.names.get_mut_projected_with(
            &key,
            NameEntry::duplicate_for_branch_fork,
            |row, hidden| {
                for lineage in row.lineages_bound_at_hidden(hidden) {
                    journal.lineage_names.hide(lineage, reverse);
                }
            },
        )?)
    }

    pub(super) fn holder_for_write(
        &mut self,
        holder: LineageHolder,
        journal: &mut IngestionJournal,
    ) -> Result<Option<&mut HolderEpochs>, PersistentNameIndexDenial> {
        journal.save_holder_lineages(holder, &self.holder_lineages);
        let reverse = &mut self.lineage_holders;
        Ok(self
            .holder_lineages
            .get_mut_projected_with(&holder, Clone::clone, |row, hidden| {
                for lineage in row.lineages_bound_at_hidden(hidden) {
                    journal.lineage_holders.hide(lineage, reverse);
                }
            })?)
    }
}
