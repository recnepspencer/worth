//! Undeclared index probes (`Probes<I>`) and undeclared draft reads
//! (`Reads<_>`) fail to compile.

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, EvidenceRef, RebacPolicy, Timestamp,
    WorthEntity, WorthIndex, WorthNameRole, WorthNamingScheme, WorthObservedChannel, WorthRecipe,
    WorthRelation,
};
use worth_query_host::{Confined, Draft, Error, OrderedProbe};
use worth_query_ops::OpsDraftAdvancedExt;

#[derive(WorthEntity)]
#[worth(name = "perm.item")]
pub struct Item {
    pub code: i64,
    #[worth(valid_until)]
    pub until: Option<Timestamp>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "perm.role")]
#[repr(u8)]
pub enum Role {
    Primary = 0,
}

#[derive(WorthNamingScheme)]
#[worth(name = "perm.names", entity = Item, role = Role)]
pub struct Names;

#[derive(WorthEntity)]
#[worth(name = "perm.other")]
pub struct Other {
    pub code: i64,
}

#[derive(WorthRelation)]
#[worth(name = "perm.link", from = Item, to = Other)]
pub struct Link;

#[derive(WorthIndex)]
#[worth(name = "perm.by_code", on = Item, ordered(code))]
pub struct ByCode;

#[derive(WorthObservedChannel)]
#[worth(name = "perm.health", max_entries = 1, max_bytes = 64, stale_after_micros = 1)]
pub struct Health(pub bool);

#[derive(WorthRecipe)]
#[worth(name = "perm.measure", question = EntityRef<Item>, output = u64, reads(Item::CODE))]
pub struct Measure;

#[derive(WorthEntity)]
#[worth(name = "perm.reading", answers = Measure)]
pub struct Reading {
    pub item: EntityRef<Item>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Measure>,
    #[worth(answer)]
    pub value: Option<u64>,
}

#[worth_query_host::action(name = "perm.touch", writes(Other))]
pub fn touch(
    d: &mut Draft<'_, App, Touch>,
    item: EntityRef<Item>,
    reading: EntityRef<Reading>,
) -> Result<(), Error> {
    let _ = d.get_row(item)?;
    let _ = d.read_answer(reading)?;
    let _ = d.read_field(item, Item::UNTIL)?;
    let _ = d.named::<Names>(item)?;
    let _ = d.require_fresh::<Health>(d.principal())?;
    d.edit_ordered(
        &[()],
        |view, _| {
            let _ = view.probe::<ByCode>(OrderedProbe::Exact(1))?;
            let _ = view.neighbors::<Link>(item, 10)?;
            Ok::<_, Error>(())
        },
        |_, ()| Ok(()),
    )?;
    Ok(())
}

worth_program! {
    pub struct App;
    name: "perm.app",
    declare: [Item, Names, Other, Link, ByCode, Health, Measure, Reading, Touch],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn undeclared_confined_probe(r: &Confined<'_, App, Measure>) {
    let _ = r.probe::<ByCode>(OrderedProbe::Exact(1));
    let _ = r.probe_ids::<ByCode>(OrderedProbe::Exact(1));
}

fn main() {}
