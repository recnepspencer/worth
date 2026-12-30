//! A point tile draws the frontmost line of the settled paths it sees.
//! An unresolved projection leaves every tile of its root incomplete.
use super::*;
use crate::suite::one_job::{DemandOnce, PersistOnce};
use worth_query_host::Reading;

#[test]
fn hidden_line_tiles_follow_only_visible_moves_and_report_unresolved_parts() {
    let home = open(&RamDisk::new(), Arc::default());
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
        let ran = std::cell::RefCell::new(Vec::new());
        let tiles = [1_i64, 2, 3, 4].map(|at| {
            let mut inputs = root.id().to_le_bytes().to_vec();
            inputs.extend(at.to_le_bytes());
            let probe = IndexProbe::overlapping_in(root, area(at)).unwrap();
            pin.ask_once::<HiddenLines>(
                Reading::for_rows(&inputs, &[]).with_queries(),
                |reads, _| {
                    ran.borrow_mut().push(at);
                    let (hits, gaps) = reads.settled::<ProjectedAreas>(&probe)?.into_parts();
                    if !gaps.is_empty() {
                        assert_eq!(
                            gaps[0].refusal::<PlacePaths>().unwrap(),
                            Some(Unplaced::MissingPose)
                        );
                        return Ok(None);
                    }
                    Ok(Some(!hits.is_empty()))
                },
            )
            .unwrap()
        });
        (tiles, ran.into_inner())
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
    let reading = Reading::for_rows(b"all partitions", &[]).with_queries();
    let probe = IndexProbe::overlapping_in(root, area(42)).unwrap();
    let answer = home.save::<Missing>(&editor.pin().unwrap(), reading, |reads, _| {
        let mut missing = reads
            .settled::<ProjectedAreas>(&probe)?
            .into_parts()
            .1
            .len();
        for slot in 1..=65_537 {
            let other = EntityRef::<Root>::new(EntityId::new(root.id().table(), slot, 99))?;
            let empty = IndexProbe::overlapping_in(other, area(42))?;
            missing += reads
                .settled::<ProjectedAreas>(&empty)?
                .into_parts()
                .1
                .len();
        }
        Ok(missing as u64)
    });
    assert_eq!(answer.unwrap(), 1);
    let units = home.diagnostics().reading_stats().read_units;
    drop(editor);
    home.close().unwrap();
    drop(home);
    let home = open(&disk, Arc::default());
    let editor = home.session(who).unwrap();
    let writes = home.media_counters().writes;
    let pin = editor.pin().unwrap();
    assert_eq!(
        pin.ask_once::<Missing>(reading, |_, _| panic!("cold hit"))
            .unwrap(),
        1
    );
    assert_eq!(home.media_counters().writes, writes);
    assert_eq!(home.diagnostics().reading_stats().read_units, units);
    assert_eq!(home.diagnostics().reading_stats().compared, 2);
    // Deleting an unresolved path changes only the gap set.
    edit(&editor, |d| d.delete(member));
    assert_eq!(
        editor
            .pin()
            .unwrap()
            .ask_once::<Missing>(reading, |reads, _| {
                Ok(reads
                    .settled::<ProjectedAreas>(&probe)?
                    .into_parts()
                    .1
                    .len() as u64)
            })
            .unwrap(),
        0
    );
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
    let calls = std::cell::Cell::new(0);
    let probe = IndexProbe::overlapping_in(root, area(42)).unwrap();
    let read = |name: &[u8]| {
        editor
            .pin()
            .unwrap()
            .ask_once::<Missing>(Reading::for_rows(name, &[]).with_queries(), |reads, _| {
                calls.set(calls.get() + 1);
                Ok(reads
                    .settled::<ProjectedAreas>(&probe)?
                    .into_parts()
                    .1
                    .len() as u64)
            })
            .unwrap()
    };
    assert_eq!(read(b"partition"), 0);
    assert_eq!(calls.take(), 1);
    let before = home.diagnostics().reading_stats();
    edit(&editor, |d| d.set(other, Step::OFFSET, -1));
    assert_eq!(read(b"partition"), 0);
    let after = home.diagnostics().reading_stats();
    assert_eq!(calls.take(), 0);
    assert_eq!(
        (after.marked, after.compared),
        (before.marked, before.compared)
    );
    edit(&editor, |d| d.set(own, Step::OFFSET, -1));
    assert_eq!(read(b"partition"), 1);
    assert_eq!(calls.take(), 1);
    // Start a second reading here so no previous complete answer can serve it.
    assert_eq!(read(b"until deletion"), 1);
    assert_eq!(calls.take(), 1);
    edit(&editor, |d| d.delete(own));
    assert_eq!(read(b"until deletion"), 0);
    assert_eq!(calls.take(), 1);
}
