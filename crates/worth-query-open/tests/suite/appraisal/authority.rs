use super::*;

#[test]
fn answer_requires_every_input_right_and_the_original_line() {
    let (home, s, lot) = world(&RamDisk::new());
    let fork = s.branches().create("other").unwrap();
    let row = ask(&s, lot);
    let asking = s.pin().unwrap().commit();
    let viewer = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let pin = viewer.pin().unwrap();
    assert!(pin.exists(lot).unwrap());
    assert!(pin.standing(row).unwrap().is_none());
    let absent = Row::new(worth_query_decl::EntityId::new(
        <Appraisal as worth_query_decl::lowering::WorthEntity>::ENTITY.table(),
        u64::MAX - 1,
        0,
    ))
    .unwrap();
    assert!(pin.standing(absent).unwrap().is_none());
    grant(
        &home,
        ("more", viewer.principal()),
        OWNER,
        GrantTarget::Scope(SCOPE),
    );
    current(&viewer.pin().unwrap(), row);
    s.branches().switch(fork).unwrap();
    assert!(s.pin().unwrap().standing(row).unwrap().is_none());
    s.branches().cherry_pick(asking).unwrap();
    assert!(s.pin().unwrap().standing(row).unwrap().is_none());
    s.branches().switch(MAIN).unwrap();
    current(&s.pin().unwrap(), row);
}

#[test]
fn a_draft_cannot_change_what_it_asked_or_relied_on() {
    let (_home, s, lot) = world(&RamDisk::new());
    let row = ask(&s, lot);
    for ask_again in [true, false] {
        let before = s.pin().unwrap().commit();
        let result = s.act(Run::fresh(EditOnLot {
            lot,
            ops: worth_query_decl::BoundedVec::new(vec![
                if ask_again {
                    BankOp::RequestAppraisal { lot }
                } else {
                    BankOp::RelyOnAppraisal {
                        row,
                        expect: Some(14),
                        set_note_to_price: None,
                    }
                },
                BankOp::SetSize { lot, size: 8 },
            ])
            .unwrap(),
        }));
        assert!(
            matches!(result, Err(ref __e) if __e.code() == "REL_ASKED_THEN_CHANGED"),
            "{result:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), before);
    }
    edit(
        &s,
        vec![BankOp::RelyOnAppraisal {
            row,
            expect: None,
            set_note_to_price: Some(lot),
        }],
    );
    assert_eq!(s.pin().unwrap().view(row).unwrap(), lot);
}

#[test]
fn the_authority_clock_expires_an_answer_without_a_commit() {
    let time = clock();
    let (_home, s, lot) = world_at(&RamDisk::new(), time.clone());
    let row = ask(&s, lot);
    let pin = s.pin().unwrap();
    current(&pin, row);
    time.advance(std::time::Duration::from_secs(89)).unwrap();
    assert!(
        matches!(pin.standing(row).unwrap(), Some(Standing::Expired { at }) if at == property().until)
    );
    assert_eq!(pin.commit(), s.pin().unwrap().commit());
}
