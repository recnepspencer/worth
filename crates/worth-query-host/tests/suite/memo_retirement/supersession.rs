use super::*;

#[test]
fn memos_of_a_superseded_program_version_retire_and_the_installed_versions_stay_warm() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home: Home<Press> = ran.open(&disk, config());
    let presser = session(&home);
    let ids = plates(&presser, 4);
    persist(&home, &presser.pin().unwrap(), &ids);
    drop(presser);

    let home: Home<NextPress> = ran.cold(&disk, home);
    let presser = session(&home);
    let head = presser.pin().unwrap().commit();
    ran.take();
    persist(&home, &presser.pin().unwrap(), &ids[..2]);
    assert_eq!(ran.take(), [0, 1], "another version's memos answer nothing");
    assert_eq!(retire(&home, WHOLE), step(6, 4));
    assert_eq!(retire(&home, WHOLE), step(2, 0));
    drop(presser);

    let home: Home<NextPress> = ran.cold(&disk, home);
    let presser = session(&home);
    let pin = presser.pin().unwrap();
    assert_eq!(retire(&home, WHOLE), step(2, 0), "retired rows stay gone");
    assert_eq!(weights(&pin, &ids), [0, 1, 2, 3]);
    assert_eq!(ran.take(), [2, 3]);
    assert_eq!(pin.commit(), head);
    assert_eq!(sizes(&presser, &ids), [0, 1, 2, 3]);
}
