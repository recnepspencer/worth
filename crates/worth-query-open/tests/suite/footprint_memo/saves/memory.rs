//! Saving an answer costs memory for what it still has to write, not for
//! all it was computed from.
#![cfg(target_os = "linux")]

use super::*;
use worth_query_open::MemoBudget;
use worth_query_ops::OpsHome;

const CHILDREN: u8 = 32;
const EACH: usize = 4 << 20;

/// This process's `field` of `/proc/self/status`, in bytes.
fn memory(field: &str) -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find_map(|line| line.strip_prefix(field));
    let kib = line.unwrap().trim_start_matches(':').trim();
    kib.trim_end_matches(" kB").parse::<usize>().unwrap() << 10
}

#[test]
fn children_already_saved_are_not_held_while_their_parent_is_saved() {
    let disk = RamDisk::new();
    let open = || {
        let budget = MemoBudget::entries(2.try_into().unwrap());
        watched(RamMedia::new(&disk), config().memo_budget(budget), |_| ())
    };
    let home = open();
    let who = principal(&home, "weaver", OWNER);
    home.close().unwrap();
    drop(home);
    // A home keeps what it wrote in memory, so each child has its own.
    let each = u32::try_from(EACH).unwrap();
    let wide = |at: u8| Weft::Wide(each + u32::from(at));
    for at in 0..CHILDREN {
        let home = open();
        let pin = home.session(who).unwrap().pin().unwrap();
        home.save::<Cloth>(&pin, wide(at)).unwrap();
        drop(pin);
        home.close().unwrap();
    }
    let home = open();
    let pin = home.session(who).unwrap().pin().unwrap();
    let bolt = Weft::over((0..CHILDREN).map(wide), 1);
    let ask = || pin.once::<Cloth>(bolt.clone()).unwrap();
    // The bolt alone ran: every child was saved.
    assert_eq!(runs::<Loom, Cloth, _>(&home, &pin, ask), (cloth(1), 1));

    // Forget the peak so far.
    std::fs::write("/proc/self/clear_refs", "5").unwrap();
    let before = memory("VmRSS");
    let writes = OpsHome::new(&home).media_counters().writes;
    let (_, ran) = persist_weft(&home, &pin, bolt.clone());
    assert!(!ran, "it was in memory");
    assert!(
        OpsHome::new(&home).media_counters().writes > writes,
        "it was saved now"
    );
    let held = memory("VmHWM").saturating_sub(before);
    let all = usize::from(CHILDREN) * EACH;
    assert!(held < all / 2, "{held} of {all} bytes at once");
}
