//! A point tile draws the frontmost line of the settled paths it sees.
//! An unresolved projection leaves every tile of its root incomplete.
use super::changes::{edit, step};
use super::*;
use crate::suite::fixture::{grant, OWNER};
use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use std::sync::Mutex;
use worth_query_decl::{Ability, EntityId};
use worth_query_host::{GrantTarget, Session};
use worth_query_ops::OpsReadExt;

/// One tile of a root.
#[derive(Clone, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "assembly.tile")]
pub struct Tile {
    root: EntityRef<Root>,
    at: i64,
}

/// The paths of a root that were not resolved, with those of so many roots
/// that are not there. The tag tells equal questions apart.
#[derive(Clone, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "assembly.unresolved")]
pub struct Unresolved {
    root: EntityRef<Root>,
    absent: u32,
    tag: u8,
}

impl Unresolved {
    pub(super) fn of(root: EntityRef<Root>) -> Self {
        Self {
            root,
            absent: 0,
            tag: 0,
        }
    }
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "assembly.missing", question = Unresolved, output = u64, reads(PlacedPath::ROOT))]
pub struct Missing;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "assembly.hidden_lines", question = Tile, output = Option<bool>, reads(PlacedPath::ROOT))]
pub struct HiddenLines;

/// The tiles drawn, in order.
type Drawn = Arc<Mutex<Vec<i64>>>;

pub(super) fn drawing(home: HomeBuilder<Assembly>, drawn: Drawn) -> HomeBuilder<Assembly> {
    home.bind_recipe::<HiddenLines>(move |reads, tile| {
        drawn.lock().unwrap().push(tile.at);
        let probe = IndexProbe::overlapping_in(tile.root, area(tile.at))?;
        let (hits, gaps) = reads.settled::<ProjectedAreas>(&probe)?.into_parts();
        if let Some(gap) = gaps.first() {
            assert_eq!(gap.refusal::<PlacePaths>()?, Some(Unplaced::MissingPose));
            return Ok(None);
        }
        Ok(Some(!hits.is_empty()))
    })
    .bind_recipe::<Missing>(|reads, asked| {
        let missing = |root| {
            let probe = IndexProbe::overlapping_in(root, area(42))?;
            let (_, gaps) = reads.settled::<ProjectedAreas>(&probe)?.into_parts();
            Ok::<_, worth_query_host::Error>(gaps.len() as u64)
        };
        let table = asked.root.id().table();
        (1..=asked.absent.into()).try_fold(missing(asked.root)?, |sum, slot| {
            let other = EntityRef::new(EntityId::new(table, slot, 99))?;
            Ok(sum + missing(other)?)
        })
    })
}

#[test]
fn hidden_line_tiles_follow_only_visible_moves_and_report_unresolved_parts() {
    let drawn = Drawn::default();
    let home = placing(&RamDisk::new(), config(), Arc::default());
    let home = super::causal::counting(drawing(home, drawn.clone()));
    let home = home.open().unwrap().0;
    let author = principal(&home, "drafter", OWNER);
    let private = crate::suite::witnessed_rows::DENIED;
    grant(
        &home,
        ("private", author),
        OWNER,
        GrantTarget::Scope(private),
    );
    let editor = home.session(author).unwrap();
    let reader = home
        .session(principal(&home, "viewer", &[Ability::Read]))
        .unwrap();
    let (root, visible, hidden) = edit(&editor, |d| {
        let container = d.insert(Container { size: 2 })?;
        Ok((
            d.insert(Root { container })?,
            d.insert(step(container, 1))?,
            d.in_scope(private).insert(step(container, 3))?,
        ))
    });
    let line = Some(true);
    let blank = Some(false);
    let draw = |session: &Session<Assembly>| {
        let pin = session.pin().unwrap();
        let tiles = [1, 2, 3, 4].map(|at| pin.once::<HiddenLines>(Tile { root, at }).unwrap());
        (tiles, std::mem::take(&mut *drawn.lock().unwrap()))
    };
    assert_eq!(
        draw(&editor),
        ([line, blank, line, blank], vec![1, 2, 3, 4])
    );
    assert_eq!(
        draw(&reader),
        ([line, blank, blank, blank], vec![1, 2, 3, 4])
    );
    edit(&editor, |d| d.set(visible, Step::OFFSET, 2));
    assert_eq!(draw(&editor), ([blank, line, line, blank], vec![1, 2]));
    assert_eq!(draw(&reader), ([blank, line, blank, blank], vec![1, 2]));
    edit(&editor, |d| {
        d.in_scope(private).set(hidden, Step::OFFSET, 4)
    });
    assert_eq!(draw(&reader), ([blank, line, blank, blank], vec![]));
    assert_eq!(draw(&editor), ([blank, line, blank, line], vec![3, 4]));
    let branch = editor.branches().create("drawing").unwrap();
    editor.branches().switch(branch).unwrap();
    assert_eq!(draw(&editor), ([blank, line, blank, line], vec![]));
    edit(&editor, |d| d.set(visible, Step::OFFSET, -1));
    assert_eq!(draw(&editor), ([None; 4], vec![1, 2, 3, 4]));
}

#[test]
fn partitionless_coverage_survives_reopen_and_detects_a_gap_without_a_hit() {
    let disk = RamDisk::new();
    let home = open(&disk, Arc::default());
    let who = principal(&home, "drafter", EDITOR);
    let editor = home.session(who).unwrap();
    let (root, member) = edit(&editor, |d| {
        let container = d.insert(Container { size: 1 })?;
        Ok((
            d.insert(Root { container })?,
            d.insert(step(container, -1))?,
        ))
    });
    let asked = Unresolved {
        absent: 65_537,
        ..Unresolved::of(root)
    };
    let answer = home.save::<Missing>(&editor.pin().unwrap(), asked.clone());
    assert_eq!(answer.unwrap(), 1);
    let units = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats()
        .read_units;
    edit(&editor, |d| d.insert(Container { size: 2 }));
    drop(editor);
    home.close().unwrap();
    drop(home);
    let home = open(&disk, Arc::default());
    let editor = home.session(who).unwrap();
    let writes = worth_query_ops::OpsHome::new(&home).media_counters().writes;
    let pin = editor.pin().unwrap();
    let cold = || pin.once::<Missing>(asked.clone()).unwrap();
    assert_eq!(runs::<_, Missing, _>(&home, &pin, cold), (1, 0));
    assert_eq!(
        worth_query_ops::OpsHome::new(&home).media_counters().writes,
        writes
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .read_units,
        units
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .compared,
        2
    );
    // Deleting an unresolved path changes only the gap set.
    edit(&editor, |d| d.delete(member));
    let pin = editor.pin().unwrap();
    assert_eq!(pin.once::<Missing>(asked).unwrap(), 0);
}

#[test]
fn empty_coverage_tracks_gaps_only_in_its_own_partition() {
    let home = open(&RamDisk::new(), Arc::default());
    let editor = home.session(principal(&home, "drafter", EDITOR)).unwrap();
    let (root, own, other) = edit(&editor, |d| {
        let a = d.insert(Container { size: 1 })?;
        let b = d.insert(Container { size: 1 })?;
        d.insert(Root { container: b })?;
        Ok((
            d.insert(Root { container: a })?,
            d.insert(step(a, 1))?,
            d.insert(step(b, 2))?,
        ))
    });
    let read = |tag| {
        let asked = Unresolved {
            tag,
            ..Unresolved::of(root)
        };
        let pin = editor.pin().unwrap();
        runs::<_, Missing, _>(&home, &pin, || pin.once::<Missing>(asked).unwrap())
    };
    assert_eq!(read(0), (0, 1));
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats();
    edit(&editor, |d| d.set(other, Step::OFFSET, -1));
    assert_eq!(read(0), (0, 0));
    let after = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats();
    assert_eq!(
        (after.marked, after.compared),
        (before.marked, before.compared)
    );
    edit(&editor, |d| d.set(own, Step::OFFSET, -1));
    assert_eq!(read(0), (1, 1));
    // Start a second reading here so no previous complete answer can serve it.
    assert_eq!(read(1), (1, 1));
    edit(&editor, |d| d.delete(own));
    assert_eq!(read(1), (0, 1));
}

#[test]
fn the_last_of_sixty_four_steps_tracks_linked_and_local_inputs_in_either_registration_order() {
    for paths_first in [true, false] {
        let builder = worth_query_open::HomeBuilder::<Assembly>::new(
            RamMedia::new(&RamDisk::new()),
            config(),
        );
        let drawn = Drawn::default();
        let recipes = |b| causal::counting(drawing(b, drawn.clone()));
        let builder = if paths_first {
            recipes(with_paths(builder, Arc::default()))
        } else {
            with_paths(recipes(builder), Arc::default())
        };
        let home = builder.open().unwrap().0;
        let s = home.session(principal(&home, "builder", OWNER)).unwrap();
        let (root, supplier, local) = edit(&s, |d| {
            let mut container = d.insert(Container { size: 1 })?;
            let root = d.insert(Root { container })?;
            let warehouse = d.insert(Container { size: 1 })?;
            let supplier = d.insert(step(warehouse, 2))?;
            for _ in 1..64 {
                let member = d.insert(step(container, 1))?;
                let next = d.insert(Container { size: 1 })?;
                d.relate::<Inner>(member, next)?;
                container = next;
            }
            let local = d.insert(step(container, 1))?;
            d.relate::<Supply>(local, supplier)?;
            Ok((root, supplier, local))
        });
        let visible = |at| {
            s.pin()
                .unwrap()
                .once::<HiddenLines>(Tile { root, at })
                .unwrap()
        };
        assert_eq!(visible(66), Some(true));
        assert_eq!(visible(66), Some(true));
        assert_eq!(*drawn.lock().unwrap(), [66]);
        edit(&s, |d| d.set(supplier, Step::OFFSET, 3));
        assert_eq!(visible(66), Some(false));
        assert_eq!(visible(67), Some(true));
        edit(&s, |d| d.set(local, Step::OFFSET, 2));
        assert_eq!(visible(67), Some(false));
        assert_eq!(visible(68), Some(true));
    }
}
