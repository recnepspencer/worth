//! The store simulator's oracle: every record issued and acknowledged,
//! every live page with its bytes and links, the published checkpoint (and
//! one that a crash may or may not have published), and every blob the
//! simulator keeps alive.

use std::collections::{BTreeMap, BTreeSet};

use worth_store::{BlobId, Error, PageRef, Recovery, Store};

/// A page as written: its bytes and the pages it links to.
#[derive(Clone, Debug)]
pub struct PageModel {
    pub bytes: Vec<u8>,
    pub children: Vec<PageRef>,
}

/// A published checkpoint: its WAL cut, its roots, and the page table it
/// published (everything reachable from its roots or a then-live pin).
#[derive(Clone, Debug, Default)]
pub struct Published {
    pub lsn: u64,
    pub roots: Vec<PageRef>,
    pub table: BTreeMap<PageRef, PageModel>,
}

#[derive(Debug, Default)]
pub struct Model {
    /// Every payload ever handed to `commit`, by `(epoch, lsn)`.
    pub issued: BTreeMap<(u32, u64), Vec<u8>>,
    /// Records the store acknowledged as durable (or recovered once).
    pub durable: BTreeSet<(u32, u64)>,
    pub published: Published,
    /// A checkpoint a crash interrupted: published or not, never half.
    pub candidate: Option<Published>,
    /// The live page table of the running process.
    pub live: BTreeMap<PageRef, PageModel>,
    /// Pages whose media bytes the simulator damaged.
    pub damaged: BTreeSet<PageRef>,
    pub blobs: BTreeMap<BlobId, Vec<u8>>,
    pub epoch: u32,
}

impl Model {
    /// Every page reachable from `roots` in `table`.
    pub fn reach(table: &BTreeMap<PageRef, PageModel>, roots: &[PageRef]) -> BTreeSet<PageRef> {
        let mut seen = BTreeSet::new();
        let mut pending: Vec<PageRef> = roots.to_vec();
        while let Some(page) = pending.pop() {
            if seen.insert(page) {
                pending.extend(table[&page].children.iter().copied());
            }
        }
        seen
    }

    /// The page table a checkpoint over `roots` (with `pinned` roots still
    /// held) publishes, and how many live pages it retires.
    pub fn plan(
        &self,
        roots: &[PageRef],
        pinned: &[PageRef],
    ) -> (BTreeMap<PageRef, PageModel>, usize) {
        let mut keep_from = roots.to_vec();
        keep_from.extend_from_slice(pinned);
        let keep = Self::reach(&self.live, &keep_from);
        let table: BTreeMap<PageRef, PageModel> = self
            .live
            .iter()
            .filter(|(page, _)| keep.contains(page))
            .map(|(p, m)| (*p, m.clone()))
            .collect();
        let retired = self.live.len() - table.len();
        (table, retired)
    }

    /// Checks a fresh open against everything acknowledged before the
    /// crash, then adopts the recovered state as the new baseline.
    pub fn recover(&mut self, store: &Store, recovery: &Recovery) -> Result<(), Error> {
        let report = recovery.report();
        let epoch = report.epoch.get();
        assert!(
            epoch > self.epoch,
            "every open starts a fresh epoch: {epoch} after {}",
            self.epoch
        );
        self.epoch = epoch;
        let cut = report.checkpoint_lsn.get();
        let roots = sorted(recovery.roots());
        let matches =
            |published: &Published| published.lsn == cut && sorted(&published.roots) == roots;
        let pick_candidate = match &self.candidate {
            // Both checkpoints name this cut and these roots: they differ
            // only in which pinned pages they kept, which the table shows.
            // One that kept fewer published only if a page the other kept
            // is gone.
            Some(candidate) if matches(candidate) && matches(&self.published) => {
                let in_table = |p: &Published| -> Result<bool, Error> {
                    for page in p.table.keys() {
                        match store.pages().children(*page) {
                            Ok(_) => {}
                            Err(Error::PageMissing { .. } | Error::StaleGeneration { .. }) => {
                                return Ok(false);
                            }
                            Err(error) => return Err(error),
                        }
                    }
                    Ok(true)
                };
                match (in_table(candidate)?, in_table(&self.published)?) {
                    (true, false) => true,
                    (true, true) if candidate.table.len() >= self.published.table.len() => true,
                    _ => false,
                }
            }
            Some(candidate) if matches(candidate) => true,
            _ => false,
        };
        let published = std::mem::take(&mut self.published);
        let chosen = match self.candidate.take() {
            Some(candidate) if pick_candidate => candidate,
            _ => published,
        };
        assert_eq!(
            cut, chosen.lsn,
            "the recovered checkpoint is the last published one"
        );
        assert_eq!(
            sorted(recovery.roots()),
            sorted(&chosen.roots),
            "recovered checkpoint roots"
        );
        self.check_records(store, recovery, cut);
        self.live = chosen.table.clone();
        self.published = chosen;
        for page in Model::reach(&self.live, &self.published.roots.clone()) {
            self.check_page(store, page, "a checkpointed page after a cold open")?;
        }
        Ok(())
    }

    fn check_records(&mut self, store: &Store, recovery: &Recovery, cut: u64) {
        let records = recovery.records();
        let report = recovery.report();
        for (index, record) in records.iter().enumerate() {
            let lsn = record.lsn().get();
            assert_eq!(
                lsn,
                cut + 1 + index as u64,
                "recovered records are contiguous after the checkpoint"
            );
            let key = (record.stamp().epoch().get(), lsn);
            let issued = self
                .issued
                .get(&key)
                .unwrap_or_else(|| panic!("recovered a record never issued: {key:?}"));
            assert_eq!(
                record.payload(),
                issued.as_slice(),
                "record {key:?} recovered byte-for-byte"
            );
        }
        assert_eq!(
            report.recovery_cut.get(),
            cut + records.len() as u64,
            "recovery cut"
        );
        assert_eq!(
            store.last_lsn().get(),
            report.recovery_cut.get(),
            "the store resumes after the recovery cut"
        );
        for &(epoch, lsn) in &self.durable {
            if lsn <= cut {
                continue;
            }
            let record = records.get((lsn - cut - 1) as usize).unwrap_or_else(|| {
                panic!(
                    "acknowledged record ({epoch}, {lsn}) lost: recovery ended at {}",
                    report.recovery_cut.get()
                )
            });
            assert_eq!(
                record.stamp().epoch().get(),
                epoch,
                "acknowledged record ({epoch}, {lsn}) replaced"
            );
        }
        // What recovery returned is now the log's durable prefix.
        self.durable = records
            .iter()
            .map(|r| (r.stamp().epoch().get(), r.lsn().get()))
            .collect();
    }

    /// A live page reads back exactly; a damaged one fails closed.
    pub fn check_page(&self, store: &Store, page: PageRef, what: &str) -> Result<(), Error> {
        let expected = &self.live[&page];
        let children = match store.pages().children(page) {
            Ok(children) => children,
            Err(Error::Crashed) => return Err(Error::Crashed),
            Err(e) => panic!("{what}: children of {page:?}: {e}"),
        };
        assert_eq!(children, expected.children, "{what}: links of {page:?}");
        match store.pages().read(page) {
            Ok(bytes) if !self.damaged.contains(&page) => {
                assert_eq!(
                    &bytes[..],
                    expected.bytes.as_slice(),
                    "{what}: bytes of {page:?}"
                )
            }
            Ok(_) => panic!("{what}: damaged page {page:?} was served"),
            Err(Error::Corrupt { .. }) if self.damaged.contains(&page) => {}
            Err(Error::Crashed) => return Err(Error::Crashed),
            Err(error) => panic!("{what}: page {page:?} refused: {error}"),
        }
        Ok(())
    }

    /// Every kept blob reads back byte-for-byte.
    pub fn check_blobs(&self, store: &Store) -> Result<(), Error> {
        for (blob, bytes) in &self.blobs {
            assert!(store.blobs().contains(*blob)?, "kept blob {blob} is stored");
            assert_eq!(
                &store.blobs().read_all(*blob)?,
                bytes,
                "kept blob {blob} reads back"
            );
        }
        Ok(())
    }
}

fn sorted(pages: &[PageRef]) -> Vec<PageRef> {
    let mut pages = pages.to_vec();
    pages.sort();
    pages
}
