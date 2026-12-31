use super::*;
use worth_query_host::SnapshotRead;

const LEAN_MODEL: &str =
    include_str!("../../../../../proofs/lean/RelationalSignal/PostCheckpointEquivalence.lean");

fn definition(name: &str) -> &'static str {
    let start = LEAN_MODEL
        .find(&format!("def {name}"))
        .unwrap_or_else(|| panic!("missing Lean def {name}"));
    let block = LEAN_MODEL[start..].split("\n\n").next().unwrap();
    block.split(":=").nth(1).unwrap()
}

fn naturals(text: &str) -> Vec<u64> {
    let digits = text.split(|c: char| !c.is_ascii_digit());
    digits.filter_map(|n| n.parse().ok()).collect()
}

fn part(at: f64, load: i64) -> EquivPart {
    EquivPart {
        area: box_at(at, 0.0, 0.0, 1.0),
        load,
        cost: 1,
        doubled: 0,
    }
}

/// The parts of the model's three rows, each row settled by two parts that
/// meet: witnessed by scope A, by A and B, and by B.
struct Parts {
    /// Row 1, whose load the commit edits.
    edited: EntityRef<EquivPart>,
    /// Row 2's part of scope A, and the two of scope B that trade places
    /// inside the region it reads.
    leaving: EntityRef<EquivPart>,
    entering: EntityRef<EquivPart>,
    all: Vec<EntityRef<EquivPart>>,
}

const FAR: f64 = 900.0;

/// `sampleHead`: rows of 10, 20 and 30.
fn seed(session: &Session<EquivProgram>) -> Parts {
    let placed = [
        (SCOPE_A, 0.0, 4),
        (SCOPE_A, 0.0, 6),
        (SCOPE_A, 100.0, 8),
        (SCOPE_B, 100.0, 12),
        (SCOPE_B, FAR, 14),
        (SCOPE_B, 200.0, 10),
        (SCOPE_B, 200.0, 20),
    ];
    let inserted = session.act(Run::fresh(session.principal(), EquivEdit {}), |d, _| {
        let insert = |(scope, at, load)| d.in_scope(scope).insert(part(at, load));
        placed
            .into_iter()
            .map(insert)
            .collect::<Result<Vec<_>, _>>()
    });
    let all = inserted.and_then(Acted::executed).unwrap().0;
    Parts {
        edited: all[0],
        leaving: all[3],
        entering: all[4],
        all,
    }
}

/// `sampleDelta`: one row edit, and one crossing of the region the second
/// row's reader had probed. No field that reader read of its own changes.
fn commit(session: &Session<EquivProgram>, parts: &Parts) {
    let edited = session.act(Run::fresh(session.principal(), EquivEdit {}), |d, _| {
        d.set(parts.edited, EquivPart::LOAD, 5)?;
        let away = box_at(FAR + 50.0, 0.0, 0.0, 1.0);
        d.set(parts.leaving, EquivPart::AREA, away)?;
        let there = box_at(100.0, 0.0, 0.0, 1.0);
        d.set(parts.entering, EquivPart::AREA, there)
    });
    edited.and_then(Acted::executed).unwrap();
}

/// The settled rows `session` is shown, by combined load.
fn shown(session: &Session<EquivProgram>, parts: &Parts) -> Vec<u64> {
    let pin = session.pin().unwrap();
    let mut rows = BTreeMap::new();
    for &part in &parts.all {
        for row in pin
            .pairs_of::<CheckClash>(part)
            .unwrap()
            .complete()
            .unwrap()
        {
            let load = present(row.value(EquivClash::COMBINED_LOAD).unwrap());
            rows.insert(row.id().id(), u64::try_from(load).unwrap());
        }
    }
    let mut loads: Vec<_> = rows.into_values().collect();
    loads.sort_unstable();
    loads
}

fn scans(home: &Home<EquivProgram>) -> u64 {
    let stats = worth_query_ops::OpsHome::new(home)
        .diagnostics()
        .settlement_stats::<QuadLoad>(None);
    stats.unwrap().settlement.footprint_directory_scans
}

#[test]
fn post_checkpoint_equivalence_matches_lean_vector() {
    let open = |disk: &RamDisk| open_equiv(disk, Arc::default(), Arc::default());
    let mut settled = Vec::new();
    for reopen in [false, true] {
        let disk = RamDisk::new();
        let mut home = open(&disk);
        let (admin, session) = grant_user(&home, "admin", OWNER, &[SCOPE_A, SCOPE_B]);
        let (reader, _) = grant_user(&home, "scope_a_reader", &[Ability::Read], &[SCOPE_A]);
        let parts = seed(&session);
        assert_eq!(shown(&session, &parts), [10, 20, 30]);
        drop(session);
        if reopen {
            worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
            home.close().unwrap();
            drop(home);
            home = open(&disk);
        }
        let before = scans(&home);
        let session = home.session(admin).unwrap();
        commit(&session, &parts);
        let scanned = scans(&home) - before;
        let reader = home.session(reader).unwrap();
        settled.push((shown(&reader, &parts), shown(&session, &parts), scanned));
    }
    let [(warm_a, warm, warm_scans), (cold_a, cold, cold_scans)] = &settled[..] else {
        panic!("a warm and a reopened home")
    };
    let counted = |rows: &[u64]| rows.len() as u64;
    let observed = vec![
        warm[0],
        warm[1],
        *warm_scans,
        cold[0],
        cold[1],
        *cold_scans,
        counted(warm_a),
        counted(cold_a),
        counted(cold),
    ];
    assert_eq!(observed, naturals(definition("checkpointEquivVector")));
    let lists = definition("disclosedValueVector").split('[').skip(2);
    let expected: Vec<_> = lists.map(naturals).collect();
    let disclosed = [warm_a, cold_a, warm, cold].map(Clone::clone).to_vec();
    assert_eq!(disclosed, expected);
}
