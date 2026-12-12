//! A receipt cannot stand in for the matching forward binding, even
//! when the original branch and its reverse label are both still live.
use super::*;
use worth_authz::BranchProtection;
use worth_relational::{BranchBinding, KeyedOutcome, KeyedRun, Reader, RecordEdit};
use worth_value::{InlineBytes, Value};

#[test]
fn replay_checks_the_declared_policy_and_the_actual_forward_name_record() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let who = principal(7);
    home.act(MAIN, |tx| {
        tx.set_principal(who, true)?;
        tx.grant(&Grant::allow(
            principal(10),
            who,
            Rights::of(&[Ability::Enter, Ability::Fork]),
            GrantTarget::Branch(MAIN),
        ))
    })
    .unwrap();
    let reader = Reader::new(who);
    let cut = home.expected_head(MAIN).unwrap();
    let key = ([42; 32], KeyedRun::NEVER_RETIRED);
    let name = RecordEdit::record_id("worth.host.branch-name", b"preview");
    let create = |protection| {
        home.fork_environment_keyed(
            MAIN,
            reader,
            ("preview", protection),
            key,
            cut,
            |edit, binding| {
                let line = binding.branch().get().to_le_bytes();
                let label = RecordEdit::record_id("worth.host.branch-label", &line);
                let mut forward = vec![Value::Bytes(InlineBytes::from_array(b"preview"))];
                forward.extend(binding.fields());
                edit.put(name, Some(forward));
                edit.put(
                    label,
                    Some(vec![
                        Value::Bytes(InlineBytes::from_array(&line)),
                        Value::Text("preview".into()),
                    ]),
                );
                Ok::<_, Error>(())
            },
        )
    };
    let policy = BranchProtection::open();
    let KeyedOutcome::Executed(id, _) = create(policy).unwrap() else {
        panic!("the first submission must publish")
    };
    assert!(matches!(
        create(policy.forbid_delete()),
        Ok(KeyedOutcome::Conflict)
    ));
    assert_eq!(home.created_environment(MAIN, reader, key).unwrap(), id);

    // Change only the forward ID. All creation metadata still matches.
    home.edit_records(|edit| {
        let row = edit.get(name)?.unwrap();
        let [tag, fields @ ..] = row.as_slice() else {
            panic!("missing key")
        };
        let mut binding = BranchBinding::decode(fields)?;
        let BranchBinding::Environment {
            branch,
            creator,
            source,
            head,
            generation,
            ..
        } = &mut binding
        else {
            panic!("missing creation")
        };
        assert_eq!((*branch, *creator, *source), (id, reader, MAIN));
        assert_eq!(
            (*head, *generation),
            (cut.head(), cut.movement_generation())
        );
        *branch = MAIN;
        let mut replacement = vec![tag.clone()];
        replacement.extend(binding.fields());
        edit.put(name, Some(replacement));
        Ok::<_, Error>(())
    })
    .unwrap();
    assert!(home.branch(id).is_ok());
    assert!(matches!(
        home.created_environment(MAIN, reader, key),
        Err(Error::CreationNoLongerVisible)
    ));
    assert!(matches!(
        create(policy),
        Err(Error::CreationNoLongerVisible)
    ));
}
