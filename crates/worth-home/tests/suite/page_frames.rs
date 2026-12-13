//! Every page a body is written to carries the frame tag and the S.5.1
//! security header, each overflow chunk of a body too large for one page
//! included: a chunk naming a header this build does not open, or framed
//! as something else, is refused as corrupt, never read as plaintext. A
//! copy of a page graph refuses one nested deeper than any checkpoint
//! writes rather than exhaust its stack.

use std::cell::Cell;
use std::sync::Arc;

use worth_authz::{Ability, DisclosedField};
use worth_home::{Home, HomeConfig};
use worth_id::{EntityId, HomeId};
use worth_relational::{Error, MAIN};
use worth_store::{PageRef, PagedNodeStore, RamDisk, RamMedia, Store, StoreConfig};
use worth_value::Value;

use super::fixture::{admit, clock, config, label, principal, schema, LABEL, SCOPE};

/// The frame tag of an overflow chunk page.
const CHUNK: u8 = 2;
/// A label too long for one page, so its leaf spills into chunks.
const LONG: usize = 3 * 4096;

/// A checkpointed home whose one label needs overflow chunks, readable by
/// the reader it answers.
fn long_label() -> (RamDisk, EntityId, EntityId) {
    let disk = RamDisk::new();
    let home = Home::open(RamMedia::new(&disk), schema(), config(&clock()))
        .unwrap()
        .0;
    let reader = principal(1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let node = home
        .act(MAIN, |tx| Ok(label(tx, &"x".repeat(LONG), 1)))
        .unwrap()
        .0;
    home.checkpoint().unwrap();
    (disk, node, reader)
}

/// What a test does to each overflow chunk page: its store, bytes and links.
type Forge<'a> = &'a dyn Fn(&PagedNodeStore, &mut Vec<u8>, &mut Vec<PageRef>);

/// `page` and everything it reaches written again, with `forge` applied
/// to each page.
pub(super) fn rewritten(pages: &PagedNodeStore, page: PageRef, forge: Forge<'_>) -> PageRef {
    let mut links: Vec<PageRef> = (pages.children(page).unwrap().into_iter())
        .map(|link| rewritten(pages, link, forge))
        .collect();
    let mut bytes = pages.read(page).unwrap().to_vec();
    forge(pages, &mut bytes, &mut links);
    pages.write(&bytes, &links).unwrap()
}

/// The checkpoint on `disk` rewritten with `forge` applied to every
/// overflow chunk, reopened; answers how many chunks it forged.
fn reopened_with(disk: &RamDisk, forge: Forge<'_>) -> (Home, usize) {
    let forged = Cell::new(0);
    {
        let config = StoreConfig::new(HomeId::from_bytes([9; 16]));
        let (store, recovery) = Store::open(RamMedia::new(disk), config).unwrap();
        let pages = store.pages();
        let top = rewritten(pages, recovery.roots()[0], &|pages, bytes, links| {
            if bytes.first() == Some(&CHUNK) {
                forged.set(forged.get() + 1);
                forge(pages, bytes, links);
            }
        });
        store.checkpoint(&[top], store.last_lsn()).unwrap();
    }
    let home = Home::open(RamMedia::new(disk), schema(), config(&clock()));
    (home.unwrap().0, forged.get())
}

/// Whether the reader reads the long label back whole.
fn read(home: &Home, node: EntityId, reader: EntityId) -> Result<bool, Error> {
    let row = home.view(MAIN, reader, None)?.get(node, LABEL)?;
    let name = row
        .as_ref()
        .and_then(|row| row.field(0))
        .and_then(DisclosedField::value);
    Ok(name == Some(&Value::text("x".repeat(LONG))))
}

#[test]
fn an_overflow_chunk_naming_a_header_this_build_does_not_open_is_refused() {
    let (disk, node, reader) = long_label();
    let (home, chunks) = reopened_with(&disk, &|_, _, _| ());
    assert!(chunks > 1, "the long label spilled into {chunks} chunks");
    assert!(read(&home, node, reader).unwrap(), "rewritten as it was");
    drop(home);
    // The key scope, the key version, the tenant, the authenticity class,
    // and the frame tag itself.
    for at in [1, 2, 6, 7, 0] {
        let (disk, node, reader) = long_label();
        let (home, _) = reopened_with(&disk, &|_, bytes, _| bytes[at] ^= 1);
        let refused = read(&home, node, reader);
        assert!(
            matches!(refused, Err(Error::Corrupt(_))),
            "byte {at}: {refused:?}"
        );
    }
}

/// A chain of `depth` pages, each linking the next.
fn chain(pages: &PagedNodeStore, depth: usize) -> PageRef {
    (1..depth).fold(pages.write(b"end", &[]).unwrap(), |below, _| {
        pages.write(b"link", &[below]).unwrap()
    })
}

/// An environment fork of the long-label home whose first chunk also
/// links a chain of `depth` pages: ordinary reads ignore a chunk's links,
/// but a copy follows them.
fn forked_over_chain(depth: usize) -> Result<Home, Error> {
    let (disk, node, reader) = long_label();
    let linked = Cell::new(false);
    let (home, _) = reopened_with(&disk, &|pages, _, links| {
        if !linked.replace(true) {
            links.push(chain(pages, depth));
        }
    });
    assert!(read(&home, node, reader).unwrap());
    let config = HomeConfig::new(HomeId::from_bytes([8; 16]), clock());
    let forked = home.environment_fork(Arc::new(RamMedia::new(&RamDisk::new())), config);
    forked.map(|(home, _)| home)
}

#[test]
fn a_copy_refuses_a_page_graph_deeper_than_any_checkpoint_writes() {
    forked_over_chain(900).expect("a deep but bounded graph copies");
    let refused = forked_over_chain(1_100).map(|_| ());
    assert!(
        matches!(refused, Err(Error::Corrupt(reason)) if reason.contains("deeper")),
        "{refused:?}"
    );
}

#[test]
fn backup_inspection_refuses_extra_links_on_overflow_chunks() {
    use worth_store::{BackupArchive, BackupRequest, DirectoryMode, RecoveryLimits};

    let (disk, node, reader) = long_label();
    let (home, _) = reopened_with(&disk, &|pages, bytes, links| {
        links.push(pages.write(bytes, &[]).unwrap());
    });
    assert!(read(&home, node, reader).unwrap());
    let limits = RecoveryLimits::default();
    let request = BackupRequest {
        attempt: [1; 32],
        deployment: [2; 32],
        limits,
    };
    let mut archive = BackupArchive::on_media(
        Arc::new(RamMedia::new(&RamDisk::new())),
        DirectoryMode::CreateOnly,
    )
    .unwrap();
    let receipt = home.backup(&mut archive, request, [3; 32]).unwrap();
    drop(home);
    let base = archive.verify(receipt.id, limits).unwrap();
    assert_eq!(
        worth_home::inspect_checkpoint(
            &base,
            receipt.cut.home,
            request.deployment,
            [3; 32],
            &schema(),
            limits,
        ),
        Err(Error::Corrupt("unexpected page chunk links"))
    );
}
