//! Index membership observes a label without ever fetching its field.
use super::*;
use worth_query_decl::lowering::WitnessedProducer;
use worth_query_ops::OpsReadExt;

#[derive(WorthEntity)]
#[worth(name = "assembly.tag", disclosed_with = Root)]
pub struct Tag {
    pub root: EntityRef<Root>,
    pub title: Label<16>,
}

pub struct ExactLabel;

impl worth_query_decl::WorthExtractor for ExactLabel {
    type Key = worth_query_decl::BoundedString<16>;
    const NAME: &'static str = "assembly.exact_label";

    fn extract(content: &[u8]) -> Result<Vec<Self::Key>, worth_query_decl::Error> {
        let text = String::from_utf8_lossy(content);
        Ok(vec![worth_query_decl::BoundedString::new(text.as_ref())?])
    }
}

#[derive(WorthIndex)]
#[worth(name = "assembly.titles", on = Tag, postings(title), extract = ExactLabel)]
pub struct Titles;

#[derive(WorthAction)]
#[worth(name = "assembly.tag_step", writes(Container, Root, Step, Tag))]
pub struct TagStep {}

impl<P: ProgramScope> worth_query_host::InstalledAction<P> for TagStep
where
    P: Declares<Entity, Container>
        + Declares<Entity, Root>
        + Declares<Entity, Step>
        + Declares<Entity, Tag>,
{
    type Output = EntityRef<Root>;
    type Refusal = worth_query_host::Error;

    fn apply(
        d: &mut worth_query_host::Draft<'_, P, Self>,
        _: Self,
        _: &P::Resources,
    ) -> Result<Self::Output, Self::Refusal> {
        let container = d.insert(Container { size: 3 })?;
        let root = d.insert(Root { container })?;
        d.insert(Step {
            container,
            offset: 1,
            cost: 0,
        })?;
        d.insert(Tag {
            root,
            title: Label::new("Blue")?,
        })?;
        Ok(root)
    }
}

#[derive(WorthPathProducer)]
#[worth(name = "assembly.unlisted", root = Root, start = Root::CONTAINER,
    inward = Inner, steps = Members, row = PlacedPath, max_depth = 64, probes(Titles))]
pub struct Unlisted;

#[derive(WorthPathProducer)]
#[worth(name = "assembly.listed", root = Root, start = Root::CONTAINER,
    inward = Inner, steps = Members, row = PlacedPath, max_depth = 64, probes(Titles),
    reads(Tag::TITLE), labels(Tag::TITLE))]
pub struct ListedTitles;

macro_rules! probe {
    ($producer:ident) => {{
        worth_program! {
            pub struct Tagged;
            name: "assembly.tagged",


    declare: [Members, Titles, ProjectedAreas, Container, Root, Step, Tag, PlacedPath, TagStep, $producer, Inner],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }
        let home =
            worth_query_open::HomeBuilder::<Tagged>::new(RamMedia::new(&RamDisk::new()), config())
                .bind_path_producer::<$producer>(|reads, at| {
                    let matched =
                        reads.probe::<Titles>(at.root, worth_query_decl::lowering::SetProbe::Exact(worth_query_decl::BoundedString::new("Blue").unwrap()))?;
                    if matched.is_empty() {
                        return Ok(None);
                    }
                    Ok(Some(Reached {
                        row: PlacedPathOpen {
                            pose: 7,
                            area: area(7),
                        },
                        below: Below::Stop,
                    }))
                })
                .open()
                .unwrap()
                .0;
        let who = principal(&home, "builder", EDITOR);
        let s = home.session(who).unwrap();
        s.act(Run::fresh(TagStep {}))
        .and_then(worth_query_host::Acted::executed)
        .map(|(root, _)| {
            let query = (root, area(7));
            let pin = s.pin().unwrap();
            pin.settled::<ProjectedAreas>(query).unwrap().into_parts()
        })
    }};
}

#[test]
fn a_path_cannot_probe_an_undeclared_label_index() {
    let refused = probe!(Unlisted).err().unwrap();
    assert!(
        matches!(
            worth_query_runtime::error_inner(&refused),
            worth_query_runtime::ErrorInner::ProducerDefect {
                producer: Unlisted::NAME,
                defect: worth_relational::ProducerDefect::Undeclared,
                ..
            }
        ),
        "{refused:?}"
    );
}

#[test]
fn a_path_declaring_the_label_can_probe_its_index() {
    let (hits, gaps) = probe!(ListedTitles).unwrap();
    assert!(gaps.is_empty());
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].1.decode().unwrap().pose, 7);
}
