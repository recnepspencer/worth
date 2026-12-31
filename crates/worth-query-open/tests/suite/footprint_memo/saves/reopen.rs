use super::*;

#[test]
fn the_first_cold_read_compares_once_and_holds_the_answer_without_writing() {
    let disk = RamDisk::new();
    let id = {
        let home = open(RamMedia::new(&disk));
        let writer = session(&home);
        let id = spin(&writer, vec![SpinOp::InsertThreads { sizes: vec![7] }])[0];
        assert_eq!(persist(&home, &writer.pin().unwrap(), id), (cloth(7), true));
        // A commit the answer is not from, so its reads are compared.
        spin(&writer, vec![SpinOp::InsertThreads { sizes: vec![8] }]);
        id
    };
    let home = open(RamMedia::new(&disk));
    let pin = session(&home).pin().unwrap();
    let diag = worth_query_ops::OpsHome::new(&home).diagnostics();
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    for _ in 0..2 {
        assert_eq!(seen(&home, &pin, &Weft::Thread(id)), (cloth(7), false));
        let stats = diag.reading_stats();
        assert_eq!((stats.nodes, stats.admitted, stats.compared), (1, 1, 1));
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .media_counters()
                .since(&before)
                .writes,
            0
        );
    }
}
