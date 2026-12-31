//! The same frames in a program that a stage footprint elsewhere opts into
//! refined ordering. There a reader run without the clean member that
//! publishes a stud can discover it through the tracked read.
use super::*;
use std::sync::{Arc, Mutex};
use worth_query_host::MAIN;
use worth_query_ops::OpsCommittedExt;

#[derive(WorthEntity)]
#[worth(name = "framing.sheet")]
pub struct Sheet {
    pub number: u64,
}

#[derive(WorthEntity)]
#[worth(name = "framing.line", disclosed_with = Sheet)]
pub struct Line {
    pub sheet: EntityRef<Sheet>,
    pub position: u64,
}

#[derive(WorthProducer)]
#[worth(name = "framing.offset", subject = Line, output = u64, rank = Line::POSITION, owner = Line::SHEET, reads(Line::POSITION))]
pub struct Offset;

#[derive(WorthProducer)]
#[worth(name = "framing.dimension", subject = Line, output = u64, rank = Line::POSITION, owner = Line::SHEET, footprint = Offset, reads(Line::POSITION), uses(Offset))]
pub struct Dimension;

worth_program! {
    pub struct RefinedFraming;
    name: "framing.refined",



    declare: [Frame, Member, Stud, Sheet, Line, Layout, Trace, Offset, Dimension, Build, StudNames, Studs],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The member that also reads a stud's length, and the stud it reads.
type Peek = Arc<Mutex<Option<(EntityRef<Member>, EntityRef<Stud>)>>>;

fn refined(peek: &Peek) -> Home<RefinedFraming> {
    let peek = peek.clone();
    builder_of::<RefinedFraming>(&RamDisk::new())
        .bind_row_producer::<Layout>(move |r, id, rows| {
            let mut total = layout(r, id, rows)?;
            let peeked = *peek.lock().unwrap();
            if let Some((reader, stud)) = peeked
                && reader == id
            {
                total += r.read_field(stud, Stud::LENGTH)?;
            }
            Ok(total)
        })
        .bind_producer::<Trace>(|_, _| Ok(0))
        .bind_producer::<Offset>(|r, id| Ok(r.read_field(id, Line::POSITION)?))
        .bind_producer::<Dimension>(|r, id| Ok(r.output::<Offset>(id)?.unwrap_or_default()))
        .bind_footprint(Line::POSITION, 1, |at| Footprint::Keys(vec![at]))
        .bind_stage_footprint::<Dimension>(1, |at| Footprint::Keys(vec![at]).into())
        .open()
        .unwrap()
        .0
}

#[test]
fn a_reader_discovers_a_clean_publishers_unnamed_stud() {
    let peek = Peek::default();
    let w = setup_in(refined(&peek), &["a:5=s", "b:3=t", ""]);
    let (a, b) = (w.stud("a"), w.stud("b"));
    w.edit(&[(2, Edit::Host(Some(a)))]).unwrap();
    // Only the reader runs: its footprint names the stud it reads.
    *peek.lock().unwrap() = Some((w.members[2], a));
    let receipt = w.edit(&[(2, Edit::Bias(1))]).unwrap();
    assert_eq!(receipt.derived().dag_nodes_executed, 1);
    assert_eq!(w.output(2), 11);
    *peek.lock().unwrap() = Some((w.members[2], b));
    w.edit(&[(2, Edit::Bias(2))]).unwrap();
    assert_eq!(w.output(2), 10);
    w.edit(&[(2, Edit::Host(Some(b))), (2, Edit::Bias(2))])
        .unwrap();
    assert_eq!(w.output(2), 8);
}

/// Member 1 publishes stud `a`, which member 2 reads. A gesture or a
/// branch hands `a` down to member 0 while main edits member 1, so landing
/// it wakes the reader while its last image names member 1 as publisher.
fn handed_down<P: Framed>(home: Home<P>, gesture: bool) -> [u64; 2] {
    let w = setup_in(home, &["", "a:5=s", ""]);
    let a = w.stud("a");
    w.edit(&[(2, Edit::Host(Some(a)))]).unwrap();
    let steps = [(1, ""), (0, "a:7=s")];
    let land = if gesture {
        let g = w.s.begin_gesture().unwrap();
        for (at, plan) in steps {
            g.act(Run::fresh(Build {
                ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SetPlan {
                    member: w.members[at],
                    plan: text(plan),
                }])
                .unwrap(),
            }))
            .and_then(Acted::executed)
            .unwrap();
        }
        w.edit(&[(1, Edit::Bias(3))]).unwrap();
        assert_eq!(w.output(2), 5);
        g.adopt(None).map(drop)
    } else {
        let branches = w.s.branches();
        let source = branches.create("hand-down").unwrap();
        branches.switch(source).unwrap();
        for (at, plan) in steps {
            w.edit(&[(at, Edit::Plan(plan))]).unwrap();
        }
        branches.switch(MAIN).unwrap();
        w.edit(&[(1, Edit::Bias(3))]).unwrap();
        assert_eq!(w.output(2), 5);
        branches.merge_branch(source, None, None).map(drop)
    };
    land.unwrap();
    assert_eq!(w.stud("a"), a);
    [w.output(1), w.output(2)]
}

#[test]
fn a_reader_woken_by_a_landed_hand_down_reads_the_stud_it_names() {
    for gesture in [false, true] {
        assert_eq!(handed_down(open(&RamDisk::new()), gesture), [3, 7]);
        assert_eq!(handed_down(refined(&Peek::default()), gesture), [3, 7]);
    }
}
