//! Random work on branches, tags, records and held readers, swept as it
//! goes. The oracle never asks the collector what it traced: it records what
//! each version showed when it was made, and who can still name it.

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::DisclosedOptional;
use worth_home::{DeleteNote, Home, HomeRecords, MergeOptions};
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{Error, ReadView, Resolutions, Side, MAIN};
use worth_store::{BlobId, RamDisk};

use super::super::fixture::unbounded_work;
use super::super::fixture::{clock, open, principal, LABEL, NODE};
use super::{cell, fork, home, row, schema, send, sweep, READER};

/// What one version showed, and the commits it came from.
struct Version {
    parents: Vec<CommitId>,
    blobs: BTreeSet<BlobId>,
}

type Records = BTreeMap<EntityId, BlobId>;

struct World {
    home: Home,
    seed: u64,
    written: BTreeMap<BlobId, Vec<u8>>,
    versions: BTreeMap<CommitId, Version>,
    tags: BTreeMap<EntityId, CommitId>,
    records: Records,
    sent: BTreeSet<BlobId>,
    views: Vec<ReadView>,
    held_records: Vec<(HomeRecords, Records)>,
    done: BTreeMap<&'static str, usize>,
}

fn shown(view: &ReadView) -> BTreeSet<BlobId> {
    let nodes = view.entities(NODE, None).unwrap();
    let rows = view.fields_many(&nodes, &[LABEL]).unwrap();
    assert_eq!(rows.len(), nodes.len());
    rows.iter()
        .flat_map(|(_, fields)| fields)
        .flat_map(|field| match field {
            DisclosedOptional::Present(cell) => cell.iter(),
            other => panic!("the reader may read every label: {other:?}"),
        })
        .map(|value| BlobId::from_bytes(value.held_blob().unwrap().content_digest()))
        .collect()
}

impl World {
    fn new(disk: &RamDisk, seed: u64) -> Self {
        let mut world = Self {
            home: home(disk),
            seed,
            written: BTreeMap::new(),
            versions: BTreeMap::new(),
            tags: BTreeMap::new(),
            records: Records::new(),
            sent: BTreeSet::new(),
            views: Vec::new(),
            held_records: Vec::new(),
            done: BTreeMap::new(),
        };
        world.note(MAIN, Vec::new());
        world
    }

    fn pick(&mut self, below: usize) -> usize {
        self.seed = self
            .seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        usize::try_from(self.seed >> 33).unwrap() % below
    }

    fn count(&mut self, what: &'static str) {
        *self.done.entry(what).or_default() += 1;
    }

    fn blob(&mut self) -> BlobId {
        let bytes = (self.written.len() as u64).to_be_bytes().to_vec();
        let id = self.home.blobs().put(&bytes).unwrap();
        self.written.insert(id, bytes);
        id
    }

    fn branch(&mut self) -> BranchId {
        let branches = self.home.branches().unwrap();
        branches[self.pick(branches.len())].id()
    }

    fn head(&self, branch: BranchId) -> CommitId {
        self.home.branch(branch).unwrap().head()
    }

    fn view(&self, branch: BranchId, at: Option<CommitId>) -> Result<ReadView, Error> {
        self.home.view(branch, principal(READER), at)
    }

    /// Records what `branch` shows at its head, if no version did before.
    fn note(&mut self, branch: BranchId, parents: Vec<CommitId>) {
        let blobs = shown(&self.view(branch, None).unwrap());
        self.versions
            .entry(self.head(branch))
            .or_insert(Version { parents, blobs });
    }

    fn write(&mut self, branch: BranchId) {
        let before = self.head(branch);
        let nodes = self.view(branch, None).unwrap();
        let nodes = nodes.entities(NODE, None).unwrap();
        let old = (!nodes.is_empty()).then(|| nodes[self.pick(nodes.len())]);
        let (what, done) = match (old, self.pick(4)) {
            (Some(node), 0) => (
                "delete",
                self.home.act(branch, |tx| tx.delete(node)).map(drop),
            ),
            (Some(node), 1 | 2) => {
                let id = self.blob();
                let put = self.home.act(branch, |tx| tx.put(node, LABEL, cell(id)));
                ("overwrite", put.map(drop))
            }
            _ => {
                let id = self.blob();
                let made = self.home.act(branch, |tx| row(tx, id));
                ("create", made.map(drop))
            }
        };
        done.unwrap();
        self.note(branch, vec![before]);
        self.count(what);
    }

    fn merge(&mut self) {
        let (into, from) = (self.branch(), self.branch());
        let (before, source) = (self.head(into), self.head(from));
        if into == from {
            return;
        }
        let side = [Side::Source, Side::Target][self.pick(2)];
        let found = self
            .home
            .preview_merge(into, from, &Resolutions::new(), &unbounded_work());
        let mut options = MergeOptions::default();
        for conflict in &found.unwrap().conflicts {
            options.resolutions.choose(conflict, side);
        }
        self.home.merge_branch(into, from, &options, None).unwrap();
        self.note(into, vec![before, source]);
        self.count("merge");
    }

    fn rewind(&mut self) {
        let branch = self.branch();
        let (what, moved) = match self.pick(3) {
            0 => (
                "redo",
                self.home
                    .expected_head(branch)
                    .and_then(|head| self.home.redo(&head, &head, None)),
            ),
            _ => (
                "undo",
                self.home
                    .undo(&self.home.expected_head(branch).unwrap(), None),
            ),
        };
        match moved {
            Ok(_) => self.count(what),
            Err(Error::NothingToUndo | Error::NothingToRedo) => {}
            Err(other) => panic!("{what}: {other:?}"),
        }
    }

    fn tag(&mut self) {
        let branch = self.branch();
        let tag = EntityId::new(NODE, 1 + self.pick(2) as u64, 0);
        let head = self.head(branch);
        let expected = self.tags.insert(tag, head);
        self.home
            .tag_frontier_expected(tag, expected, head)
            .unwrap();
        self.count("tag");
    }

    fn record(&mut self) {
        let key = EntityId::new(NODE, self.pick(3) as u64, 0);
        if self.records.contains_key(&key) && self.pick(2) == 0 {
            self.home.act(MAIN, |tx| tx.delete_record(key)).unwrap();
            self.records.remove(&key);
        } else {
            let id = self.blob();
            self.home
                .act(MAIN, |tx| tx.put_record(key, cell(id)))
                .unwrap();
            self.records.insert(key, id);
        }
        self.count("record");
    }

    fn hold(&mut self) {
        match self.pick(4) {
            0 => {
                let branch = self.branch();
                let readable = Vec::from_iter(self.readable(branch));
                let at = readable[self.pick(readable.len())];
                self.views.push(self.view(branch, Some(at)).unwrap());
                self.count("view");
            }
            1 => {
                let records = self.home.home_records().unwrap();
                self.held_records.push((records, self.records.clone()));
                self.count("held records");
            }
            2 => drop(self.views.pop()),
            _ => drop(self.held_records.pop()),
        }
    }

    fn step(&mut self) {
        let branch = self.branch();
        match self.pick(16) {
            0..=4 => self.write(branch),
            5 if self.home.branches().unwrap().len() < 5 => {
                fork(&self.home, branch);
                self.count("fork");
            }
            6 if branch != MAIN => {
                self.home
                    .delete_branch(branch, None, DeleteNote::None)
                    .unwrap();
                self.count("branch deleted");
            }
            7 | 8 => self.merge(),
            9..=11 => self.rewind(),
            12 => self.tag(),
            13 => self.record(),
            14 => self.hold(),
            _ => {
                let (id, before) = (self.blob(), self.head(MAIN));
                if self.pick(2) == 0 {
                    self.home
                        .act(MAIN, |tx| {
                            tx.enqueue_effect(send(id));
                            Ok(())
                        })
                        .unwrap();
                    self.note(MAIN, vec![before]);
                    self.sent.insert(id);
                    self.count("effect");
                }
            }
        }
    }

    /// `tips` and everything they came from.
    fn history(&self, tips: impl IntoIterator<Item = CommitId>) -> BTreeSet<CommitId> {
        let (mut seen, mut next) = (BTreeSet::new(), Vec::from_iter(tips));
        while let Some(commit) = next.pop() {
            if seen.insert(commit) {
                next.extend(&self.versions[&commit].parents);
            }
        }
        seen
    }

    /// The versions `branch` can show: its head's, and what it undid.
    fn readable(&self, branch: BranchId) -> BTreeSet<CommitId> {
        let branch = self.home.branch(branch).unwrap();
        let tips = [Some(branch.head()), branch.redo_tip()];
        self.history(tips.into_iter().flatten())
    }

    fn intact(&self, ids: &BTreeSet<BlobId>) {
        for id in ids {
            assert_eq!(self.home.blobs().read_all(*id).unwrap(), self.written[id]);
        }
    }

    /// Sweeps, then reads every version through every reader that has one.
    fn sweep_and_walk(&mut self) {
        let before = self.home.blobs().blob_ids().len();
        sweep(&self.home);
        let mut needed = self.sent.clone();
        needed.extend(self.records.values());
        let mut named: BTreeSet<_> = self.tags.values().copied().collect();
        for (records, as_held) in &self.held_records {
            for (key, id) in as_held {
                assert_eq!(records.get(*key).unwrap(), Some(cell(*id)));
                needed.insert(*id);
            }
        }
        for branch in self.home.branches().unwrap() {
            let readable = self.readable(branch.id());
            for (commit, version) in &self.versions {
                match self.view(branch.id(), Some(*commit)) {
                    Ok(view) => {
                        assert!(readable.contains(commit));
                        assert_eq!(shown(&view), version.blobs);
                        self.intact(&version.blobs);
                    }
                    Err(refused) => {
                        assert_eq!(refused, Error::UnknownCommit(*commit));
                        assert!(!readable.contains(commit));
                    }
                }
            }
            named.extend(readable);
        }
        for view in &self.views {
            for commit in self.history([view.commit()]) {
                let blobs = shown(&view.revision(commit).unwrap());
                assert_eq!(blobs, self.versions[&commit].blobs);
                self.intact(&blobs);
                named.insert(commit);
            }
        }
        for commit in self.history(named) {
            needed.extend(&self.versions[&commit].blobs);
        }
        self.intact(&needed);
        let left = BTreeSet::from_iter(self.home.blobs().blob_ids());
        assert_eq!(left, needed, "collection left what nothing can ask for");
        if left.len() < before {
            self.count("collected");
        }
    }
}

#[test]
fn every_version_a_home_can_show_still_reads_after_collection() {
    let mut done: BTreeMap<&str, usize> = BTreeMap::new();
    for seed in 1..=24 {
        let disk = RamDisk::new();
        let mut world = World::new(&disk, seed);
        for _ in 0..5 {
            for _ in 0..16 {
                world.step();
            }
            world.sweep_and_walk();
        }
        world.views.clear();
        world.held_records.clear();
        world.home.close().unwrap();
        disk.crash();
        world.home = open(&disk, schema(), &clock());
        world.sweep_and_walk();
        for (what, times) in world.done {
            *done.entry(what).or_default() += times;
        }
    }
    let expected = [
        "branch deleted",
        "collected",
        "create",
        "delete",
        "effect",
        "fork",
        "held records",
        "merge",
        "overwrite",
        "record",
        "redo",
        "tag",
        "undo",
        "view",
    ];
    assert_eq!(Vec::from_iter(done.keys().copied()), expected, "{done:?}");
}
