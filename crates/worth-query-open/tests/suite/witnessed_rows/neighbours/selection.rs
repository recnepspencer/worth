use super::*;

#[test]
fn partitioned_join_restricts_both_ends_and_retains_upstream_gaps() {
    let world = World::new();
    let make = || {
        world.edit(|d| {
            let d = d.in_scope(OWNERS[0]);
            let container = d.insert(Container { size: 1 })?;
            let root = d.insert(Root { container })?;
            for offset in [1, 2, 3] {
                d.insert(step(container, offset))?;
            }
            Ok(root)
        })
    };
    let root = make();
    let _other = make();
    let reader = world.reader(&OWNERS);
    let probe = |root| {
        IndexProbe::overlapping_in(root, SpatialBox::new([1.; 3], [2.; 3]).unwrap()).unwrap()
    };
    let pin = reader.pin().unwrap();
    let (rows, gaps) = pin
        .pairs::<FindNeighbours>(worth_query_ops::PairQuery::Window {
            probe: &probe(root),
            clearance: 1.,
        })
        .unwrap()
        .into_parts();
    assert!(gaps.is_empty());
    assert_eq!(rows.len(), 1);
    let pair = rows[0].1.decode().unwrap();
    let ends = [1, 2].map(|pose| world.at(root, pose)[0].id());
    assert_eq!(
        BTreeSet::from(ends),
        BTreeSet::from([pair.left.id(), pair.right.id()])
    );
    let chain = chain(&world, OWNERS[1]);
    world.edit(|d| d.set(chain.first, Step::OFFSET, -1));
    let pin = reader.pin().unwrap();
    let (rows, gaps) = pin
        .pairs::<FindNeighbours>(worth_query_ops::PairQuery::Window {
            probe: &probe(chain.root),
            clearance: 1.,
        })
        .unwrap()
        .into_parts();
    assert!(rows.is_empty());
    assert_eq!(gaps.len(), 4);
    assert_eq!(gaps, neighbours(&pin, world.at(chain.root, 500)[0]).1);
}
