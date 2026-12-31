use super::*;
use worth_store::Media;

fn like(home: &Home<Press>, key: u8) {
    let pin = session(home).pin().unwrap();
    assert_eq!(home.save::<Quote>(&pin, Quoting::Like(key)).unwrap(), 1);
}

// Closed by the prior writer at 9865c24a41 after inserting one plate and
// saving quotes 0, 1 and 2 (page index converted to WRSTPIX3 and empty-derived
// manifest updated with the producer count, tables and typed reductions, keeping the original memo
// WAL intact). Each old query tag is followed by a declaration name where the
// new decoder requires an observation tag.
#[test]
fn prior_layout_misses_before_the_tail_and_replacements_survive_reopen() {
    let disk = RamDisk::new();
    let media = RamMedia::new(&disk);
    macro_rules! restore {
        ($($name:literal),*) => {$(media.atomic_replace($name, include_bytes!(concat!("prior/", $name))).unwrap();)*};
    }
    restore!(
        "manifest",
        "durable_tail",
        "pages/empty-index",
        "pages/index-0000000000000002",
        "pages/blocks-0000000000000001.dat",
        "pages/children-0000000000000001.dat",
        "pages/slots.dat",
        "wal/0000000000000002.wal"
    );
    let ran = Ran::default();
    let home: Home<Press> = ran.open(&disk, config());
    assert_eq!(
        disk.contents("manifest").unwrap(),
        include_bytes!("prior/manifest")
    );
    for _ in 0..2 {
        like(&home, 0);
        like(&home, 1);
    }
    assert_eq!(ran.take(), [0, 1]);
    // No question of the prior writer is named as this one names it.
    assert_eq!(retire(&home, WHOLE), step(5, 3));
    let home: Home<Press> = ran.cold(&disk, home);
    like(&home, 0);
    like(&home, 1);
    assert_eq!(ran.take(), NONE);
    assert_eq!(retire(&home, WHOLE), step(2, 0));
}

#[test]
fn encoded_read_units_are_bounded_before_union() {
    use worth_relational::{cell, LoggedDelta, RootDelta};
    use worth_store::{Durability, Store, StoreConfig};
    use worth_value::{decode_admitted, encode_column, DecodeBudget, Value};
    let disk = RamDisk::new();
    let home: Home<Press> = open(&disk, config());
    let who = session(&home).principal();
    let pin = home.session(who).unwrap().pin().unwrap();
    assert_eq!(home.save::<Quote>(&pin, Quoting::Fixed(7)).unwrap(), 7);
    drop((pin, home));

    // Reframe through the WAL. The table projection costs two units. Each
    // relation costs one unit even if union would collapse all copies.
    let (store, log) = Store::open(
        RamMedia::new(&disk),
        StoreConfig::new(crate::suite::fixture::HOME),
    )
    .unwrap();
    let mut record: LoggedDelta = decode_admitted(
        log.records().last().unwrap().payload(),
        DecodeBudget::STORED,
    )
    .unwrap();
    let RootDelta::Transaction { writes, .. } = &mut record.delta else {
        panic!("memo write")
    };
    let row = &mut writes[0].after;
    let mut fields = row.as_ref().unwrap().fields().unwrap().to_vec();
    fields.extend([Value::Text("table".into()), Value::UInt(1), Value::UInt(11)]);
    fields.extend((1..=11).map(Value::UInt));
    for _ in 0..65_535 {
        fields.extend([Value::Text("relation".into()), Value::UInt(1)]);
    }
    *row = Some(cell(fields));
    assert!(matches!(
        store
            .commit(
                encode_column(&record).unwrap().as_bytes(),
                Durability::StrictFullSync,
                ()
            )
            .unwrap(),
        worth_store::Commit::Durable(_)
    ));
    drop(store);
    let home: Home<Press> = open(&disk, config());
    let pin = home.session(who).unwrap().pin().unwrap();
    let answer = pin.once::<Quote>(Quoting::Fixed(7));
    assert!(
        matches!(&answer, Err(__e) if __e.code() == "REL_CORRUPT" && __e.to_string().contains("memo dependencies")),
        "{answer:?}"
    );
}

#[derive(WorthQuery)]
#[worth(name = "press.by_size", from = Plate, public, select(size))]
pub struct BySize {
    #[worth(on = size, cmp = "in")]
    pub sizes: Vec<i64>,
}

worth_program! {
    pub struct RenamedPress;
    name: "press.floor", version: 1,
    entities: [Plate], actions: [Cut], queries: [BySize],
    recipes: [Render, Weigh, Quote],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

impl Floor for RenamedPress {
    fn installed(home: HomeBuilder<Self>, ran: &Ran) -> HomeBuilder<Self> {
        let ran = ran.clone();
        home.bind_recipe::<Render>(|_, _| panic!("no sheet is quoted"))
            .bind_recipe::<Weigh>(|_, _| panic!("no plate is weighed"))
            .bind_recipe::<Quote>(move |c, _| {
                ran.push(0);
                Ok(c.query_with(
                    BySize { sizes: vec![0] },
                    worth_query_host::QueryOptions::All,
                )?
                .into_rows()
                .len() as i64)
            })
    }
}

#[test]
fn renamed_query_misses_and_supersedes_persisted_reading_without_corruption() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home: Home<Press> = ran.open(&disk, config());
    plates(&session(&home), 1);
    like(&home, 0);
    like(&home, 1);
    assert_eq!(ran.take(), [0, 1]);

    let save = |home: &Home<RenamedPress>| {
        let pin = session(home).pin().unwrap();
        let value = home.save::<Quote>(&pin, Quoting::Like(0)).unwrap();
        assert_eq!(value, 1);
    };
    let home: Home<RenamedPress> = ran.cold(&disk, home);
    save(&home);
    assert_eq!(ran.take(), [0]);
    // The untouched slot still names the old query. Only it should retire.
    assert_eq!(retire(&home, WHOLE), step(2, 1));
    let home: Home<RenamedPress> = ran.cold(&disk, home);
    save(&home);
    assert_eq!(ran.take(), NONE);
    assert_eq!(retire(&home, WHOLE), step(1, 0));
}
