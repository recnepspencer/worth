use super::*;
use crate::suite::one_job::DemandOnce;

#[test]
fn the_first_cold_read_compares_once_and_holds_the_answer_without_writing() {
    let disk = RamDisk::new();
    let id = {
        let home = open(RamMedia::new(&disk));
        let writer = session(&home);
        let id = spin(&writer, |w| w.insert(Thread { size: 7 }));
        assert_eq!(persist(&home, &writer.pin().unwrap(), id), (cloth(7), true));
        id
    };
    let home = open(RamMedia::new(&disk));
    let pin = session(&home).pin().unwrap();
    let diag = home.diagnostics();
    let before = home.media_counters();
    let rows = [id.id()];
    let reading = Reading::for_rows(b"cloth", &rows);
    for _ in 0..2 {
        let answer = pin
            .ask_once::<Cloth>(reading, |_, _| panic!("the durable value must stand"))
            .unwrap();
        assert_eq!(answer, cloth(7));
        let stats = diag.reading_stats();
        assert_eq!((stats.nodes, stats.admitted, stats.compared), (1, 1, 1));
        assert_eq!(home.media_counters().since(&before).writes, 0);
    }
}
