use super::*;

#[test]
fn undo_redo_fork_and_reopen_keep_each_branchs_ownership() {
    let disk = RamDisk::new();
    let (home, s, invoice) = start(&disk);
    let who = s.principal();
    let ids = lines(&s);
    let fees = charges(&s);
    change(&s, invoice, Invoice::QUANTITY, 1).unwrap();
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(lines(&s), ids);
    s.history().redo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(lines(&s), &ids[..1]);
    let fork = s.branches().create("alternative").unwrap();
    s.branches().switch(fork).unwrap();
    change(&s, invoice, Invoice::QUANTITY, 2).unwrap();
    let fork_ids = lines(&s);
    assert_ne!(fork_ids[1], ids[1]);
    s.branches().switch(MAIN).unwrap();
    assert_eq!(lines(&s), &ids[..1]);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(s);
    drop(home);
    let home = open(&disk);
    let s = home.session(who).unwrap();
    change(&s, invoice, Invoice::PRICE, 11).unwrap();
    assert_eq!(lines(&s), &ids[..1]);
    assert_eq!(charges(&s), &fees[..1]);
    s.branches().switch(fork).unwrap();
    change(&s, invoice, Invoice::PRICE, 12).unwrap();
    assert_eq!(lines(&s), fork_ids);
    assert_eq!(s.pin().unwrap().row(fork_ids[0]).unwrap().price, 12);
}

#[test]
fn replay_without_a_checkpoint_restores_keys_before_the_next_edit() {
    let disk = RamDisk::new();
    let (home, s, invoice) = start(&disk);
    let who = s.principal();
    let ids = lines(&s);
    let fees = charges(&s);
    drop(s);
    drop(home);
    disk.crash();
    let home = open(&disk);
    let s = home.session(who).unwrap();
    change(&s, invoice, Invoice::QUANTITY, 1).unwrap();
    assert_eq!(lines(&s), &ids[..1]);
    assert_eq!(charges(&s), &fees[..1]);
    change(&s, invoice, Invoice::PRICE, 15).unwrap();
    assert_eq!(s.pin().unwrap().output::<Tax>(fees[0]).unwrap(), Some(3));
}

#[test]
fn replacing_the_subject_releases_claims_but_never_reuses_its_keys() {
    let (_home, s, invoice) = start(&RamDisk::new());
    let ids = lines(&s);
    let fees = charges(&s);
    s.act(Run::fresh(s.principal(), Edit {}), |d, _| {
        d.delete(invoice)?;
        d.insert(Invoice {
            quantity: 2,
            price: 15,
            offset: 0,
            revision: 0,
        })
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(lines(&s).len(), 2);
    assert_eq!(charges(&s).len(), 2);
    assert!(lines(&s).iter().all(|id| !ids.contains(id)));
    assert!(charges(&s).iter().all(|id| !fees.contains(id)));
}
