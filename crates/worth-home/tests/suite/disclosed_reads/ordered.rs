use super::*;
use worth_exec::{issue_root_work, unbounded_budget, CancellationSource, ExecutionRequestPolicy};
use worth_relational::{Error, IndexQuery};

#[test]
fn cancellation_after_staging_discards_the_prefix_and_keeps_the_transaction_usable() {
    let home = home();
    let node = labelled(&home, "cancel", 1);
    let who = principal(11);
    admit(&home, who, SCOPE, &[Ability::Read, Ability::Write]);
    let mut tx = home.begin(MAIN, Some(who.into())).unwrap();
    let source = CancellationSource::new();
    let work = issue_root_work(
        ExecutionRequestPolicy::Serial,
        unbounded_budget(),
        source.token(),
    );
    let area = Aabb::new([1; 3], [3; 3]).unwrap();
    let result = tx.edit_fields(
        &work,
        &[()],
        |_, mut view, _| {
            assert!(view
                .probe(BOUNDS, IndexQuery::Spatial(area), None)?
                .is_empty());
            Ok::<_, Error>(())
        },
        |mut stage, ()| {
            stage.put(node, BOUNDS, bounds(1, 2))?;
            source.cancel();
            Ok(())
        },
    );
    assert!(matches!(
        result,
        Err(Error::Exec(worth_exec::Error::Cancelled))
    ));
    assert_eq!(tx.get(node, BOUNDS).unwrap(), None);
    assert!(tx.spatial(BOUNDS, &area).unwrap().is_empty());
    tx.put(node, BOUNDS, bounds(7, 8)).unwrap();
    home.commit(tx).into_result().unwrap();
    let view = home.view(MAIN, who, None).unwrap();
    assert!(view.spatial(BOUNDS, &area).unwrap().is_empty());
    assert_eq!(
        view.spatial(BOUNDS, &Aabb::new([7; 3], [8; 3]).unwrap())
            .unwrap(),
        vec![node]
    );
}
