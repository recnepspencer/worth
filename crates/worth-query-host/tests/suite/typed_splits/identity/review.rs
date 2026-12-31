use super::*;

#[test]
fn a_review_can_save_the_holder_collision_exposed_by_choosing_a_split() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let (s, parent, [root, a, b]) = setup(&home);
    let who = s.principal();
    let w = edit(&s, |draft| draft.insert(Parcel { area: 10 })).unwrap();
    let branches = s.branches();
    let source = branches.create("incoming").unwrap();
    branches.switch(source).unwrap();
    let incoming = edit(&s, |draft| {
        draft.split_entity::<Names, _>(parent, Role::Side, &[(ordinal(1), w), (ordinal(2), b)])
    })
    .unwrap();
    branches.switch(MAIN).unwrap();
    split(&s, parent, a, b, false);
    edit(&s, |draft| draft.name_entity(w, "lot.names", b"local")).unwrap();

    let first = branches.review(source).unwrap();
    let mut choices = first.clone();
    assert_eq!(first.conflicts().len(), 1);
    assert_eq!(first.conflicts()[0].entity(), root.id());
    choices
        .choose_edge(&first.conflicts()[0], Side::Source)
        .unwrap();
    let second = choices.clone().refresh().unwrap().0;
    assert_eq!(second.conflicts().len(), 1);
    let collision = &second.conflicts()[0];
    assert_eq!(collision.kind(), ConflictKind::HolderCollision);
    assert_eq!(collision.entity(), w.id());
    let mut choices = second.clone();
    choices.choose_edge(collision, Side::Source).unwrap();
    let complete = choices.clone().refresh().unwrap().0;
    assert!(complete.conflicts().is_empty());
    let digest = complete.digest();
    branches.save_merge_review_choices(&choices).unwrap();
    drop((first, second, complete, s, home));

    let home = open(&disk);
    let s = home.session(who).unwrap();
    let branches = s.branches();
    let draft = branches.resume_merge_review(source).unwrap().unwrap();
    let (saved, expected) = (draft.clone(), draft.digest());
    assert_eq!(expected, digest);
    assert_eq!(saved.clone().refresh().unwrap().0.digest(), digest);
    branches
        .ref_transaction()
        .unwrap()
        .land(saved.clone(), None)
        .unwrap();
    assert_eq!(s.pin().unwrap().name_of(w.id()).unwrap(), Some(incoming[0]));
}

#[test]
fn changing_a_split_descendant_reopens_the_parent_choice() {
    let home = open(&RamDisk::new());
    let (s, parent, [_, a, b]) = setup(&home);
    let branches = s.branches();
    let fork = branches.create("alternate").unwrap();
    split(&s, parent, a, b, false);
    branches.switch(fork).unwrap();
    let incoming = edit(&s, |w| {
        let c = w.insert(Parcel { area: 7 })?;
        let d = w.insert(Parcel { area: 13 })?;
        w.split_entity::<Names, _>(parent, Role::End, &[(ordinal(8), c), (ordinal(9), d)])
    })
    .unwrap();
    branches.switch(MAIN).unwrap();
    let old = branches.review(fork).unwrap();
    let mut choices = old.clone();
    choices
        .choose_edge(old.edge_conflicts().next().unwrap(), Side::Target)
        .unwrap();
    branches.switch(fork).unwrap();
    let (e, f) = edit(&s, |w| {
        Ok((w.insert(Parcel { area: 2 })?, w.insert(Parcel { area: 5 })?))
    })
    .unwrap();
    split(&s, incoming[0], e, f, false);
    branches.switch(MAIN).unwrap();
    let mut now = branches.review(fork).unwrap();
    let carried = now.carry(&choices).unwrap();
    assert_eq!(carried.edges.len(), 1);
    let question = &carried.edges[0];
    assert_eq!(now.chosen_edge(question).unwrap(), None);
    now.choose_edge(question, Side::Source).unwrap();
}
