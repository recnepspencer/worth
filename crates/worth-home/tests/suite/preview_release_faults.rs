//! An action preview whose reader rests on what the commit itself makes is
//! judged on what the commit would settle on the moved head. A refusal
//! there releases nothing. Damage met there is told as damage: it says
//! nothing about the reader's authority.

use worth_authz::{Ability, FieldPolicy, Grant, GrantTarget, RebacPolicy, Rights};
use worth_home::{Home, ReleaseFence};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{AspectDecl, Error, Schema, MAIN};
use worth_store::{Error as StoreError, RamDisk, RamMedia, SharedCachePool, StorageBudgetEnvelope};
use worth_value::Value;

use super::classes::Class;
use super::fixture::{clock, config, open, principal, text, SCOPE};

const ITEM: TableId = TableId::new(30);
const NOTE: SchemaAspectId = SchemaAspectId::new(1);
const OWNED: Class = Class {
    child: ITEM,
    owner: TableId::new(36),
    via: 36,
};
const PAGES: &str = "pages/slots.dat";
/// The note the action reads, found by its bytes in the page file.
const READ: &str = "the note this action read";

fn schema() -> Schema {
    let builder = Schema::builder()
        .table(ITEM)
        .table(OWNED.owner)
        .policy(OWNED.inherited(RebacPolicy::new()));
    OWNED
        .declare(builder)
        .aspect(AspectDecl::field(NOTE, ITEM, FieldPolicy::Open))
        .build()
        .unwrap()
}

/// A reopened home whose notes outgrow its page cache several times.
struct World {
    disk: RamDisk,
    home: Home,
    rows: Vec<EntityId>,
}

impl World {
    fn new() -> Self {
        let disk = RamDisk::new();
        let home = open(&disk, schema(), &clock());
        let reader = principal(1);
        let (rows, _) = home
            .act(MAIN, |tx| {
                let mut rows = (0..600)
                    .map(|_| OWNED.create(tx, 0, SCOPE))
                    .collect::<Result<Vec<_>, _>>()?;
                rows.sort();
                for (at, row) in rows.iter().enumerate() {
                    let note = if at == 300 { READ } else { &"-".repeat(500) };
                    tx.put(*row, NOTE, vec![text(note)])?;
                }
                tx.set_principal(reader, true)?;
                tx.grant(&Grant::allow(
                    EntityId::new(TableId::new(91), 1, 0),
                    reader,
                    Rights::of(&[Ability::Read]),
                    GrantTarget::Entity(OWNED.owner_of(0)),
                ))?;
                Ok(rows)
            })
            .unwrap();
        home.checkpoint().unwrap();
        drop(home);
        let budget = StorageBudgetEnvelope::new(64 << 10, 16 << 10, 16 << 10, 1 << 20).unwrap();
        let config = config(&clock()).cache_pool(SharedCachePool::new(budget));
        let home = Home::open(RamMedia::new(&disk), schema(), config)
            .unwrap()
            .0;
        Self { disk, home, rows }
    }

    fn read_row(&self) -> EntityId {
        self.rows[300]
    }

    fn note(&self, row: EntityId) -> Result<Option<Vec<Value>>, Error> {
        let (fields, _) = self.home.act(MAIN, |tx| tx.get(row, NOTE))?;
        Ok(fields.map(|fields| fields.to_vec()))
    }

    fn write(&self, row: EntityId) {
        self.home
            .act(MAIN, |tx| tx.put(row, NOTE, vec![text("moved")]))
            .unwrap();
    }

    /// Reads enough other notes to evict the read row's page, then rots it.
    fn rot_read_row(&self) {
        for row in self.rows.iter().filter(|row| **row != self.read_row()) {
            self.note(*row).unwrap();
        }
        let pages = self.disk.contents(PAGES).unwrap();
        for (at, bytes) in pages.windows(READ.len()).enumerate() {
            if bytes == READ.as_bytes() {
                assert!(self.disk.corrupt(PAGES, at, &[pages[at] ^ 1]));
            }
        }
        let read = self.note(self.read_row());
        assert!(corrupt(&read), "{read:?}");
    }

    /// The note of an item only the previewed action makes, as its reader is
    /// answered when `meanwhile` runs before release.
    fn released(&self, meanwhile: impl FnOnce()) -> Result<Option<Value>, Error> {
        let mut tx = self.home.begin(MAIN, None).unwrap();
        let read = tx.get(self.read_row(), NOTE).unwrap();
        assert_eq!(read.as_deref(), Some([text(READ)].as_slice()));
        let made = OWNED.create(&mut tx, 0, SCOPE).unwrap();
        tx.put(made, NOTE, vec![text("made")]).unwrap();
        let preview = self.home.preview_commit(tx).unwrap();
        let view = preview.view(principal(1)).unwrap();
        let fence = ReleaseFence::Settled(&preview, &[&view], &[]);
        self.home.release_after(fence, None, || {
            let row = view.get(made, NOTE)?.unwrap();
            meanwhile();
            Ok(row.fields()[0].value().cloned())
        })
    }
}

fn corrupt<T>(answer: &Result<T, Error>) -> bool {
    matches!(answer, Err(Error::Store(StoreError::Corrupt { .. })))
}

#[test]
fn a_preview_that_still_settles_on_a_moved_head_releases_its_answer() {
    let world = World::new();
    let answer = world.released(|| world.write(world.rows[0]));
    assert_eq!(answer, Ok(Some(text("made"))));
}

#[test]
fn a_preview_the_moved_head_refuses_releases_nothing() {
    let world = World::new();
    let answer = world.released(|| world.write(world.read_row()));
    assert_eq!(answer, Err(Error::ReleaseUnavailable));
}

#[test]
fn a_page_rotted_under_a_preview_is_told_as_storage_corruption_at_release() {
    let world = World::new();
    let answer = world.released(|| {
        world.write(world.rows[0]);
        world.rot_read_row();
    });
    assert!(corrupt(&answer), "{answer:?}");
}
