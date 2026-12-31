//! What a solid commit costs the log and the page store. Twin homes make
//! the same commits; one derives 64 B shells, the other the full sweep
//! and wrap cut. The full home's commits log under 4 KiB each, and each
//! checkpoint dirties at most the twin's pages plus two for the parts
//! tree leaf and two for the commit's derived delta: no shell reaches a
//! page. The absolute bound, read from the checkpoint's own page graph
//! with no twin, is the court's `solid_page_spans`: every body such a
//! checkpoint adds, the parts tree leaf and the derived delta included,
//! spans at most two pages.

use worth_query_open::{Media, RamDisk, RamMedia};

use super::program::{
    config, edit, principal, sized, sweep, wrap_cut, Parts, SweepFeature, WrapCutFeature, ENGINEER,
    SWEEP, WRAP_CUT,
};

/// A page slot's bytes.
const SLOT: usize = 4096;
/// The most a solid commit may log.
const LOGGED: u64 = 4096;
/// The pages a solid commit may dirty past its twin's: two of the parts
/// tree leaf and two of the derived delta.
const HEADROOM: usize = 4;

/// The bytes of every WAL segment on `disk`.
pub(super) fn logged(disk: &RamDisk) -> u64 {
    let media = RamMedia::new(disk);
    let names = media.list("wal").unwrap();
    let sizes = names.iter().map(|name| {
        let path = format!("wal/{name}");
        media.stat(&path).unwrap().unwrap()
    });
    sizes.sum()
}

fn slots(disk: &RamDisk) -> Vec<u8> {
    disk.contents("pages/slots.dat").unwrap_or_default()
}

/// The page slots whose bytes differ between `before` and `after`.
fn dirtied(before: &[u8], after: &[u8]) -> usize {
    let blank = [0; SLOT];
    let slot = |bytes: &[u8], at: usize| bytes.chunks(SLOT).nth(at).unwrap_or(&blank).to_vec();
    let count = before.len().max(after.len()).div_ceil(SLOT);
    (0..count)
        .filter(|&at| slot(before, at) != slot(after, at))
        .count()
}

/// What each step of the same solid commits costs a home deriving
/// shells of `sweep_len` and `cut_len` bytes: (logged bytes, pages dirtied
/// by the checkpoint after it).
fn costs(sweep_len: usize, cut_len: usize) -> Vec<(u64, usize)> {
    let disk = RamDisk::new();
    let builder = worth_query_open::HomeBuilder::<Parts>::new(RamMedia::new(&disk), config());
    let (home, _) = sized(builder, sweep_len, cut_len).open().unwrap();
    let session = home
        .session(principal(&home, "engineer", ENGINEER))
        .unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    let mut costs = Vec::new();
    let mut measure = |step: &mut dyn FnMut()| {
        let (pages, log) = (slots(&disk), logged(&disk));
        step();
        let wrote = logged(&disk) - log;
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        costs.push((wrote, dirtied(&pages, &slots(&disk))));
    };
    let (mut cut, mut part) = (None, None);
    measure(&mut || cut = Some(edit(&session, |d| d.insert(wrap_cut("cut", 34))).unwrap()));
    measure(&mut || part = Some(edit(&session, |d| d.insert(sweep("sweep"))).unwrap()));
    let (cut, part) = (cut.unwrap(), part.unwrap());
    measure(&mut || edit(&session, |d| d.set(cut, WrapCutFeature::REVISION, 1)).unwrap());
    measure(&mut || edit(&session, |d| d.set(part, SweepFeature::REVISION, 1)).unwrap());
    costs
}

#[test]
fn a_solid_commit_logs_under_four_kibibytes_and_dirties_its_twins_pages() {
    let short = costs(64, 64);
    let full = costs(SWEEP, WRAP_CUT);
    for (step, ((logged, pages), (twin_logged, twin_pages))) in full.iter().zip(&short).enumerate()
    {
        assert!(*logged < LOGGED, "step {step}: {full:?} vs {short:?}");
        assert!(*twin_logged < LOGGED, "step {step}: {short:?}");
        assert!(
            *pages <= twin_pages + HEADROOM,
            "step {step}: {full:?} vs {short:?}"
        );
    }
}
