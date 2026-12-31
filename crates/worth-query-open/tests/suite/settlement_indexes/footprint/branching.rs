//! Authored revisions form a diamond. Each revision mutates the text
//! length at its parents' cursors and publishes an indexed span. A terminal
//! projection publishes a marker for each span after the ranks settle.
use super::*;
use worth_query_host::SnapshotRead;

#[derive(WorthEntity)]
#[worth(name="document.revision",disclosed_with=Track)]
pub struct Revision {
    pub document: EntityRef<Track>,
    pub rank: u64,
    pub cursor: i64,
    pub start: i64,
    #[worth(weak_ref = "the source revision can be deleted")]
    pub parent: Option<EntityRef<Revision>>,
    #[worth(weak_ref = "the other side of a join can be deleted")]
    pub merge: Option<EntityRef<Revision>>,
    pub scoped: bool,
}
#[derive(WorthAction)]
#[worth(name = "document.edit", writes(Track, Revision))]
pub struct Revise {}
#[derive(WorthProducer)]
#[worth(name="document.transform", subject = Revision, output=u64, rank=Revision::RANK, owner=Revision::DOCUMENT, reads(Revision::{CURSOR, DOCUMENT, MERGE, PARENT, SCOPED}), reads_earlier(Span::LABEL), probes_earlier(Windows))]
pub struct Transform;
#[derive(WorthProducer)]
#[worth(name="document.project", subject = Revision, output=u64, emits(Span), rank=Revision::RANK, owner=Revision::DOCUMENT, uses(Transform), reads(Revision::START))]
pub struct Project;
#[derive(WorthProducer)]
#[worth(name="document.annotate", subject = Span, output=i64, emits(Marker), reads(Span::{LABEL, START}))]
pub struct Annotate;
#[worth_query_host::action(
    name = "document.revisions.set_revision_start",
    writes(Revision::START)
)]
pub fn set_revision_start(
    d: &mut worth_query_host::Draft<'_, Revisions, SetRevisionStart>,
    row: worth_query_decl::EntityRef<Revision>,
    value: i64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Revision::START, value)
}

#[worth_query_host::action(
    name = "document.revisions.set_revision_parent",
    writes(Revision::PARENT)
)]
pub fn set_revision_parent(
    d: &mut worth_query_host::Draft<'_, Revisions, SetRevisionParent>,
    row: worth_query_decl::EntityRef<Revision>,
    value: Option<EntityRef<Revision>>,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Revision::PARENT, value)
}

#[worth_query_host::action(
    name = "document.revisions.set_revision_scoped",
    writes(Revision::SCOPED)
)]
pub fn set_revision_scoped(
    d: &mut worth_query_host::Draft<'_, Revisions, SetRevisionScoped>,
    row: worth_query_decl::EntityRef<Revision>,
    value: bool,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Revision::SCOPED, value)
}

#[worth_query_host::action(
    name = "document.revisions.act_a_moved_span_wakes_the_diamond_but_not_the_sibling",
    writes(Track, Revision)
)]
pub fn act_a_moved_span_wakes_the_diamond_but_not_the_sibling(
    d: &mut worth_query_host::Draft<'_, Revisions, ActAMovedSpanWakesTheDiamondButNotTheSibling>,
) -> Result<
    (
        worth_query_decl::EntityRef<Revision>,
        worth_query_decl::EntityRef<Revision>,
        worth_query_decl::EntityRef<Revision>,
        worth_query_decl::EntityRef<Revision>,
    ),
    worth_query_host::Error,
> {
    let doc = d.insert(Track {
        calendar: 1,
        support: 1,
    })?;
    let base = d.insert(Revision {
        start: 90,
        ..revision(doc, 1, None)
    })?;
    let left = d.insert(revision(doc, 2, Some(base)))?;
    let right = d.insert(revision(doc, 3, Some(base)))?;
    let join = d.insert(Revision {
        merge: Some(right),
        ..revision(doc, 4, Some(left))
    })?;
    let sibling = d.insert(revision(doc, 5, None))?;
    Ok((base, left, join, sibling))
}

#[worth_query_host::action(
    name = "document.revisions.act_a_moved_span_wakes_the_diamond_but_not_the_sibling_2",
    writes(Track, Revision)
)]
pub fn act_a_moved_span_wakes_the_diamond_but_not_the_sibling_2(
    d: &mut worth_query_host::Draft<'_, Revisions, ActAMovedSpanWakesTheDiamondButNotTheSibling2>,
    sibling: worth_query_decl::EntityRef<Revision>,
    base: worth_query_decl::EntityRef<Revision>,
    left: worth_query_decl::EntityRef<Revision>,
) -> Result<(), worth_query_host::Error> {
    d.set(sibling, Revision::PARENT, Some(base))?;
    d.set(left, Revision::START, 10)
}

worth_program! {
    pub struct Revisions;
    name:"document.revisions",


    declare: [Windows, Track,Revision,Span,Marker, Transform,Project,Annotate, Revise, Markers, SetRevisionStart, SetRevisionParent, SetRevisionScoped, ActAMovedSpanWakesTheDiamondButNotTheSibling, ActAMovedSpanWakesTheDiamondButNotTheSibling2],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
type Id = EntityRef<Revision>;

fn revisions(calls: Calls, annotations: Arc<Mutex<Vec<i64>>>) -> Home<Revisions> {
    let projected = calls.clone();
    worth_query_open::HomeBuilder::<Revisions>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_footprint(Revision::RANK, 1, |rank| Footprint::Keys(vec![rank]))
        .bind_producer::<Transform>(move |r, id| {
            let rank = r.rank()?.unwrap();
            calls.lock().unwrap().push(rank);
            let mut value = rank;
            let doc = r.read_field(id, Revision::DOCUMENT)?;
            for parent in [
                r.read_field(id, Revision::PARENT)?,
                r.read_field(id, Revision::MERGE)?,
            ]
            .into_iter()
            .flatten()
            {
                let cursor = r.read_field(parent, Revision::CURSOR)?;
                let probe = cursor;
                let spans = if r.read_field(id, Revision::SCOPED)? {
                    r.earlier().probe::<Windows>(parent, probe)?
                } else {
                    r.earlier().probe::<Windows>(doc, probe)?
                };
                for span in spans {
                    value += r.earlier().read_field(span, Span::LABEL)?;
                }
            }
            Ok(value)
        })
        .bind_row_producer::<Project>(move |r, id, rows| {
            projected.lock().unwrap().push(r.rank()?.unwrap());
            let label = r.output::<Transform>(id)?.expect("a transformed revision");
            let start = r.read_field(id, Revision::START)?;
            rows.put(
                Ordinal(0),
                NewSpan {
                    start,
                    end: start + 1,
                    label,
                    area: area(0.),
                },
            )?;
            Ok(label)
        })
        .bind_row_producer::<Annotate>(move |r, id, rows| {
            let start = r.read_field(id, Span::START)?;
            annotations.lock().unwrap().push(start);
            let time = r.read_field(id, Span::LABEL)? as i64;
            rows.put(Ordinal(0), NewMarker { time })?;
            Ok(time)
        })
        .open()
        .unwrap()
        .0
}

fn revision(document: EntityRef<Track>, rank: u64, parent: Option<Id>) -> Revision {
    let cursor = rank as i64 * 10;
    Revision {
        document,
        rank,
        cursor,
        start: cursor,
        parent,
        merge: None,
        scoped: false,
    }
}

#[test]
fn a_moved_span_wakes_the_diamond_but_not_the_sibling() -> Result<(), Error> {
    let calls = Calls::default();
    let annotations = Arc::<Mutex<Vec<i64>>>::default();
    let home = revisions(calls.clone(), annotations.clone());
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who)?;
    let ((base, left, join, sibling), _) = s
        .act(Run::fresh(ActAMovedSpanWakesTheDiamondButNotTheSibling {}))?
        .executed()?;
    let observe = || -> Result<Vec<i64>, Error> {
        let pin = s.pin()?;
        let mut values = pin
            .query(Markers)?
            .rows()
            .iter()
            .map(|row| row.decode().map(|marker| marker.time))
            .collect::<Result<Vec<_>, _>>()?;
        values.sort_unstable();
        Ok(values)
    };
    assert_eq!(observe()?, [1, 2, 3, 5, 9]);
    calls.lock().unwrap().clear();
    annotations.lock().unwrap().clear();
    s.act(Run::fresh(SetRevisionStart {
        row: base,
        value: 10,
    }))?
    .executed()?;
    assert_eq!(observe()?, [1, 3, 4, 5, 11]);
    assert!(!calls.lock().unwrap().contains(&5));
    let mut starts = std::mem::take(&mut *annotations.lock().unwrap());
    starts.sort_unstable();
    starts.dedup();
    assert_eq!(starts, [10, 20, 30, 40]);
    let before = s.pin()?.commit();
    let back = s.act(Run::fresh(SetRevisionParent {
        row: base,
        value: Some(join),
    }));
    assert!(matches!(
        back,
        Err(ref __e) if __e.code() == "HOST_PRODUCER_DEFECT"));
    assert_eq!(s.pin()?.commit(), before);

    // The sibling now asks for the base alone. Moving left into the same
    // interval exposes the distinction between earlier and predecessor.
    s.act(Run::fresh(ActAMovedSpanWakesTheDiamondButNotTheSibling2 {
        sibling,
        base,
        left,
    }))?
    .executed()?;
    assert_eq!(s.pin()?.output::<Transform>(sibling)?, Some(5 + 1 + 3));
    let before = s.pin()?.commit();
    let scoped = s.act(Run::fresh(SetRevisionScoped {
        row: sibling,
        value: true,
    }));
    assert!(
        matches!(
            &scoped,
            Err(__e) if __e.code() == "HOST_PRODUCER_DEFECT"),
        "{scoped:?}"
    );
    assert_eq!(s.pin()?.commit(), before);
    Ok(())
}
