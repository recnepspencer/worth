//! A producer looks up a stud's name only as a row it may read: a stud of
//! another frame refuses a direct lookup. Resolution by name fails
//! exactly as one of a name never born does, so a producer that catches it
//! commits its fallback, before and after a cold reopen.
use super::*;

/// Which member looks up which stud's name.
type Lookup = Arc<Mutex<Option<(EntityId, EntityId)>>>;

/// The same token for the same answer, whoever looks it up.
fn token(name: Option<EntityName>) -> u64 {
    let fold = |hash: u64, byte: &u8| (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3);
    let text = format!("{name:?}");
    text.as_bytes().iter().fold(0xcbf2_9ce4_8422_2325, fold)
}

/// A stage after the studs, the member `lookup` names looks up its stud.
fn looked_up(lookup: &Lookup) -> Home<Framing> {
    let lookup = lookup.clone();
    let home = builder(&RamDisk::new()).bind_row_producer::<Layout>(layout);
    home.bind_producer::<Trace>(move |r, id| {
        r.read_field(id, Member::BIAS)?;
        let plan = *lookup.lock().unwrap();
        match plan {
            Some((at, stud)) if at == id.id() => Ok(token(r.name_of::<StudNames>(stud)?)),
            _ => Ok(0),
        }
    })
    .open()
    .unwrap()
    .0
}

/// Member `at` looks up `stud`, run by editing its bias to `bias`.
fn look(w: &World, lookup: &Lookup, (at, bias): (usize, u64), stud: EntityId) -> u64 {
    *lookup.lock().unwrap() = Some((w.members[at].id(), stud));
    w.edit(&[(at, Edit::Bias(bias))]).unwrap();
    traced_output(w, at)
}

#[test]
fn a_lookup_names_a_readable_stud_as_a_pinned_snapshot_does() {
    let lookup = Lookup::default();
    let w = setup_in(looked_up(&lookup), &["a:5=s b:1", "", ""]);
    let [a, b] = [w.stud("a"), w.stud("b")].map(EntityRef::id);
    let pin = w.s.pin().unwrap();
    let named = pin.name_of(a).unwrap();
    assert!(named.is_some());
    assert_eq!(look(&w, &lookup, (2, 1), a), token(named));
    // A stud emitted without a name has none.
    assert_eq!(look(&w, &lookup, (2, 2), b), token(None));
}

#[test]
fn a_stud_born_in_the_commit_is_named_for_the_next_stage() {
    let lookup = Lookup::default();
    let w = setup_in(looked_up(&lookup), &["c:1=c", "", ""]);
    let c = w.stud("c").id();
    let name = w.s.pin().unwrap().name_of(c).unwrap();
    w.edit(&[(0, Edit::Plan(""))]).unwrap();
    assert_eq!(look(&w, &lookup, (2, 1), c), token(None));
    // Born again, the stud wakes its lookup and is named when it runs.
    w.edit(&[(0, Edit::Plan("c:2=c"))]).unwrap();
    assert_eq!(traced_output(&w, 2), token(name));
    w.edit(&[(0, Edit::Plan("")), (2, Edit::Bias(2))]).unwrap();
    assert_eq!(traced_output(&w, 2), token(None));
    w.edit(&[(0, Edit::Plan("c:3=c")), (2, Edit::Bias(3))])
        .unwrap();
    assert_eq!(traced_output(&w, 2), token(name));
}

/// Retracts a stud from the first of `members` and births it again on
/// the second, each a commit.
fn hand(w: &World, members: [EntityRef<Member>; 2], birth: &str) {
    for (member, plan) in [(members[0], ""), (members[1], birth)] {
        w.s.act(Build {
            ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SetPlan {
                member,
                plan: text(plan),
            }])
            .unwrap(),
        })
        .unwrap();
    }
}

/// A stud keeps its id and name while it changes hands. Looked up from
/// its own frame, it answers that name throughout; from another frame a
/// direct row lookup refuses, whichever member holds it.
#[test]
fn a_stud_handed_over_keeps_its_name_only_for_its_own_frame() {
    let lookup = Lookup::default();
    let w = setup_in(looked_up(&lookup), &["a:3=a", "", ""]);
    let out =
        w.s.act(Build {
            ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SeedFrame {
                plans: vec![text("f:3=f"), text("")],
            }])
            .unwrap(),
        })
        .unwrap();
    let hidden = [out.members[0], out.members[1]];
    for (key, members, bias) in [("a", [w.members[0], w.members[1]], 1), ("f", hidden, 2)] {
        let stud = w.stud(key).id();
        let name = w.s.pin().unwrap().name_of(stud).unwrap();
        assert!(name.is_some());
        let seen = if key == "a" {
            assert_eq!(look(&w, &lookup, (2, bias), stud), token(name));
            token(name)
        } else {
            let before = traced_output(&w, 2);
            *lookup.lock().unwrap() = Some((w.members[2].id(), stud));
            let err = w.edit(&[(2, Edit::Bias(bias))]).err().unwrap();
            crate::suite::fixture::assert_outside_class(&err);
            before
        };
        let [moved, back] = [members, [members[1], members[0]]];
        for members in [moved, back] {
            hand(&w, members, &format!("{key}:4={key}"));
            assert_eq!(w.stud(key).id(), stud);
            assert_eq!(traced_output(&w, 2), seen);
        }
    }
}

/// Member 2 resolves the name of a stud of another frame, or one never
/// born, and commits a fallback if refused. What each attempt answers,
/// and whether the other frame's lineage moves run it.
fn caught(hidden: bool) -> Vec<String> {
    let disk = RamDisk::new();
    let tracer = Arc::new(Tracer::default());
    let open_caught = |tracer: &Arc<Tracer>| {
        let tracer = tracer.clone();
        let home = builder(&disk).bind_row_producer::<Layout>(layout);
        home.bind_producer::<Trace>(move |r, id| Ok(tracer.trace(r, id).unwrap_or(0)))
            .open()
            .unwrap()
            .0
    };
    let w = setup_in(open_caught(&tracer), &["a:5=s", "", ""]);
    let who = w.s.principal();
    let born = setup(&RamDisk::new(), &["f:3=f"]);
    let elsewhere = born.s.pin().unwrap().name_of(born.stud("f").id());
    let out =
        w.s.act(Build {
            ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SeedFrame {
                plans: vec![text(if hidden { "f:3=f" } else { "f:3" })],
            }])
            .unwrap(),
        })
        .unwrap();
    let other = out.members[0];
    let name = if hidden {
        w.s.pin().unwrap().name_of(w.stud("f").id()).unwrap()
    } else {
        elsewhere.unwrap()
    };
    let name = name.unwrap();
    *tracer.plan.lock().unwrap() = Some((w.members[2].id(), vec![name], Selection::All));
    let mut seen = vec![format!("{:?}", w.edit(&[(2, Edit::Bias(1))]).map(drop))];
    let runs = tracer.runs();
    let moved = if hidden { "g:1<f#1 h:1<f#2" } else { "g:1 h:1" };
    w.s.act(Build {
        ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SetPlan {
            member: other,
            plan: text(moved),
        }])
        .unwrap(),
    })
    .unwrap();
    seen.push(format!("{}", tracer.runs() - runs));
    let World {
        home,
        s,
        frame,
        members,
    } = w;
    drop(s);
    drop(home);
    let home = open_caught(&tracer);
    let s = home.session(who).unwrap();
    let w = World {
        home,
        s,
        frame,
        members,
    };
    seen.push(format!("{:?}", w.edit(&[(2, Edit::Bias(2))]).map(drop)));
    seen
}

#[test]
fn a_caught_hidden_name_commits_its_fallback_like_one_never_born_across_a_reopen() {
    let hidden = caught(true);
    assert_eq!(hidden, ["Ok(())", "0", "Ok(())"]);
    assert_eq!(hidden, caught(false));
}
