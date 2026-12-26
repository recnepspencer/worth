use super::*;
use worth_store::Media;

fn quote(home: &Home<Press>, key: u8, ran: &Ran) {
    let pin = session(home).pin().unwrap();
    let inputs = [key];
    let reading = Reading::for_rows(&inputs, &[]).with_queries();
    let value = home
        .produce_persisted::<Quote>(&pin, reading, |reads| {
            ran.0.borrow_mut().push(key.into());
            Ok(reads.query_all(Sized { sizes: vec![0] })?.len() as i64)
        })
        .unwrap();
    assert_eq!(value, 1);
}

// Closed by the prior writer at 62c2765a9f after inserting one plate and
// saving quotes 0, 1 and 2. Each query tail starts with a boolean which
// cannot begin any dependency in the new layout.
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
        "pages/index-0000000000000001",
        "pages/slots.dat",
        "wal/0000000000000002.wal"
    );
    let home: Home<Press> = open(&disk, config());
    assert_eq!(
        disk.contents("manifest").unwrap(),
        include_bytes!("prior/manifest")
    );
    let ran = Ran::default();
    for _ in 0..2 {
        quote(&home, 0, &ran);
        quote(&home, 1, &ran);
    }
    assert_eq!(ran.take(), [0, 1]);
    assert_eq!(retire(&home, WHOLE), step(3, 1));
    let home: Home<Press> = cold(&disk, home);
    quote(&home, 0, &ran);
    quote(&home, 1, &ran);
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
    let reading = Reading::for_rows(b"empty", &[]);
    let pin = home.session(who).unwrap().pin().unwrap();
    home.produce_persisted::<Quote>(&pin, reading, |_| Ok(7))
        .unwrap();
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
    let answer = pin.produce::<Quote>(reading, |_| Ok(8));
    assert!(
        matches!(&answer, Err(Error::Relational(e)) if matches!(**e,worth_relational::Error::Corrupt("memo dependencies"))),
        "{answer:?}"
    );
}
