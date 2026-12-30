//! Reopen between edits so each validation must reconstruct persisted evidence.
use crate::suite::fixture::{config, grant, principal, TurnedDown, Vault, EDITOR, SCOPE, VIEWER};
use crate::suite::lean_vectors::{definition, items, numbers, vector};
use crate::suite::one_job::{DemandOnce, PersistOnce};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthProducer,
    WorthSchema,
};
use worth_query_host::{
    Acted, Draft, Error, ExecutionStop, GrantTarget, Home, RamDisk, RamMedia, Reading, Run,
    ScopeKey, Session, SnapshotRead, Work,
};

#[derive(WorthSchema)]
#[worth(entity = "parts.node")]
pub struct Node {
    value: u64,
}

#[derive(WorthSchema)]
#[worth(entity="parts.child",disclosed_with=Node)]
pub struct Child {
    parent: EntityRef<Node>,
    value: u64,
}

#[derive(WorthSchema)]
#[worth(relation="parts.link",from=Node,to=Node)]
pub struct Link;

#[derive(WorthProducer)]
#[worth(producer="parts.total", evaluation=fresh, output=u64, reads(Node::VALUE, Child::PARENT, Vault::LABEL), outgoing(Link))]
pub struct Total;

/// A total that may be declined.
#[derive(WorthProducer)]
#[worth(producer="parts.audit", evaluation=fresh, output=u64, refusal=TurnedDown, reads(Node::VALUE), outgoing(Link))]
pub struct Audit;

#[derive(WorthProducer)]
#[worth(producer="parts.single", evaluation=fresh, output=u64, reads(Node::VALUE))]
pub struct Single;

#[derive(WorthAction)]
#[worth(action = "parts.edit", writes(Node, Child, Vault))]
pub struct Edit {}

#[derive(WorthAction)]
#[worth(action = "parts.connect", writes(Link))]
pub struct Connect {}

#[derive(WorthAction)]
#[worth(action = "parts.batch", writes_from(Edit, Connect))]
pub struct Batch {}

worth_program! {
    pub struct Parts;
    name:"parts",entities:[Node,Child,Vault],relations:[Link],actions:[Batch],
    producers:[Total,Audit,Single],authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Parts> {
    Home::open(RamMedia::new(disk), config()).unwrap().0
}
fn edit<T>(
    s: &Session<Parts>,
    f: impl FnMut(&mut Draft<'_, Parts, Batch>) -> Result<T, Error>,
) -> T {
    s.act::<Batch, _>(Run::Fresh, s.principal(), None, f)
        .and_then(Acted::executed)
        .unwrap()
        .0
}
fn dynamic(key: &[u8]) -> Reading<'_> {
    Reading::for_rows(key, &[]).with_dynamic_reads()
}

#[test]
fn disclosed_rows_and_incident_prefixes_match_the_proved_trace_across_reopens() {
    const MODEL: &str = include_str!("../../../../../proofs/lean/HostSoundness/DynamicReads.lean");
    let disk = RamDisk::new();
    let mut home = open(&disk);
    let writer = principal(&home, "writer", EDITOR);
    let reader = principal(&home, "reader", VIEWER);
    let private = ScopeKey::named("private");
    grant(
        &home,
        ("private", writer),
        EDITOR,
        GrantTarget::Scope(private),
    );
    let (owner, hidden) = edit(&home.session(writer).unwrap(), |d| {
        let mut d = d.subaction::<Edit>();
        Ok((
            d.insert(Node { value: 1 })?,
            d.in_scope(private).insert(Node { value: 8 })?,
        ))
    });
    let target = EntityRef::<Node>::keyed(SCOPE, b"target");
    let observe = |home: &Home<Parts>| {
        let pin = home.session(reader).unwrap().pin().unwrap();
        let mut runs = 0;
        let value = home
            .save::<Total>(&pin, dynamic(b"trace"), |r, _| {
                runs += 1;
                let row =
                    |id: EntityRef<Node>| Ok::<_, Error>(r.row_dynamic(id)?.map_or(0, |v| v.value));
                let ids = r.neighbors_dynamic::<Link>(owner, 8)?;
                assert!(ids.is_empty() || ids == [target]);
                Ok(row(target)? + row(hidden)? + 2 * ids.len() as u64)
            })
            .unwrap();
        (runs, value)
    };
    assert_eq!(observe(&home), (1, 0));
    let ops = numbers(definition(MODEL, "dynamicScript"));
    let expected = items(vector(MODEL, "dynamic_vector"));
    assert_eq!(ops.len(), expected.len());
    for (op, outcome) in ops.into_iter().zip(expected) {
        home.close().unwrap();
        drop(home);
        home = open(&disk);
        let s = home.session(writer).unwrap();
        match op {
            1 => assert_eq!(
                edit(&s, |d| d
                    .subaction::<Edit>()
                    .insert_keyed(b"target", Node { value: 4 })),
                target
            ),
            2 => edit(&s, |d| {
                d.subaction::<Connect>().relate::<Link>(owner, target)
            }),
            3 => edit(&s, |d| d.subaction::<Edit>().set(hidden, Node::VALUE, 9)),
            4 => edit(&s, |d| {
                d.subaction::<Connect>().unrelate::<Link>(owner, target)
            }),
            5 => grant(
                &home,
                ("reveal", reader),
                VIEWER,
                GrantTarget::Scope(private),
            ),
            6 => edit(&s, |d| d.subaction::<Edit>().set(target, Node::VALUE, 7)),
            7 => edit(&s, |d| d.subaction::<Edit>().delete(target)),
            _ => panic!("unknown operation"),
        }
        let [runs, value]: [u64; 2] = numbers(outcome).try_into().unwrap();
        assert_eq!(observe(&home), (runs, value), "op {op}");
        assert_eq!(observe(&home), (0, value));
    }
}

#[test]
fn discovery_needs_both_reading_permission_and_declared_types() {
    let home = open(&RamDisk::new());
    let pin = home
        .session(principal(&home, "reader", VIEWER))
        .unwrap()
        .pin()
        .unwrap();
    let id = EntityRef::<Node>::keyed(SCOPE, b"missing");
    assert_eq!(
        pin.ask_once::<Single>(dynamic(b"same"), |r, _| Ok(u64::from(
            r.row_dynamic(id)?.is_some()
        )))
        .unwrap(),
        0
    );
    let denied = pin.ask_once::<Single>(Reading::for_rows(b"same", &[]), |r, _| {
        Ok(u64::from(r.row_dynamic(id)?.is_some()))
    });
    assert!(matches!(denied, Err(Error::OutsideFootprint { .. })));
    let denied = pin.ask_once::<Single>(dynamic(b"links"), |r, _| {
        Ok(r.neighbors_dynamic::<Link>(id, 8)?.len() as u64)
    });
    assert!(matches!(denied, Err(Error::OutsideFootprint { .. })));
}

#[test]
fn typed_callbacks_cannot_hide_refused_dynamic_neighbors() {
    use worth_query_host::{Confined, Demanded};

    let home = open(&RamDisk::new());
    let pin = home
        .session(principal(&home, "reader", VIEWER))
        .unwrap()
        .pin()
        .unwrap();
    let id = EntityRef::<Node>::keyed(SCOPE, b"missing");
    let before = home.media_counters();
    let mut unexpected = Vec::new();
    for incoming in [false, true] {
        for translate in [false, true] {
            let key = [u8::from(incoming), u8::from(translate)];
            let reading = Reading::for_rows(&key, &[]);
            let count = |r: &Confined<'_, Parts>, _: &Work| {
                let ids = if incoming {
                    r.neighbors_in_dynamic::<Link>(id, 8)
                } else {
                    r.neighbors_dynamic::<Link>(id, 8)
                };
                let ids = if translate {
                    ids.map_err(|_| Demanded::Refused(TurnedDown::Because { code: 1 }))?
                } else {
                    ids.unwrap_or_default()
                };
                Ok(ids.len() as u64)
            };
            for result in [
                home.persist::<Audit>(&pin, reading, count),
                pin.demand::<Audit>(reading, count),
            ] {
                if !matches!(
                    result,
                    Err(Demanded::Host(Error::OutsideFootprint {
                        row: "parts.link",
                        ..
                    }))
                ) {
                    unexpected.push((incoming, translate, result));
                }
            }
        }
    }
    assert!(unexpected.is_empty(), "{unexpected:?}");
    assert_eq!(home.memo_stats().unwrap().resident, 0);
    assert_eq!(home.media_counters().since(&before).writes, 0);
}

#[test]
fn a_parent_handling_a_typed_dynamic_refusal_cannot_save_its_fallback() {
    use worth_query_host::Demanded;

    let home = open(&RamDisk::new());
    let pin = home
        .session(principal(&home, "reader", VIEWER))
        .unwrap()
        .pin()
        .unwrap();
    let id = EntityRef::<Node>::keyed(SCOPE, b"missing");
    let before = home.media_counters();
    let fallback = home.save::<Total>(&pin, dynamic(b"parent"), |parent, _| {
        let child = parent.produce::<Audit>(Reading::for_rows(b"child", &[]), |r, _| {
            Ok(r.neighbors_dynamic::<Link>(id, 8).unwrap_or_default().len() as u64)
        });
        assert!(matches!(
            child,
            Err(Demanded::Host(Error::OutsideFootprint { .. }))
        ));
        Ok(7)
    });
    assert_eq!(fallback.unwrap(), 7);
    assert_eq!(home.memo_stats().unwrap().resident, 0);
    assert_eq!(home.media_counters().since(&before).writes, 0);
}

#[test]
fn keyed_children_follow_the_owner_across_preview_and_commit() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let (a, b) = edit(&s, |d| {
        let mut d = d.subaction::<Edit>();
        Ok((d.insert(Node { value: 1 })?, d.insert(Node { value: 2 })?))
    });
    let observe = || {
        let mut runs = 0;
        let result = home
            .save::<Total>(&s.pin().unwrap(), dynamic(b"child"), |r, _| {
                runs += 1;
                Ok(u64::from(r.class_child_keyed::<Child>(a, b"x")?.is_some()))
            })
            .unwrap();
        (runs, result)
    };
    assert_eq!(observe(), (1, 0));
    let insert = |d: &mut Draft<'_, Parts, Batch>, parent| {
        d.subaction::<Edit>()
            .insert_class_child_keyed(parent, b"x", Child { parent, value: 3 })
    };
    // A new child under another owner leaves this absence valid.
    let other = edit(&s, |d| insert(d, b));
    assert_eq!(observe(), (0, 0));
    edit(&s, |d| d.subaction::<Edit>().set(other, Child::VALUE, 9));
    assert_eq!(observe(), (0, 0));
    s.preview_act::<Batch, _, _>(
        s.principal(),
        None,
        |d| insert(d, a),
        |id, p| {
            assert_eq!(p.class_child_keyed::<Child>(a, b"x")?, Some(id));
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(observe(), (0, 0));
    let id = edit(&s, |d| insert(d, a));
    assert_eq!(observe(), (1, 1));
    let pin = s.pin().unwrap();
    assert_eq!(pin.class_child_keyed::<Child>(a, b"x").unwrap(), Some(id));
    assert_eq!(pin.class_child_keyed::<Child>(a, b"y").unwrap(), None);
    edit(&s, |d| d.subaction::<Edit>().delete(other));
    assert_eq!(observe(), (0, 1));
    edit(&s, |d| d.subaction::<Edit>().delete(id));
    assert_eq!(observe(), (0, 0)); // The original absence is valid again.
}

#[test]
fn lazy_attachment_reads_are_bounded_released_and_skipped_on_hits() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let actor = principal(&home, "editor", EDITOR);
    let s = home.session(actor).unwrap();
    let mut writer = s.blobs().writer().unwrap();
    writer.push(b"abcd").unwrap();
    let upload = writer.commit().unwrap();
    let id = edit(&s, |d| {
        let mut d = d.subaction::<Edit>();
        let id = d.insert(Vault {
            label: crate::suite::fixture::text("v"),
            pin: None,
            drawing: None,
        })?;
        d.attach_blob(id, Vault::DRAWING, upload)?;
        Ok(id)
    });
    let observe = |home: &Home<Parts>| {
        let pin = home.session(actor).unwrap().pin().unwrap();
        let mut loads = 0;
        let value = home
            .save::<Total>(&pin, Reading::for_rows(b"blob", &[id.id()]), |r, _| {
                loads += 1;
                Ok(r.open_blob(id, Vault::DRAWING, 4, |reader| {
                    let mut bytes = [0; 4];
                    reader.read_exact(&mut bytes).unwrap();
                    Ok(u64::from(u32::from_le_bytes(bytes)))
                })?
                .unwrap())
            })
            .unwrap();
        assert_eq!(value, u64::from(u32::from_le_bytes(*b"abcd")));
        loads
    };
    assert_eq!(observe(&home), 1);
    assert_eq!(observe(&home), 0);
    drop(s);
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    assert_eq!(observe(&home), 0);
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let withheld = viewer
        .pin()
        .unwrap()
        .ask_once::<Total>(dynamic(b"withheld"), |r, _| {
            r.open_blob(id, Vault::DRAWING, 4, |_| -> Result<(), Error> {
                panic!("withheld bytes")
            })?;
            Ok(0)
        });
    assert!(matches!(withheld, Err(Error::Withheld { .. })));
    let pin = home.session(actor).unwrap().pin().unwrap();
    let refused = pin.ask_once::<Total>(dynamic(b"small"), |r, _| {
        r.open_blob(id, Vault::DRAWING, 3, |_| -> Result<(), Error> {
            panic!("over bound")
        })?;
        Ok(0)
    });
    assert_eq!(
        refused.unwrap_err().interruption(),
        Some(worth_query_host::Stop::Execution(
            ExecutionStop::BudgetExceeded
        ))
    );
    let result = pin.ask_once::<Total>(dynamic(b"revoke"), |r, _| {
        r.row_dynamic(id)?;
        r.open_blob(id, Vault::DRAWING, 4, |reader| {
            let mut byte = [0];
            reader.read_exact(&mut byte).unwrap();
            let g = home.governance();
            g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"editor"))?;
            Ok(())
        })?;
        Ok(1)
    });
    assert!(
        matches!(result, Err(Error::ReleaseUnavailable)),
        "{result:?}"
    );
}

#[test]
fn incoming_discovery_follows_only_the_returned_rows_in_a_composed_batch() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let (from, to) = edit(&s, |d| {
        let mut rows = d.subaction::<Edit>();
        let from = rows.insert(Node { value: 4 })?;
        let to = rows.insert(Node { value: 7 })?;
        d.subaction::<Connect>().relate::<Link>(from, to)?;
        Ok((from, to))
    });
    let observe = || {
        let mut runs = 0;
        let value = s
            .pin()
            .unwrap()
            .ask_once::<Total>(dynamic(b"incoming"), |r, _| {
                runs += 1;
                let mut total = 0;
                for id in r.neighbors_in_dynamic::<Link>(to, 8)? {
                    total += r.row_dynamic(id)?.unwrap().value;
                }
                Ok(total)
            })
            .unwrap();
        (runs, value)
    };
    assert_eq!(observe(), (1, 4));
    edit(&s, |d| d.subaction::<Edit>().set(to, Node::VALUE, 11));
    assert_eq!(observe(), (0, 4));
    edit(&s, |d| d.subaction::<Edit>().set(from, Node::VALUE, 12));
    assert_eq!(observe(), (1, 12));
    edit(&s, |d| d.subaction::<Connect>().unrelate::<Link>(from, to));
    assert_eq!(observe(), (1, 0));
}

#[test]
fn a_hidden_child_and_an_absent_child_leave_the_same_public_reading() {
    let world = |hidden_child: bool| {
        let home = open(&RamDisk::new());
        let writer = principal(&home, "writer", EDITOR);
        let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
        let private = ScopeKey::named("private");
        grant(
            &home,
            ("private", writer),
            EDITOR,
            GrantTarget::Scope(private),
        );
        let editor = home.session(writer).unwrap();
        let (visible, hidden) = edit(&editor, |d| {
            let mut d = d.subaction::<Edit>();
            Ok((
                d.insert(Node { value: 7 })?,
                d.in_scope(private).insert(Node { value: 8 })?,
            ))
        });
        let observe = || {
            let pin = reader.pin().unwrap();
            let mut runs = 0;
            let value = pin
                .ask_once::<Single>(Reading::for_rows(b"visible", &[visible.id()]), |r, _| {
                    runs += 1;
                    Ok(r.view(visible)?.value)
                })
                .unwrap();
            (runs, value, pin.disclosure_fingerprint().unwrap())
        };
        let (runs, value, posture) = observe();
        assert_eq!((runs, value), (1, 7));
        let child = hidden_child.then(|| {
            edit(&editor, |d| {
                let row = Child {
                    parent: hidden,
                    value: 1,
                };
                d.subaction::<Edit>()
                    .in_scope(private)
                    .insert_class_child_keyed(hidden, b"one", row)
            })
        });
        assert_eq!(observe(), (0, 7, posture));
        let pin = reader.pin().unwrap();
        assert_eq!(
            pin.class_child_keyed::<Child>(hidden, b"one").unwrap(),
            None
        );
        if let Some(child) = child {
            edit(&editor, |d| {
                d.subaction::<Edit>().in_scope(private).delete(child)
            });
        }
        let (runs, value, next) = observe();
        assert_eq!((runs, value, next), (0, 7, posture));
        (runs, value.to_le_bytes(), next)
    };
    assert_eq!(world(false), world(true));
}

#[test]
fn selected_fields_and_empty_regions_follow_the_proved_vector() {
    const MODEL: &str = include_str!("../../../../../proofs/lean/HostSoundness/DynamicReads.lean");
    let ops = numbers(definition(MODEL, "selectionScript"));
    let expected: Vec<_> = items(vector(MODEL, "selection_vector"))
        .into_iter()
        .map(|step| {
            let [runs, value]: [u64; 2] = numbers(step).try_into().unwrap();
            (runs, value)
        })
        .collect();
    for reopen in [false, true] {
        assert_eq!(super::selection::selection_trace(&ops, reopen), expected);
    }
}
