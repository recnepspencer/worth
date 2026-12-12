#![allow(clippy::all, clippy::pedantic, warnings)]
use bank_program::*; use std::time::Instant; use worth_query_host::*;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    const HOME: HomeId = HomeId::from_bytes([1; 16]); const SCOPE: ScopeKey = ScopeKey::new(0);
    let cfg = || HomeConfig::server_default(HOME, CursorKey::new([2; 32]));
    let (sd, rd) = (RamDisk::new(), RamDisk::new());
    let (home, _) = Home::<Bank>::builder(RamMedia::new(&sd), cfg()).on_schedule::<Update>(|_, _| Ok(())).open()?;
    let g = home.governance(); let who = g.register_principal(b"peer")?;
    let ab = Operations::Replicate.ability();
    let site = ReplicaSite::new([3; 32], [4; 32], 1, ab, [5; 32], (b"s", b"c"))?;
    g.grant(&Grant::allow(g.grant_id(b"b"), who, Rights::of(&[Ability::Enter, Ability::Commit, Ability::Read, Ability::Write]), GrantTarget::Branch(MAIN)))?;
    g.grant(&Grant::allow(g.grant_id(b"s"), who, Rights::of(&[Ability::Read, Ability::Write]), GrantTarget::Scope(SCOPE)))?;
    g.grant(&Grant::allow(g.grant_id(b"r"), who, Rights::of(&[ab]), site.target(HOME)))?;
    let s = home.session(who)?;
    let row = s.act::<Update, _>(Run::Fresh, who, None, |d| { d.in_scope(SCOPE); let owner = d.insert(Customer { number: 1 })?; d.insert(Account { owner, region: 4, balance: 50, note: 9, tax: 42 }) })?.executed()?.0;
    let src = home.replica_source(site.clone())?;
    let mut r = Home::<Bank>::builder(RamMedia::new(&rd), cfg()).open_replica(site.clone())?;
    let pull = |r: &ReadReplica<Bank>| -> Result<(), Box<dyn std::error::Error>> { while let Some((_, b)) = src.next(who, &r.resume()?)? { r.receive(&b)?; r.apply()?; } Ok(()) };
    pull(&r)?;
    let mut n = 0i64;
    for target in [2_000i64, 8_000, 32_000] {
        while n < target { s.act::<Update, _>(Run::Fresh, who, None, |d| d.set(row, Account::BALANCE, n))?.executed()?; n += 1; if n % 500 == 0 { pull(&r)?; } }
        home.checkpoint()?;
        drop(r);
        let wal = |d: &RamDisk| (1..200_000u64).map_while(|_| Some(0u64)).take(0).sum::<u64>() + worth_query_host::Media::list(&RamMedia::new(d), "wal").unwrap().iter().map(|f| worth_query_host::Media::stat(&RamMedia::new(d), &format!("wal/{f}")).unwrap().unwrap_or(0)).sum::<u64>();
        let t = Instant::now();
        r = Home::<Bank>::builder(RamMedia::new(&rd), cfg()).open_replica(site.clone())?;
        println!("after {n} commits: follower reopen {} ms, follower WAL {} KiB, source WAL after its checkpoint {} KiB", t.elapsed().as_millis(), wal(&rd) / 1024, wal(&sd) / 1024);
    }
    Ok(())
}
