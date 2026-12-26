//! Reads computed elsewhere cannot be replayed on their own word, nor on a
//! proof made by hand. The lawful twin is `ui/lawful/replay_with_clear_reads.rs`.

use worth_signal::{Pending, Reads, ReadsClear, SettledRead, Tick};

fn slice(reads: &mut Reads<'_, u64, i64>, saved: &[SettledRead<u64>]) -> Result<i64, Pending> {
    reads.replay_exact(Tick::ZERO, saved);
    Ok(0)
}

fn forged(reads: &mut Reads<'_, u64, i64>, saved: &[SettledRead<u64>]) -> Result<i64, Pending> {
    let clear = ReadsClear { reads: saved };
    reads.replay_exact(Tick::ZERO, &clear);
    Ok(0)
}

fn main() {
    let _ = (slice, forged);
}
