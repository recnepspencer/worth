use super::*;
use worth_query_host::{NameSelection, ResolvedName};

#[test]
fn a_step_splits_the_old_name_and_retires_the_previous_holder() {
    let home = Home::<Sales>::builder(RamMedia::new(&RamDisk::new()), config())
        .recompute::<Rebuild, Order>(|w, order| {
            let old = w.query(Totals { order })?.rows()[0].id()?;
            let parent = w.name_of(old)?.ok_or(Error::NotFound(old.id()))?;
            let mut sum = 0;
            for row in w.query(Lines { order })?.rows() {
                sum += w.row(row.id()?)?.amount;
            }
            let mut part = |surcharge, amount| {
                let id = w.insert(Total {
                    order,
                    amount,
                    surcharge,
                    invoice: None,
                })?;
                w.relate::<Has>(order, id)?;
                Ok::<_, Error>(id)
            };
            let children = [
                (Part { index: 0 }, part(false, sum)?),
                (Part { index: 1 }, part(true, sum / 2)?),
            ];
            w.split_entity::<Names, _>(parent, Role::Amount, &children)?;
            w.unrelate::<Has>(order, old)?;
            w.delete(old)
        })
        .open()
        .unwrap()
        .0;
    let s = home.session(principal(&home, "clerk", OWNER)).unwrap();
    let (order, source, _) = diverge(&s, false);
    let before = s.pin().unwrap();
    let old = before.query(Totals { order }).unwrap().rows()[0]
        .id()
        .unwrap();
    let parent = before.name_of(old.id()).unwrap().unwrap();
    let choices = Resolutions::new();
    let review = s.branches().preview_merge(source, &choices).unwrap();
    let pin = review.candidate(&s).unwrap().unwrap();
    let names = check(&pin, order, 11);
    let resolved = pin.resolve_name(parent, NameSelection::Exact).unwrap();
    assert!(matches!(&resolved,ResolvedName::Ambiguous {candidates} if candidates.len()==2));
    assert_eq!(before.name_of(old.id()).unwrap(), Some(parent));
    s.branches()
        .merge_branch(source, &choices, Some(review.digest()), None)
        .unwrap();
    let landed = s.pin().unwrap();
    assert!(landed.get(old).unwrap().is_none());
    assert_eq!(names, check(&landed, order, 11));
    assert_eq!(
        landed.resolve_name(parent, NameSelection::Exact).unwrap(),
        resolved
    );
}
