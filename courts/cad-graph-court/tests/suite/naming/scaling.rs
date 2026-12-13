//! Cost of a typed split on a cold branch.

use cad_graph_court::READER;
use worth_relational::{NameSelection, NameSpec, ResolvedName, MAIN};

/// A two-way split and its disclosed lookup touch just their own lineage
/// even with ten times the unrelated names behind cold checkpoint pages.
#[test]
fn typed_split_cost_tracks_the_parts_and_not_the_branch() {
    use cad_graph_court::{allocations_during, clock, config, reader, Allocated, SCOPE};
    use worth_home::Home;
    use worth_relational::{NamingScheme, Schema};
    use worth_store::{RamDisk, RamMedia};
    use worth_value::WorthBinaryValue;

    fn measure(count: u64) -> Allocated {
        let table = super::super::part_graph::PART;
        let scheme = NamingScheme::entity(
            "lots",
            "lots.names",
            1,
            "lots.roles",
            table,
            vec![(7, u128::FINGERPRINT)],
        );
        let id = scheme.id();
        let schema = Schema::builder()
            .table(table)
            .naming(scheme)
            .build()
            .unwrap();
        let disk = RamDisk::new();
        let open = || {
            Home::open(RamMedia::new(&disk), schema.clone(), config(&clock()))
                .unwrap()
                .0
        };
        let home = open();
        home.act(MAIN, reader).unwrap();
        let ((parent, a, b), _) = home
            .act(MAIN, |tx| {
                for n in 0..count {
                    tx.create_named(table, 0, SCOPE, &NameSpec::new(id, &n.to_le_bytes()))?;
                }
                let (_, parent, _) =
                    tx.create_named(table, 0, SCOPE, &NameSpec::new(id, b"parent"))?;
                Ok((
                    parent,
                    tx.create(table, 0, SCOPE)?,
                    tx.create(table, 0, SCOPE)?,
                ))
            })
            .unwrap();
        home.checkpoint().unwrap();
        drop(home);
        disk.crash();
        let home = open();
        allocations_during(|| {
            let (names, _) = home
                .act(MAIN, |tx| {
                    tx.split_entity(parent, id, 7, &[(&1u128, a), (&u128::MAX, b)])
                })
                .unwrap();
            let side = schema.split_label(id, 7, &u128::MAX).unwrap();
            let view = home.view(MAIN, READER, None).unwrap();
            assert_eq!(view.name_of(b).unwrap(), Some(names[1]));
            assert_eq!(
                view.resolve(parent, NameSelection::TypedSide(&side))
                    .unwrap(),
                ResolvedName::Exact(b)
            );
        })
        .1
    }
    let (small, large) = (measure(100), measure(1000));
    assert!(
        large.count < 3 * small.count && large.bytes < 3 * small.bytes,
        "{small:?} vs {large:?}"
    );
}
