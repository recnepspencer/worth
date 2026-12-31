use super::*;

pub(super) trait LayoutChoice:
    worth_query_decl::lowering::SettledProducer<
        Subject = Member,
        Door = worth_query_decl::lowering::RowWriter,
        Output = u64,
    > + Emits<Stud>
    + Sized
{
    fn keep(
        r: &mut ProducerReads<'_, Self>,
        id: EntityRef<Member>,
        frame: EntityRef<Frame>,
        change: Change,
        peg: Option<&EntityName>,
    ) -> Result<bool, ProducerStop>;
    fn size(
        r: &mut ProducerReads<'_, Self>,
        frame: EntityRef<Frame>,
    ) -> Result<Option<u64>, ProducerStop>;
}
impl LayoutChoice for Layout {
    fn keep(
        r: &mut ProducerReads<'_, Self>,
        id: EntityRef<Member>,
        frame: EntityRef<Frame>,
        change: Change,
        peg: Option<&EntityName>,
    ) -> Result<bool, ProducerStop> {
        Ok(match change {
            Change::ScoutedMove => unreachable!(),
            _ if r.read_field(id, Member::BIAS)? == 0 => true,
            Change::Retire => retired::<PegNames, _>(r, *peg.unwrap())?,
            Change::Revive => matches!(
                r.resolve_name::<PegNames>(*peg.unwrap(), NameSelection::Exact)?,
                ResolvedName::Exact(_)
            ),
            Change::Move | Change::MoveUnnamed { .. } => {
                let at = r.read_field(id, Member::BIAS)?;
                has_peg(r, frame, at)?
            }
        })
    }
    fn size(
        _r: &mut ProducerReads<'_, Self>,
        _frame: EntityRef<Frame>,
    ) -> Result<Option<u64>, ProducerStop> {
        Ok(None)
    }
}
impl LayoutChoice for ScoutedLayout {
    fn keep(
        r: &mut ProducerReads<'_, Self>,
        id: EntityRef<Member>,
        _frame: EntityRef<Frame>,
        _change: Change,
        _peg: Option<&EntityName>,
    ) -> Result<bool, ProducerStop> {
        Ok(r.output::<Scout>(id)?.unwrap() == 1)
    }
    fn size(
        r: &mut ProducerReads<'_, Self>,
        frame: EntityRef<Frame>,
    ) -> Result<Option<u64>, ProducerStop> {
        let larger = !r.probe::<Sizes>(frame, at_length(2))?.is_empty();
        Ok(Some(if larger { 2 } else { 1 }))
    }
}
pub(super) fn check<P, L, W>(builder: HomeBuilder<P>, change: Change)
where
    L: LayoutChoice
        + worth_query_decl::lowering::ReadsField<Member, <Member as worth_query_decl::lowering::GroupField<{ Member::POSITION.position() }>>::Marker>
        + worth_query_decl::lowering::ReadsField<Member, <Member as worth_query_decl::lowering::GroupField<{ Member::FRAME.position() }>>::Marker>
        + worth_query_decl::lowering::ReadsField<Member, <Member as worth_query_decl::lowering::GroupField<{ Member::PLAN.position() }>>::Marker>,
    W: worth_query_decl::lowering::SettledProducer<
            Subject = Member,
            Door = worth_query_decl::lowering::RowWriter,
            Output = u64,
        > + Emits<Peg>
        + worth_query_decl::lowering::ReadsField<Member, <Member as worth_query_decl::lowering::GroupField<{ Member::POSITION.position() }>>::Marker>
        + worth_query_decl::lowering::ReadsField<Member, <Member as worth_query_decl::lowering::GroupField<{ Member::PEGS.position() }>>::Marker>
        + worth_query_decl::lowering::ReadsField<Stud, <Stud as worth_query_decl::lowering::GroupField<{ Stud::LENGTH.position() }>>::Marker>,
    P: WorthProgram
        + Declares<Entity, Member>
        + Declares<Entity, Frame>
        + Declares<Entity, Stud>
        + Declares<Action, Annotate>
        + Declares<Relation, Note>
        + Declares<Relation, Anchor>
        + Declares<Producer, L>
        + Declares<Producer, W>
        + Declares<Query, Studs>
        + Declares<Query, Pegs>,
{
    let name = Arc::new(OnceLock::new());
    let trigger = Arc::new(OnceLock::new());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (peg, stud, attempts) = (name.clone(), trigger.clone(), seen.clone());
    let home = builder
        .bind_footprint(Member::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
        .bind_row_producer::<L>(move |r, id, rows| {
            let frame = r.read_field(id, Member::FRAME)?;
            let rank = r.read_field(id, Member::POSITION)?;
            if rank == 1 {
                // Only Scout sees the moving probe in the three-stage programs.
                let keep = L::keep(r, id, frame, change, peg.get())?;
                attempts.lock().unwrap().push(keep);
                if !keep {
                    return Ok(rank);
                }
            }
            let plan = r.read_field(id, Member::PLAN)?;
            let size = if rank == 0 { L::size(r, frame)? } else { None };
            lay::<_, StudNames, _>(rows, plan.as_str(), |key, length| NewStud {
                key: text(key),
                length: size.unwrap_or(length),
            })?;
            Ok(rank)
        })
        .bind_row_producer::<W>(move |r, id, rows| {
            if r.read_field(id, Member::POSITION)? == 0 {
                let plan = if r.read_field(id, Member::PEGS)?.as_str().is_empty() {
                    "n:3=n0"
                } else {
                    match (change, r.read_field(*stud.get().unwrap(), Stud::LENGTH)?) {
                        (Change::Retire, 2) | (Change::Revive, 1) => "n:3!",
                        (Change::Move | Change::MoveUnnamed { .. } | Change::ScoutedMove, 2) => {
                            "n:4=n0"
                        }
                        _ => "n:3=n0",
                    }
                };
                lay::<_, PegNames, _>(rows, plan, |key, length| NewPeg {
                    key: text(key),
                    length,
                })?;
            }
            Ok(0)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "rigger", OWNER);
    let s = home.session(who).unwrap();
    let unnamed = matches!(change, Change::MoveUnnamed { .. });
    let block = matches!(change, Change::MoveUnnamed { block: true });
    let (out, _) = s
        .act(Run::fresh(Annotate::one(AnnotateOp::SeedFrameMembers {
            plans: vec![
                (0, text("t:1=t0")),
                (1, text(if unnamed { "s:3" } else { "s:3=s0" })),
            ],
        })))
        .and_then(Acted::executed)
        .unwrap();
    let (frame, first, second) = (out.frames[0], out.members[0], out.members[1]);
    let pin = s.pin().unwrap();
    let studs = pin.query(Studs).unwrap();
    trigger.set(studs.rows()[0].id().unwrap()).unwrap();
    let linked = studs.rows()[1].id().unwrap();
    assert_eq!(pin.name_of(linked.id()).unwrap().is_none(), unnamed);
    let n = pin.query(Pegs).unwrap().rows()[0].id().unwrap();
    name.set(pin.name_of(n.id()).unwrap().unwrap()).unwrap();
    // Subscribe the peg writer to t, so the layout change wakes it.
    let mut ops = vec![AnnotateOp::SetPegs {
        member: first,
        pegs: text("watch"),
    }];
    if matches!(
        change,
        Change::Move | Change::MoveUnnamed { .. } | Change::ScoutedMove
    ) {
        ops.push(AnnotateOp::SetBias {
            member: second,
            bias: 3,
        });
    }
    if block {
        ops.push(AnnotateOp::RelateAnchor {
            frame,
            stud: linked,
        });
    }
    ops.push(AnnotateOp::RelateNote {
        frame,
        stud: linked,
    });
    s.act(Run::fresh(Annotate {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap();
    let links = || {
        s.pin()
            .unwrap()
            .neighbors::<Note>(frame, 2)
            .unwrap()
            .rows()
            .map(|row| row.id().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(links(), [linked]);
    if change == Change::Revive {
        assert!(matches!(
            s.pin()
                .unwrap()
                .resolve_name(*name.get().unwrap(), NameSelection::Exact)
                .unwrap(),
            ResolvedName::Retired { .. }
        ));
    }
    seen.lock().unwrap().clear();
    let mut ops = Vec::new();
    if change == Change::ScoutedMove {
        ops.push(AnnotateOp::SetBias {
            member: first,
            bias: 1,
        });
    } else {
        ops.push(AnnotateOp::SetPlan {
            member: first,
            plan: text("t:2=t0"),
        });
    }
    ops.push(AnnotateOp::SetBias {
        member: second,
        bias: 4,
    });
    s.act(Run::fresh(Annotate {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap();
    let attempts = seen.lock().unwrap();
    assert_eq!(attempts.first(), Some(&false));
    assert_eq!(attempts.last(), Some(&true));
    let restored = s.pin().unwrap().query(Studs).unwrap().rows()[1]
        .id()
        .unwrap();
    assert_eq!((restored, links()), (linked, vec![linked]));
    if block {
        let pin = s.pin().unwrap();
        let anchors = pin.neighbors::<Anchor>(frame, 2).unwrap();
        assert_eq!(
            anchors
                .rows()
                .map(|row| row.id().unwrap())
                .collect::<Vec<_>>(),
            [linked]
        );
    }
}
