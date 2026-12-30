//! Saving an answer costs memory for what it still has to write, not for
//! all it was computed from.
#![cfg(target_os = "linux")]

use super::*;
use crate::suite::one_job::{DemandOnce, PersistOnce};
use worth_query_host::{MemoBudget, Work};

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
        let config = config().memo_budget(budget);
        Home::<Loom>::open(RamMedia::new(&disk), config).unwrap().0
    };
    let home = open();
    let who = principal(&home, "weaver", OWNER);
    home.close().unwrap();
    drop(home);
    // A home keeps what it wrote in memory, so each child has its own.
    let wide = |_: &Confined<'_, Loom>, _: &Work| Ok(InlineBytes::try_new(vec![7; EACH])?);
    for at in 0..CHILDREN {
        let home = open();
        let pin = home.session(who).unwrap().pin().unwrap();
        home.save::<Cloth>(&pin, Reading::for_rows(&[at], &[]), wide)
            .unwrap();
        drop(pin);
        home.close().unwrap();
    }
    let home = open();
    let pin = home.session(who).unwrap().pin().unwrap();
    let bolt = Reading::for_rows(b"bolt", &[]);
    pin.ask_once::<Cloth>(bolt, |r, _| {
        for at in 0..CHILDREN {
            r.produce::<Cloth>(Reading::for_rows(&[at], &[]), |_, _| panic!("it was saved"))?;
        }
        Ok(cloth(1))
    })
    .unwrap();

    // Forget the peak so far.
    std::fs::write("/proc/self/clear_refs", "5").unwrap();
    let before = memory("VmRSS");
    let writes = home.media_counters().writes;
    home.save::<Cloth>(&pin, bolt, |_, _| panic!("it was in memory"))
        .unwrap();
    assert!(home.media_counters().writes > writes, "it was saved now");
    let held = memory("VmHWM").saturating_sub(before);
    let all = usize::from(CHILDREN) * EACH;
    assert!(held < all / 2, "{held} of {all} bytes at once");
}
