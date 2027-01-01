//! Questions record the fields actually touched, including whole-row reads.

use crate::suite::fixture::{config, principal, OWNER};
use crate::suite::one_job::AskOnce;
use worth_query_decl::{worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthEntity};
use worth_query_host::{Acted, Error, Run};
use worth_query_open::{HomeBuilder, RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "inc.item")]
pub struct Item {
    pub direct: i64,
    pub included: i64,
    pub unrelated: i64,
}

#[worth_query_host::action(name = "inc.edit", writes(Item))]
pub fn edit(
    w: &mut worth_query_host::Draft<'_, IncApp, Edit>,
    item: EntityRef<Item>,
    unrelated: Option<i64>,
    included: Option<i64>,
) -> Result<(), Error> {
    if let Some(v) = unrelated {
        w.set(item, Item::UNRELATED, v)?;
    }
    if let Some(v) = included {
        w.set(item, Item::INCLUDED, v)?;
    }
    Ok(())
}

#[worth_query_decl::question(name = "inc.combined",
    question = EntityRef<Item>,
    output = i64)]
pub struct Combined;

#[worth_query_decl::question(name = "inc.whole",
    question = EntityRef<Item>,
    output = i64)]
pub struct WholeItem;

#[worth_query_host::action(name = "inc.app.add_item", writes(Item))]
pub fn add_item(
    w: &mut worth_query_host::Draft<'_, IncApp, AddItem>,
) -> Result<worth_query_decl::EntityRef<Item>, worth_query_host::Error> {
    w.insert(Item {
        direct: 10,
        included: 5,
        unrelated: 1,
    })
}

worth_program! {
    pub struct IncApp;
    name: "inc.app",
    declare: [Item, Edit, Combined, WholeItem, AddItem],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn recorded_fields_control_reuse_without_static_ceilings() {
    let disk = RamDisk::new();
    let (home, _) = HomeBuilder::<IncApp>::new(RamMedia::new(&disk), config())
        .bind_recipe::<Combined>(|reads, item| {
            let d = reads
                .field(*item, Item::DIRECT)?
                .present()
                .ok_or_else(|| Error::not_found_entity(item.id()))?;
            let i = reads
                .field(*item, Item::INCLUDED)?
                .present()
                .ok_or_else(|| Error::not_found_entity(item.id()))?;
            Ok(d + i)
        })
        .bind_recipe::<WholeItem>(|reads, item| {
            let view = reads.view(*item)?;
            Ok(view.direct)
        })
        .open()
        .unwrap();

    let session = home.session(principal(&home, "editor", OWNER)).unwrap();
    let item = session
        .act(Run::fresh(AddItem {}))
        .and_then(Acted::executed)
        .unwrap()
        .0;

    let pin1 = session.pin().unwrap();
    assert_eq!(pin1.once::<Combined>(item).unwrap(), 15);
    let stats_after_first = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();

    // Editing an unrelated field reuses the memoized answer.
    session
        .act(Run::fresh(Edit {
            item,
            unrelated: Some(99),
            included: None,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let pin2 = session.pin().unwrap();
    assert_eq!(pin2.once::<Combined>(item).unwrap(), 15);
    let stats_after_unrelated = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    assert_eq!(stats_after_unrelated.hits, stats_after_first.hits + 1);

    // Editing the included field invalidates and recomputes cleanly.
    session
        .act(Run::fresh(Edit {
            item,
            unrelated: None,
            included: Some(20),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let pin3 = session.pin().unwrap();
    assert_eq!(pin3.once::<Combined>(item).unwrap(), 30);

    assert_eq!(pin3.once::<WholeItem>(item).unwrap(), 10);
}
