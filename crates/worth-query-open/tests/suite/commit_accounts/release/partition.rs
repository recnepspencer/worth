//! The losing hit contributes to a whole partition's BM25 score.
use super::super::super::{
    bookmark_races::race_clock,
    fixture::{config_at, grant, principal, text, Folder, EDITOR, VIEWER},
};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, RebacPolicy, Rights, ScopeKey,
    WorthEntity, WorthIndex,
};
use worth_query_host::{Grant, GrantTarget, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "search.doc")]
pub struct Doc {
    pub body: BoundedString<32>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "search.filed", from = Doc, to = Folder, cross_context)]
pub struct Filed;

#[derive(WorthIndex)]
#[worth(name = "search.body", on = Doc, bm25(body))]
pub struct Body;

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "search.op")]
#[repr(u8)]
pub enum SearchOp {
    Seed {
        scope: u64,
    } = 1,
    RelateFiled {
        doc: worth_query_decl::EntityRef<Doc>,
        folder: worth_query_decl::EntityRef<Folder>,
    } = 2,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.search_out",version=1,life=owner)]
pub struct SearchOut {
    pub docs: worth_query_decl::BoundedVec<worth_query_decl::EntityRef<Doc>, 4096>,
    pub folders: worth_query_decl::BoundedVec<worth_query_decl::EntityRef<Folder>, 4096>,
}

#[worth_query_host::action(name = "search.edit", writes(Doc, Folder, Filed))]
pub fn edit(
    w: &mut worth_query_host::Draft<'_, Search, Edit>,
    op: SearchOp,
) -> Result<SearchOut, worth_query_host::Error> {
    let mut out = SearchOut::default();
    match op {
        SearchOp::Seed { scope } => {
            let a = w.insert(Doc { body: text("gear") })?;
            let b = w.insert(Doc {
                body: text("gear shaft bolt"),
            })?;
            w.in_scope(ScopeKey::__from_raw_storage(scope));
            let folder = w.insert(Folder {
                label: text("denied"),
            })?;
            out.docs.try_extend([a, b])?;
            out.folders.try_push(folder)?;
        }
        SearchOp::RelateFiled { doc, folder } => {
            w.relate::<Filed>(doc, folder)?;
        }
    }
    Ok(out)
}

worth_program! {
    pub struct Search;
    name: "search.core",



    declare: [Body, Doc, Folder, Edit, Filed],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through::<Filed>()
    ),
}

#[test]
fn a_newly_hidden_match_outside_the_limit_cannot_influence_the_returned_score() {
    let clock = race_clock();
    let home = worth_query_open::HomeBuilder::<Search>::new(
        RamMedia::new(&RamDisk::new()),
        config_at(clock.clone()),
    )
    .open()
    .unwrap()
    .0;
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let elsewhere = ScopeKey::__from_raw_storage(1);
    grant(
        &home,
        ("folders", editor.principal()),
        EDITOR,
        GrantTarget::Scope(elsewhere),
    );
    let out = editor
        .act(Edit {
            op: SearchOp::Seed {
                scope: elsewhere.get(),
            },
        })
        .unwrap();
    let (a, b, folder) = (out.docs[0], out.docs[1], out.folders[0]);
    home.govern(|tx| {
        tx.grant(&Grant::deny(
            worth_query_host::grant_named(b"deny folder"),
            reader.principal(),
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(folder.id()),
        ))
    })
    .unwrap();
    let pin = reader.pin().unwrap();
    let score = || {
        let hits = pin.search::<Body>(&["gear"], 1).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].row().entity(), a.id());
        hits[0].score()
    };
    assert!(pin.exists(b).unwrap());
    let both = score();
    clock.arm(1, move || {
        editor
            .act(Edit {
                op: SearchOp::RelateFiled { doc: b, folder },
            })
            .unwrap();
    });
    let raced = score();
    assert!(clock.ran());
    assert!(!pin.exists(b).unwrap());
    let only_a = score();
    assert_ne!(both, only_a);
    assert_eq!(raced, only_a);
}
