use super::*;

#[test]
fn the_first_refused_charge_decides_over_a_pass_and_over_a_violation() {
    let refuse = |units| Err(interrupted(if units == 1 { "first" } else { "second" }));
    for violates in [false, true] {
        let edits = RuleBinding::changes::<BoundSlots>(move |changes| {
            hiding(violates, |units| changes.charge(units))
        });
        let check = RuleDecl::of::<BoundSlots>()
            .decided_by(Some(edits))
            .unwrap();
        let (lookup, adjacent) = (|_| Ok(None), |_, _, _| Ok(Vec::new()));
        assert_eq!(
            check.check_changes(&[], &[], &lookup, &adjacent, &refuse),
            Err(interrupted("first"))
        );
        let load = RuleBinding::invariant::<BoundLoad>(move |_, rows| {
            hiding(violates, |units| rows.charge(units))
        });
        let check = RuleDecl::of::<BoundLoad>().decided_by(Some(load)).unwrap();
        let reads = CheckReads {
            charge: &refuse,
            lookups: None,
        };
        assert_eq!(
            check.check(InvariantScope::ChildrenOf(bay(2)), &[], reads),
            Err(interrupted("first"))
        );
    }
}

/// A row the store holds in a shape its declaration cannot read is a fault
/// of the read, not a violation the rule found.
#[test]
fn an_unreadable_edit_decides_over_a_rule_that_hides_it() {
    let hides = RuleBinding::changes::<BoundSlots>(|changes| {
        drop(changes.changed::<Slot>());
        Ok(())
    });
    let check = RuleDecl::of::<BoundSlots>()
        .decided_by(Some(hides))
        .unwrap();
    let torn = StoredRow::new(slot(1, 1).entity(), PARTITION, vec![Some(Value::UInt(1))]);
    let decided = check.check_changes(
        &[(None, Some(torn))],
        &[],
        &|_| Ok(None),
        &|_, _, _| Ok(Vec::new()),
        &|_| Ok(()),
    );
    assert!(matches!(decided, Err(Error::Value(_))), "{decided:?}");
}

#[test]
fn a_program_admits_bound_rules_only_over_its_declared_rows() {
    let program = ProgramDecl::of::<Docks>().unwrap();
    let names: Vec<_> = program.parts().rules.iter().map(RuleDecl::name).collect();
    assert_eq!(names, ["dock.load", "dock.slots"]);
    assert_eq!(program.parts().rules[0].follows(), Vec::new());
    assert!(matches!(
        ProgramDecl::of::<Strays>(),
        Err(Error::Undeclared { by, missing, .. }) if by == "dock.loose_rows" && missing == "dock.loose"
    ));
}

#[test]
fn a_program_refuses_rules_over_its_entity_laid_out_otherwise() {
    assert_eq!(SwappedSlot::ENTITY.table(), Slot::ENTITY.table());
    assert_ne!(SwappedSlot::ENTITY, Slot::ENTITY);
    for (outcome, rule) in [
        (ProgramDecl::of::<SwappedBound>(), "dock.swapped_load"),
        (ProgramDecl::of::<SwappedDeclared>(), "dock.swapped_floor"),
    ] {
        assert!(matches!(
            outcome,
            Err(Error::InvalidDeclaration { item, reason })
                if item == rule && reason.contains("declared otherwise")
        ));
    }
}
