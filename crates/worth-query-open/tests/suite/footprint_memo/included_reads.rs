//! A recipe combining `reads(..)` with `includes(..)` gets a default memo
//! ceiling covering the union of direct and included fields: it reads both
//! without `OutsideFootprint`, skips unrelated edits, invalidates on included
//! field edits, and still refuses whole-row reads outside that ceiling.

use crate::suite::fixture::{config, principal, OWNER};
use crate::suite::one_job::AskOnce;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthEntity, WorthReads,
    WorthRecipe,
};
use worth_query_host::{Acted, Error, Run, SnapshotRead};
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

#[derive(WorthReads)]
#[worth(reads(Item::INCLUDED))]
pub struct IncludedFields;

#[derive(WorthRecipe)]
#[worth(
    name = "inc.combined",
    question = EntityRef<Item>,
    output = i64,
    reads(Item::DIRECT),
    includes(IncludedFields)
)]
pub struct Combined;

#[derive(WorthRecipe)]
#[worth(
    name = "inc.overstepping",
    question = EntityRef<Item>,
    output = i64,
    reads(Item::DIRECT),
    includes(IncludedFields)
)]
pub struct Overstepping;

#[worth_query_host::action(
    name = "inc.app.act_recipe_with_reads_and_includes_memoizes_both_and_refuses_undeclared_reads",
    writes(Item)
)]
pub fn act_recipe_with_reads_and_includes_memoizes_both_and_refuses_undeclared_reads(
    w: &mut worth_query_host::Draft<
        '_,
        IncApp,
        ActRecipeWithReadsAndIncludesMemoizesBothAndRefusesUndeclaredReads,
    >,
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
    declare: [Item, Edit, Combined, Overstepping, ActRecipeWithReadsAndIncludesMemoizesBothAndRefusesUndeclaredReads],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn recipe_with_reads_and_includes_memoizes_both_and_refuses_undeclared_reads() {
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
        .bind_recipe::<Overstepping>(|reads, item| {
            // Whole-row read exceeds the default field-only memo ceiling.
            let view = reads.view(*item)?;
            Ok(view.direct)
        })
        .open()
        .unwrap();

    let session = home.session(principal(&home, "editor", OWNER)).unwrap();
    let item = session
        .act(Run::fresh(
            ActRecipeWithReadsAndIncludesMemoizesBothAndRefusesUndeclaredReads {},
        ))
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

    // Whole-row read on a recipe with default memo ceiling is still refused.
    let err = pin3.once::<Overstepping>(item).unwrap_err();
    assert!(
        matches!(
            worth_query_runtime::error_inner(&err),
            worth_query_runtime::ErrorInner::OutsideFootprint { .. }
        ),
        "expected OutsideFootprint, got {err:?}"
    );
}
