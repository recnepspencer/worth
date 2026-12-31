//! A clash that cannot be settled rests on a contact, itself settled from two
//! parts. Why it failed is told to a reader of all three parts only.
use super::*;
use worth_query_open::ProducerStop;
use worth_relational::ProducerDefect;

/// What `editor` of `scopes`, or the author, is refused with for bringing the
/// parts together when no clash of theirs can be settled.
fn refused(scopes: Option<&[ScopeKey]>) -> Error {
    let builder =
        worth_query_open::HomeBuilder::<Yard>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_pair_producer::<Touch>(|_, _, _| Ok(Some(ContactOpen { gap: 1 })), ())
            .bind_pair_producer::<Meet>(
                |_, _, _| Err(ProducerStop::from(worth_exec::Error::Cancelled).into()),
                (),
            );
    let home = reports::Reports::default()
        .install(builder)
        .open()
        .unwrap()
        .0;
    let world = enroll(home, &[]);
    let editor = scopes.map(|scopes| {
        let writes = &[Ability::Read, Ability::Write];
        let editor = entrant(&world.home, "editor");
        let on_main = ("editor on main", editor);
        grant(&world.home, on_main, writes, GrantTarget::Branch(MAIN));
        for scope in scopes {
            let label = format!("editor in {}", scope.get());
            let target = GrantTarget::Scope(*scope);
            grant(&world.home, (&label, editor), writes, target);
        }
        world.home.session(editor).unwrap()
    });
    let [first, second, third] = world.parts;
    edit_ops(
        &world.author,
        vec![YardOp::SetAgainst {
            part: third,
            against: Some(first.min(second)),
        }],
    );
    let session = editor.as_ref().unwrap_or(&world.author);
    let acted = session.act(Run::fresh(Edit {
        ops: worth_query_decl::BoundedVec::new(vec![
            YardOp::SetSpot {
                part: first,
                spot: Some(first),
            },
            YardOp::SetSpot {
                part: second,
                spot: Some(first),
            },
        ])
        .unwrap(),
    }));
    acted.map(drop).unwrap_err()
}

#[test]
fn a_failed_clash_is_told_only_to_a_reader_of_every_part_behind_it() {
    let told = |refused: Error| {
        let worth_query_runtime::ErrorInner::ProducerDefect {
            producer, defect, ..
        } = worth_query_runtime::error_into_inner(refused.clone())
        else {
            panic!("{refused:?}")
        };
        assert_eq!(producer, "yard.meet");
        assert_eq!(defect, ProducerDefect::LocalStopEscaped);
    };
    told(refused(None));
    told(refused(Some(&OWNERS)));
    let hidden = refused(Some(&OWNERS[..2]));
    assert!(
        matches!(hidden, ref e if e.code() == "HOST_RELEASE_UNAVAILABLE"),
        "{hidden:?}"
    );
}
