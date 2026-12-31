use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use worth_query_decl::{Ability, BoundedString, WorthExtractor};
use worth_query_host::SetProbe;

#[derive(WorthEntity)]
#[worth(name = "notes.memo")]
pub struct Memo {
    pub body: BoundedString<32>,
    #[worth(sensitive)]
    pub tags: BTreeSet<i64>,
}

#[derive(WorthAction)]
#[worth(name = "notes.edit", writes(Memo), probes(Tags))]
pub struct Edit {
    pub check_protected: Option<EntityRef<Memo>>,
}

impl<P> worth_query_host::InstalledAction<P> for Edit
where
    P: worth_query_decl::WorthProgram
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Memo>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Index, Tags>,
{
    type Output = (Option<EntityRef<Memo>>, usize);
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Output, Self::Refusal> {
        if let Some(id) = input.check_protected {
            let calls = AtomicUsize::new(0);
            d.edit_ordered(
                &[false, true],
                |v, &read| {
                    if read {
                        calls.fetch_add(1, Ordering::Relaxed);
                        assert!(v
                            .probe::<Tags>(worth_query_host::SetProbe::Exact(3))?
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
            )?;
            Ok((None, calls.load(Ordering::Relaxed)))
        } else {
            let id = d.insert(Memo {
                body: BoundedString::new("word").unwrap(),
                tags: BTreeSet::new(),
            })?;
            Ok((Some(id), 0))
        }
    }
}

pub struct Word;
impl WorthExtractor for Word {
    const NAME: &'static str = "notes.word";
    type Key = BoundedString<32>;
    fn extract(_: &[u8]) -> Result<Vec<Self::Key>, worth_query_decl::Error> {
        Ok(vec![BoundedString::new("word")?])
    }
}
pub struct Revised;
impl WorthExtractor for Revised {
    const NAME: &'static str = "notes.word";
    const VERSION: u16 = 2;
    type Key = BoundedString<32>;
    fn extract(_: &[u8]) -> Result<Vec<Self::Key>, worth_query_decl::Error> {
        Ok(vec![BoundedString::new("new")?])
    }
}
pub struct Length<const V: u16>;
impl<const V: u16> WorthExtractor for Length<V> {
    const NAME: &'static str = "notes.word";
    const VERSION: u16 = V;
    type Key = i64;
    fn extract(_: &[u8]) -> Result<Vec<Self::Key>, worth_query_decl::Error> {
        Ok(vec![4])
    }
}
type Count = Length<2>;
type Unversioned = Length<1>;

#[derive(WorthIndex)]
#[worth(name="notes.tags", on=Memo, each(tags))]
pub struct Tags;

macro_rules! program {
    ($program:ident,$index:ident,$extract:ident) => {
        #[derive(WorthIndex)]
        #[worth(name="notes.body", on=Memo, postings(body), extract=$extract)]
        pub struct $index;
        worth_program! {
                pub struct $program;
                name:"notes",

        declare: [$index,Tags, Memo, Edit],
        authorization:BranchAuthorization::all_from(RebacPolicy::new()),
            }
    };
}
program!(Notes, Words, Word);
program!(Counts, Lengths, Count);
program!(Changed, Numbers, Unversioned);
program!(Updated, Revisions, Revised);

fn seeded(disk: &RamDisk) -> (Home<Notes>, worth_query_decl::EntityRef<Memo>) {
    let home = worth_query_open::HomeBuilder::<Notes>::new(RamMedia::new(disk), config())
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let ((id, _), _) = home
        .session(who)
        .unwrap()
        .act(Run::fresh(Edit {
            check_protected: None,
        }))
        .and_then(Acted::executed)
        .unwrap();
    (home, id.unwrap())
}

#[test]
fn a_checkpoint_refuses_changed_posting_extractor_keys_before_admission() {
    let disk = RamDisk::new();
    let (home, _) = seeded(&disk);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(home);
    for error in [
        worth_query_open::HomeBuilder::<Counts>::new(RamMedia::new(&disk), config())
            .open()
            .err(),
        worth_query_open::HomeBuilder::<Changed>::new(RamMedia::new(&disk), config())
            .open()
            .err(),
        worth_query_open::HomeBuilder::<Updated>::new(RamMedia::new(&disk), config())
            .open()
            .err(),
    ] {
        assert!(
            matches!(error, Some(ref __e) if __e.code() == "REL_SCHEMA" && __e.to_string().contains("incompatible index or derived declarations"))
        );
    }
    let home = worth_query_open::HomeBuilder::<Notes>::new(RamMedia::new(&disk), config())
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "reader", EDITOR);
    assert_eq!(
        home.session(who)
            .unwrap()
            .pin()
            .unwrap()
            .probe::<Words>(SetProbe::Exact(BoundedString::new("word").unwrap()))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_protected_posting_does_not_wake_an_ordered_selection() {
    let (home, id) = seeded(&RamDisk::new());
    let who = principal(&home, "reader", &[Ability::Read, Ability::Write]);
    let ((_, calls), _) = home
        .session(who)
        .unwrap()
        .act(Run::fresh(Edit {
            check_protected: Some(id),
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(calls, 1);
}
