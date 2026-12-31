//! A home opened by its program's public face is the same home for the
//! crate that keeps the program behind it, and for no program declaring
//! what the home does not install.

use worth_query_decl::{
    lowering::Behind, lowering::FaceOf, worth_program, BranchAuthorization, RebacPolicy, Value,
    WorthEntity, WorthRecord,
};
use worth_query_open::{RamDisk, RamMedia};

use super::fixture::config;

#[derive(WorthEntity)]
#[worth(name = "store.notice")]
pub struct Notice {
    pub count: i64,
}

macro_rules! records {
    ($($record:ident as $name:literal;)*) => {$(
        #[derive(WorthRecord)]
        #[worth(name = $name, key(slot))]
        pub(crate) struct $record {
            pub(crate) slot: u64,
            pub(crate) value: u64,
        }
    )*};
}
records! {
    Kept as "store.kept";
    Foreign as "store.foreign";
}

macro_rules! programs {
    ($($program:ident keeps $record:ident;)*) => {$(
        worth_program! {
            pub(crate) struct $program;
            name: "store",
            entities: [Notice],
            records: [$record],
            authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }
    )*};
}
programs! {
    Whole keeps Kept;
    Unrelated keeps Foreign;
}

worth_program! {
    pub struct Store;
    face_of: Whole,
    entities: [Notice],
}

/// A claim the face's own crate makes and its home does not bear out.
impl FaceOf<Behind<Unrelated>> for Store {}

#[test]
fn a_home_opened_by_its_public_face_keeps_the_records_of_the_program_behind_it() {
    let disk = RamDisk::new();
    let open = || {
        worth_query_open::HomeBuilder::<Store>::new(RamMedia::new(&disk), config())
            .open()
            .unwrap()
            .0
    };
    let home = open();
    let whole = home.behind::<Whole>().unwrap();
    whole
        .govern(|g| g.put_record(Kept { slot: 0, value: 7 }))
        .unwrap();
    assert!(worth_query_ops::OpsHome::new(&home).is_same_open(&whole));
    home.close().unwrap();
    drop((home, whole));

    let whole = open().behind::<Whole>().unwrap();
    let read = whole
        .govern_read(|g| g.record::<Kept>(&[Value::UInt(0)]))
        .unwrap();
    assert_eq!(read.map(|kept| kept.value), Some(7));
}

#[test]
fn a_home_is_refused_as_a_program_it_does_not_install() {
    let (home, _) =
        worth_query_open::HomeBuilder::<Store>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap();
    let refused = home.behind::<Unrelated>().map(drop);
    assert!(
        matches!(refused.as_ref().map_err(worth_query_runtime::error_inner), Err(worth_query_runtime::ErrorInner::Declaration(error)) if error.to_string().contains("store.foreign")),
        "{refused:?}"
    );
}
