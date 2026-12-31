//! A member traces persistent names of studs. Each lookup and resolution is
//! a tracked read: the tracer re-runs when a traced name is born, split,
//! merged, kept by a merge or retired, never for a naming write elsewhere,
//! and it reads each name exactly as a pinned snapshot does.
use worth_query_ops::OpsCommittedExt;
mod lookups;
mod order;

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use worth_query_host::{EntityName, NameSelection, ResolvedName, SnapshotRead};
use worth_query_open::{ProducerReads, ProducerStop};

#[derive(Clone, Copy)]
enum Selection {
    All,
    Side(u64),
}

/// Which member traces which names, and how often it ran.
#[derive(Default)]
struct Tracer {
    plan: Mutex<Option<(EntityId, Vec<EntityName>, Selection)>>,
    runs: AtomicUsize,
}

/// The same digest of the same resolutions, whoever resolves them.
fn digest(resolved: impl IntoIterator<Item = ResolvedName<EntityId>>) -> u64 {
    let text: Vec<_> = resolved.into_iter().map(|r| format!("{r:?}")).collect();
    let fold = |hash: u64, byte: &u8| (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3);
    text.join(";")
        .as_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, fold)
}

impl Tracer {
    fn trace<
        C: worth_query_decl::lowering::ReadsNames<StudNames>
            + worth_query_decl::lowering::ReadsField<Member, <Member as worth_query_decl::lowering::GroupField<{ Member::BIAS.position() }>>::Marker>,
    >(
        &self,
        r: &mut ProducerReads<'_, C>,
        id: EntityRef<Member>,
    ) -> Result<u64, ProducerStop>{
        // The bias is read only so that editing it runs the tracer.
        r.read_field(id, Member::BIAS)?;
        let plan = self.plan.lock().unwrap().clone();
        let Some((_, names, selection)) = plan.filter(|(tracer, ..)| *tracer == id.id()) else {
            return Ok(0);
        };
        self.runs.fetch_add(1, SeqCst);
        let mut resolved = Vec::new();
        for name in names {
            resolved.push(match selection {
                Selection::All => {
                    r.resolve_name::<StudNames>(name, NameSelection::AllDescendants)?
                }
                Selection::Side(index) => {
                    r.resolve_side::<StudNames, _>(name, Role::Side, &Side { index })?
                }
            });
        }
        Ok(digest(resolved))
    }

    /// Member `at` traces the names of the studs keyed `keys` from now on.
    fn follow(&self, w: &World, at: usize, keys: &[&str], selection: Selection) {
        self.plan(w, at, keys, selection);
        w.edit(&[(at, Edit::Bias(1))]).unwrap();
    }

    fn plan(&self, w: &World, at: usize, keys: &[&str], selection: Selection) {
        let pin = w.s.pin().unwrap();
        let names = keys
            .iter()
            .map(|k| pin.name_of(w.stud(k).id()).unwrap().unwrap());
        *self.plan.lock().unwrap() = Some((w.members[at].id(), names.collect(), selection));
    }

    fn runs(&self) -> usize {
        self.runs.load(SeqCst)
    }

    /// What a pinned snapshot resolves for the traced names.
    fn pinned(&self, w: &World) -> u64 {
        let (_, names, selection) = self.plan.lock().unwrap().clone().unwrap();
        let pin = w.s.pin().unwrap();
        digest(names.into_iter().map(|name| {
            match selection {
                Selection::All => pin.resolve_name(name, NameSelection::AllDescendants),
                Selection::Side(index) => {
                    pin.resolve_side::<StudNames, _>(name, Role::Side, &Side { index })
                }
            }
            .unwrap()
        }))
    }
}

/// Tracing a stage after the studs settle.
fn traced(disk: &RamDisk, tracer: &Arc<Tracer>) -> Home<Framing> {
    let tracer = tracer.clone();
    let home = builder(disk).bind_row_producer::<Layout>(layout);
    let home = home.bind_producer::<Trace>(move |r, id| Ok(tracer.trace(r, id)?));
    home.open().unwrap().0
}

/// Tracing in the very stage that publishes the studs.
fn traced_in_layout(tracer: &Arc<Tracer>) -> Home<Framing> {
    let tracer = tracer.clone();
    let home = builder(&RamDisk::new()).bind_row_producer::<Layout>(move |r, id, rows| {
        Ok(layout(r, id, rows)? + tracer.trace(r, id)?)
    });
    home.bind_producer::<Trace>(|_, _| Ok(0)).open().unwrap().0
}

fn traced_output(w: &World, at: usize) -> u64 {
    let pin = w.s.pin().unwrap();
    pin.output::<Trace>(w.members[at]).unwrap().unwrap()
}

/// Lays out `plan` on member 0 and checks the tracer at member 2 ran
/// `reruns` times and resolved what a pinned snapshot resolves.
fn step(w: &World, tracer: &Tracer, plan: &str, reruns: usize) {
    let before = tracer.runs();
    w.edit(&[(0, Edit::Plan(plan))]).unwrap();
    assert_eq!(tracer.runs() - before, reruns, "{plan}");
    assert_eq!(traced_output(w, 2), tracer.pinned(w), "{plan}");
}

#[test]
fn a_traced_name_reruns_its_tracer_for_each_lineage_change_and_no_other() {
    let tracer = Arc::new(Tracer::default());
    let home = traced(&RamDisk::new(), &tracer);
    let w = setup_in(home, &["a:5=s b:1=t", "", ""]);
    tracer.follow(&w, 2, &["a", "b"], Selection::All);
    for (plan, reruns) in [
        ("a:6=s b:1=t", 0),
        // Retired with its row, then born again.
        ("b:1=t", 1),
        ("a:5=s b:1=t", 1),
        ("a:6<<a+b", 1),
        ("l:1<a#1 r:1<a#2", 1),
        ("m:2<l+r", 1),
        ("m:2!", 1),
        ("m:2! y:1=y", 0),
    ] {
        step(&w, &tracer, plan, reruns);
    }
}

#[test]
fn a_traced_side_selects_the_child_a_pinned_snapshot_selects() {
    for index in [1, 2, 3] {
        let tracer = Arc::new(Tracer::default());
        let home = traced(&RamDisk::new(), &tracer);
        let w = setup_in(home, &["a:5=s", "", ""]);
        tracer.follow(&w, 2, &["a"], Selection::Side(index));
        assert_eq!(traced_output(&w, 2), tracer.pinned(&w));
        step(&w, &tracer, "l:1<a#1 r:1<a#2", 1);
        step(&w, &tracer, "l:2<a#1 r:1<a#2", 0);
    }
}

#[test]
fn a_reopened_tracer_keeps_its_lineage_reads() {
    let disk = RamDisk::new();
    let tracer = Arc::new(Tracer::default());
    let w = setup_in(traced(&disk, &tracer), &["a:5=s", "", ""]);
    tracer.follow(&w, 2, &["a"], Selection::All);
    worth_query_ops::OpsHome::new(&w.home).checkpoint().unwrap();
    step(&w, &tracer, "l:1<a#1 r:1<a#2", 1);
    let World {
        home,
        s,
        frame,
        members,
    } = w;
    let who = s.principal();
    drop(s);
    drop(home);
    let plan = tracer.plan.lock().unwrap().clone();
    let tracer = Arc::new(Tracer::default());
    *tracer.plan.lock().unwrap() = plan;
    let home = traced(&disk, &tracer);
    let s = home.session(who).unwrap();
    let w = World {
        home,
        s,
        frame,
        members,
    };
    assert_eq!(traced_output(&w, 2), tracer.pinned(&w));
    let runs = tracer.runs();
    step(&w, &tracer, "l:2<a#1 r:1<a#2", 0);
    step(&w, &tracer, "m:2<l+r", 1);
    assert!(tracer.runs() > runs);
}

/// The tracer's frame cannot see a stud of another frame, so it reads the
/// stud's name as never born, whatever that frame does with it.
#[test]
fn a_name_held_in_another_frame_reads_like_one_never_born() {
    let seen: Vec<_> = ["f:3=f", "g:1<f#1 h:1<f#2", "f:3!", ""]
        .into_iter()
        .map(|hidden| {
            let tracer = Arc::new(Tracer::default());
            let home = traced(&RamDisk::new(), &tracer);
            let w = setup_in(home, &["a:5=s", "", ""]);
            let (out, _) =
                w.s.act(Run::fresh(Build {
                    ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SeedFrame {
                        plans: vec![text("f:3=f")],
                    }])
                    .unwrap(),
                }))
                .and_then(Acted::executed)
                .unwrap();
            let other = out.members[0];
            tracer.plan(&w, 2, &["f"], Selection::All);
            let before = format!("{:?}", w.edit(&[(2, Edit::Bias(1))]).unwrap_err());
            let runs = tracer.runs();
            // The other frame's lineage moves without running the tracer.
            w.s.act(Run::fresh(Build {
                ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SetPlan {
                    member: other,
                    plan: text(hidden),
                }])
                .unwrap(),
            }))
            .and_then(Acted::executed)
            .unwrap();
            assert_eq!(tracer.runs(), runs, "{hidden}");
            let after = format!("{:?}", w.edit(&[(2, Edit::Bias(2))]).unwrap_err());
            assert!(after.contains("MissingRow"), "{after}");
            (before, after)
        })
        .collect();
    assert!(seen.windows(2).all(|pair| pair[0] == pair[1]), "{seen:?}");
}

/// Names settle after every wave of the stage that plans them, and each
/// tracer that read them runs again, ending on the settled names, never on
/// the ones its own wave saw. A resolution reads each live holder as a row
/// in rank order: a tracer running in the same wave as the holder's
/// publisher discovers it if the declaration omitted it.
#[test]
fn a_tracer_in_the_publishing_stage_ends_on_the_settled_names() {
    for declared in [false, true] {
        let tracer = Arc::new(Tracer::default());
        let w = setup_in(traced_in_layout(&tracer), &["a:5=s", ""]);
        if declared {
            w.edit(&[(1, Edit::Host(Some(w.stud("a")))), (1, Edit::Blind(true))])
                .unwrap();
        }
        tracer.follow(&w, 1, &["a"], Selection::All);
        let before = tracer.pinned(&w);
        let both = [(0, Edit::Plan("l:1<a#1 r:1<a#2")), (1, Edit::Bias(2))];
        let runs = tracer.runs();
        let split = w.edit(&both).unwrap();
        assert_eq!(split.derived().dag_waves, 3);
        assert_eq!(tracer.runs() - runs, if declared { 2 } else { 3 });
        let pin = w.s.pin().unwrap();
        let output = pin.output::<Layout>(w.members[1]).unwrap().unwrap();
        assert_ne!(tracer.pinned(&w), before);
        assert_eq!(output, 2 + tracer.pinned(&w));
    }
}

/// A tracer a stage after the studs that sums the length of every stud
/// the traced name resolves to, reading each as a row.
fn measured(tracer: &Arc<Tracer>) -> Home<Framing> {
    let tracer = tracer.clone();
    let home = builder(&RamDisk::new()).bind_row_producer::<Layout>(layout);
    home.bind_producer::<Trace>(move |r, id| {
        r.read_field(id, Member::BIAS)?;
        let plan = tracer.plan.lock().unwrap().clone();
        let Some((_, names, _)) = plan.filter(|(at, ..)| *at == id.id()) else {
            return Ok(0);
        };
        let mut total = 0;
        for name in names {
            let held = match r.resolve_name::<StudNames>(name, NameSelection::AllDescendants)? {
                ResolvedName::Exact(one) => vec![one],
                ResolvedName::Plural(many) => many,
                ResolvedName::Retired { .. } | ResolvedName::Ambiguous { .. } => Vec::new(),
            };
            for stud in held {
                let stud = EntityRef::<Stud>::new(stud).unwrap();
                total += r.read_field(stud, Stud::LENGTH)?;
            }
        }
        Ok(total)
    })
    .open()
    .unwrap()
    .0
}

/// The stage after the studs reads every stud a resolution answers: each
/// is settled and stands, whatever its stage did to the name.
#[test]
fn a_later_stage_reads_each_stud_a_moved_name_resolves_to() {
    let tracer = Arc::new(Tracer::default());
    let w = setup_in(measured(&tracer), &["a:5=s b:1=t", "", ""]);
    tracer.follow(&w, 2, &["a"], Selection::All);
    assert_eq!(traced_output(&w, 2), 5);
    for (plan, length) in [
        // Retired with its row, then born again.
        ("b:1=t", 0),
        ("a:7=s b:1=t", 7),
        ("a:6<<a+b", 6),
        ("l:1<a#1 r:2<a#2", 3),
        ("m:4<l+r", 4),
        ("m:4!", 0),
    ] {
        w.edit(&[(0, Edit::Plan(plan))]).unwrap();
        assert_eq!(traced_output(&w, 2), length, "{plan}");
    }
}

#[test]
fn resolving_a_name_does_not_mask_a_separate_existence_read_of_its_holder() {
    let watched = Arc::<std::sync::OnceLock<(EntityName, EntityRef<Stud>)>>::default();
    let input = watched.clone();
    let home = builder(&RamDisk::new()).bind_row_producer::<Layout>(move |r, id, rows| {
        let bias = layout(r, id, rows)?;
        if let Some(&(name, stud)) = input.get() {
            assert_eq!(
                r.resolve_name::<StudNames>(name, NameSelection::Exact)?,
                ResolvedName::Exact(stud.id())
            );
            if bias == 2 {
                assert!(r.exists(stud)?);
            }
        }
        Ok(bias)
    });
    let home = home.bind_producer::<Trace>(|_, _| Ok(0)).open().unwrap().0;
    let w = setup_in(home, &["a:5=s", ""]);
    let stud = w.stud("a");
    let name = w.s.pin().unwrap().name_of(stud.id()).unwrap().unwrap();
    watched.set((name, stud)).unwrap();
    let resolve = w.edit(&[(1, Edit::Bias(1))]).unwrap();
    let exists = w.edit(&[(1, Edit::Bias(2))]).unwrap();
    assert_eq!(resolve.derived().dag_nodes_executed, 1);
    assert_eq!(exists.derived().dag_nodes_executed, 2);
}
