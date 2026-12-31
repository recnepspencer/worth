//! Rows, decisions and the regions joins read all outlive the process. A
//! home settled by another declaration is refused and left as it was.
use super::*;
use crate::suite::directory_open::{image, in_directory};
use worth_query_open::DirectoryMode;

#[test]
fn a_reopened_home_runs_nothing_and_then_exactly_what_it_would_have_run() {
    let mut worlds = Vec::new();
    for reopen in [false, true] {
        let disk = RamDisk::new();
        let mut shop = Shop::on(&disk);
        let mut scatter = Scatter(5);
        let blocks: Vec<_> = (0..60).map(|at| (OWNERS[at % 3], scatter.cube())).collect();
        let ids = shop.insert(&blocks);
        let rows = |shop: &Shop| {
            let pin = shop.author.pin().unwrap();
            ids.iter().map(|&id| near(&pin, id)).collect::<Vec<_>>()
        };
        let before = rows(&shop);
        if reopen {
            let Shop { home, author, .. } = shop;
            drop(author);
            worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
            home.close().unwrap();
            drop(home);
            shop = Shop::on(&disk);
            assert_eq!(rows(&shop), before);
            assert_eq!(shop.runs.take(), (vec![], vec![]));
        }
        shop.runs.take();
        // Each move enters the regions other blocks recorded.
        let mut ran = Vec::new();
        for at in [59, 0, 31] {
            shop.place(ids[at], scatter.cube());
            ran.push(shop.runs.take());
        }
        assert!(ran.iter().any(|(decided, _)| !decided.is_empty()));
        worlds.push((ran, rows(&shop)));
    }
    assert_eq!(worlds[0], worlds[1]);
}

/// The same rows and names without the join.
mod undeclared {
    use super::*;
    worth_program! {
        pub struct Bare;
        name: "floor.program", entities: [Block, Recipe], relations: [MadeBy], indexes: [Areas],
        actions: [Edit], authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
}

/// The same join under another clearance.
mod wider {
    use super::*;
    #[derive(worth_query_decl::WorthReads)]
    #[worth(reads(Block::COST))]
    pub struct FindNearDetail;

    #[derive(WorthPairProducer)]
    #[worth(
        name = "floor.find_near", left = Areas, right = Areas, row = Near, pad = 0.75,
        reads(Block::LOAD, Block::AREA), detail = FindNearDetail,
        linked(MadeBy, Recipe::WEIGHT)
    )]
    pub struct FindNear;
    worth_program! {
        pub struct Wider;
        name: "floor.program", entities: [Block, Recipe], relations: [MadeBy], indexes: [Areas],
        settled: [Near], pair_producers: [FindNear], actions: [Edit],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
}

#[test]
fn a_home_settled_without_this_very_join_is_refused_and_untouched() {
    in_directory("pair-declarations", |path| {
        let created = worth_query_open::HomeBuilder::<undeclared::Bare>::directory(
            path,
            DirectoryMode::CreateOnly,
            config(),
        );
        created.open().unwrap().0.close().unwrap();
        let before = image(path);
        let refused = worth_query_open::HomeBuilder::<wider::Wider>::directory(
            path,
            DirectoryMode::ExistingOnly,
            config(),
        )
        .bind_pair_producer::<wider::FindNear>(
            |_, _, _| panic!("a refused home settled a pair"),
            Box::new(|_, _, _, _| panic!("a refused home priced a pair")),
        )
        .open();
        let why = "incompatible index or derived declarations";
        assert!(
            matches!(&refused, Err(e) if e.code() == "REL_SCHEMA" && e.to_string().contains(why)),
            "got {:?}",
            refused.as_ref().err()
        );
        assert_eq!(before, image(path));
    });
    let disk = RamDisk::new();
    let Shop { home, author, .. } = Shop::on(&disk);
    drop(author);
    home.close().unwrap();
    drop(home);
    let refused =
        worth_query_open::HomeBuilder::<wider::Wider>::new(RamMedia::new(&disk), config())
            .bind_pair_producer::<wider::FindNear>(|_, _, _| Ok(None), Box::new(|_, _, _, _| Ok(0)))
            .open();
    assert!(
        matches!(&refused, Err(e) if e.code() == "REL_SCHEMA"),
        "got {:?}",
        refused.as_ref().err()
    );
}
