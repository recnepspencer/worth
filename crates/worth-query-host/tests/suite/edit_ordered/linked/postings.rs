use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use worth_query_decl::{Ability, BoundedString, FieldShape, FieldType, WorthExtractor};
use worth_query_host::SnapshotRead;

#[derive(WorthSchema)]
#[worth(entity = "notes.memo")]
pub struct Memo {
    pub body: BoundedString<32>,
    #[worth(sensitive)]
    pub tags: BTreeSet<i64>,
}
#[derive(WorthAction)]
#[worth(action = "notes.edit", writes(Memo))]
pub struct Edit {}

pub struct Word;
impl WorthExtractor for Word {
    const NAME: &'static str = "notes.word";
    fn extract(_: &[u8]) -> Result<Vec<Value>, worth_query_decl::Error> {
        Ok(vec![Value::text("word")])
    }
}
pub struct Revised;
impl WorthExtractor for Revised {
    const NAME: &'static str = "notes.word";
    const VERSION: u16 = 2;
    fn extract(_: &[u8]) -> Result<Vec<Value>, worth_query_decl::Error> {
        Ok(vec![Value::text("new")])
    }
}
pub struct Length<const V: u16>;
impl<const V: u16> WorthExtractor for Length<V> {
    const NAME: &'static str = "notes.word";
    const VERSION: u16 = V;
    const KEY: FieldShape = <i64 as FieldType>::SHAPE;
    fn extract(_: &[u8]) -> Result<Vec<Value>, worth_query_decl::Error> {
        Ok(vec![Value::Int(4)])
    }
}
type Count = Length<2>;
type Unversioned = Length<1>;

#[derive(WorthMultikeyIndex)]
#[worth(index="notes.tags", on=Memo, each(tags))]
pub struct Tags;

macro_rules! program {
    ($program:ident,$index:ident,$extract:ident) => {
        #[derive(WorthMultikeyIndex)]
        #[worth(index="notes.body", on=Memo, postings(body), extract=$extract)]
        pub struct $index;
        worth_program! {
            pub struct $program;
            name:"notes",entities:[Memo],indexes:[$index,Tags],actions:[Edit],
            authorization:BranchAuthorization::all_from(RebacPolicy::new()),
        }
    };
}
program!(Notes, Words, Word);
program!(Counts, Lengths, Count);
program!(Changed, Numbers, Unversioned);
program!(Updated, Revisions, Revised);

fn seeded(disk: &RamDisk) -> (Home<Notes>, worth_query_decl::EntityRef<Memo>) {
    let home = Home::<Notes>::open(RamMedia::new(disk), config())
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let (id, _) = home
        .session(who)
        .unwrap()
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Memo {
                body: BoundedString::new("word").unwrap(),
                tags: BTreeSet::new(),
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    (home, id)
}

#[test]
fn a_checkpoint_refuses_changed_posting_extractor_keys_before_admission() {
    let disk = RamDisk::new();
    let (home, _) = seeded(&disk);
    home.checkpoint().unwrap();
    drop(home);
    for error in [
        Home::<Counts>::open(RamMedia::new(&disk), config()).err(),
        Home::<Changed>::open(RamMedia::new(&disk), config()).err(),
        Home::<Updated>::open(RamMedia::new(&disk), config()).err(),
    ] {
        assert!(
            matches!(error,Some(Error::Relational(inner)) if matches!(&*inner,worth_relational::Error::Schema("incompatible index or derived declarations")))
        );
    }
    let home = Home::<Notes>::open(RamMedia::new(&disk), config())
        .unwrap()
        .0;
    let who = principal(&home, "reader", EDITOR);
    assert_eq!(
        home.session(who)
            .unwrap()
            .pin()
            .unwrap()
            .probe::<Words>(&IndexProbe::Exact(Value::text("word")))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_protected_posting_does_not_wake_an_ordered_selection() {
    let (home, id) = seeded(&RamDisk::new());
    let who = principal(&home, "reader", &[Ability::Read, Ability::Write]);
    let calls = AtomicUsize::new(0);
    home.session(who)
        .unwrap()
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.edit_ordered(
                &[false, true],
                |v, &read| {
                    if read {
                        calls.fetch_add(1, Ordering::Relaxed);
                        assert!(v
                            .probe::<Tags>(&IndexProbe::Exact(Value::Int(3)))?
                            .is_empty());
                    }
                    Ok::<_, Error>(read)
                },
                |w, read| {
                    if !read {
                        w.set(id, Memo::TAGS, BTreeSet::from([3]))?;
                    }
                    Ok(())
                },
            )
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 1);
}
