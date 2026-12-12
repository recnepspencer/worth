//! Review probe. `source DIR PORT [new|open]` and `follower DIR NAME PORT [new|open]`
//! are separate OS processes with separate directories and the system clock.
#![allow(clippy::all, clippy::pedantic, warnings)]
use bank_program::*;
use std::{error::Error as E, fs, io::{BufRead, Read, Write}, path::{Path, PathBuf}, sync::Arc, time::{Duration, Instant}};
use worth_net::*;
use worth_query_host::{*, Error as HErr};
type T<X = ()> = Result<X, Box<dyn E>>;
const HOME: HomeId = HomeId::from_bytes([1; 16]);
const SCOPE: ScopeKey = ScopeKey::new(0);

fn keys(dir: &Path, who: &str) -> T<(Vec<u8>, Vec<u8>)> {
    let (c, k) = (dir.join(format!("{who}.crt")), dir.join(format!("{who}.key")));
    if !c.exists() {
        let id = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
        fs::write(&k, id.signing_key.serialize_der())?;
        fs::write(&c, id.cert.der())?;
    }
    Ok((fs::read(c)?, fs::read(k)?))
}
fn identity(me: &(Vec<u8>, Vec<u8>), peer: &[u8]) -> T<Identity> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(peer.to_vec().into())?;
    Ok(Identity::new(vec![me.0.clone().into()], rustls::pki_types::PrivatePkcs8KeyDer::from(me.1.clone()).into(), roots))
}
fn config() -> HomeConfig { HomeConfig::server_default(HOME, CursorKey::new([2; 32])) }
fn site(s: &[u8], c: &[u8]) -> T<ReplicaSite> {
    Ok(ReplicaSite::new([3; 32], [4; 32], 1, Operations::Replicate.ability(), [5; 32], (s, c))?)
}
fn mode(m: &str) -> DirectoryMode { if m == "new" { DirectoryMode::CreateOnly } else { DirectoryMode::ExistingOnly } }

fn follower(dir: &Path, name: &str, port: &str, m: &str) -> T {
    let (s, c) = (keys(dir, "server")?, keys(dir, "client")?);
    let site = site(&s.0, &c.0)?;
    let t = Instant::now();
    let r = match Home::<Bank>::directory(dir.join(name), mode(m), config()).open_replica(site) {
        Ok(r) => r, Err(e) => { println!("F open-failed {e:?}"); return Ok(()) }
    };
    let st = r.status()?;
    println!("F open ms={} applied={:?} reseed={:?}", t.elapsed().as_millis(), st.applied.map(|p| p.lsn()), st.reseed);
    let (mut last, mut last_err) = (None, String::new());
    loop {
        let mut one = || -> T {
            let mut sock = std::net::TcpStream::connect(format!("127.0.0.1:{port}"))?;
            sock.set_nodelay(true)?;
            let mut c = WorthNetClient::<Bank>::new(identity(&c, &s.0)?, "localhost".try_into()?, fs::read(dir.join("verify"))?)?;
            let clock = SystemClock::new();
            c.follow(&r)?;
            c.step(&[], &mut sock, clock.wall()?)?;
            let mut buf = [0u8; 16384];
            let mut ex = 0;
            loop {
                let n = sock.read(&mut buf)?;
                if n == 0 { return Err("eof".into()) }
                let mut out = Vec::new();
                let res = c.step(&buf[..n], &mut out, clock.wall()?);
                let st = r.status()?;
                if st.applied.map(|p| p.lsn()) != last || c.replica_executions() != ex || st.reseed.is_some() {
                    last = st.applied.map(|p| p.lsn()); ex = c.replica_executions();
                    fs::write(dir.join(format!("{name}.status")), format!("{} {ex} {:?}", last.unwrap_or(0), st.reseed))?;
                }
                if st.reseed.is_some() { println!("F RESEED {:?} applied={last:?}", st.reseed); std::process::exit(0) }
                let frames = res?;
                if !frames.is_empty() { return Err(format!("terminal {frames:?}").into()) }
                if let Ok(f) = fs::read_to_string(dir.join(format!("{name}.delay"))) {
                    std::thread::sleep(Duration::from_millis(f.trim().parse().unwrap_or(0)));
                }
                sock.write_all(&out)?;
            }
        };
        let e = one().unwrap_err().to_string();
        if e != last_err { println!("F disconnected: {e}"); last_err = e; }
        let st = r.status()?;
        if st.reseed.is_some() { println!("F RESEED {:?}", st.reseed); return Ok(()) }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn source(dir: &Path, port: &str, m: &str, name: &str) -> T {
    let (s, c) = (keys(dir, "server")?, keys(dir, "client")?);
    let t = Instant::now();
    let (home, report) = Home::<Bank>::directory(dir.join(name), mode(m), config())
        .on_schedule::<Update>(|_, _| Ok(())).open()?;
    println!("S open ms={} epoch={} incarnation={} replayed={}", t.elapsed().as_millis(), report.epoch, report.incarnation, report.replayed);
    let g = home.governance();
    let site = site(&s.0, &c.0)?;
    let names: [&[u8]; 3] = [b"peer", b"author", b"clerk"];
    let row;
    if m == "new" {
        for n in names { g.register_principal(n)?; }
    }
    let [peer, author, clerk] = names.map(|n| g.find_principal(n).map(|p| p.0).unwrap());
    if m == "new" {
        for (who, b) in [(peer, b"p"), (author, b"a"), (clerk, b"c")] {
            g.grant(&Grant::allow(g.grant_id(b), who, Rights::of(&[Ability::Enter, Ability::Commit, Ability::Fork, Ability::Merge, Ability::Read, Ability::Write]), GrantTarget::Branch(MAIN)))?;
        }
        g.grant(&Grant::allow(g.grant_id(b"as"), author, Rights::of(&[Ability::Read, Ability::Write]), GrantTarget::Scope(SCOPE)))?;
        g.grant(&Grant::allow(g.grant_id(b"cs"), clerk, Rights::of(&[Ability::Read]), GrantTarget::Scope(SCOPE)))?;
        g.grant(&Grant::allow(g.grant_id(b"rep"), peer, Rights::of(&[Operations::Replicate.ability()]), site.target(HOME)))?;
        row = home.session(author)?.act::<Update, _>(Run::Fresh, author, None, |d| {
            d.in_scope(SCOPE);
            let owner = d.insert(Customer { number: 1 })?;
            d.insert(Account { owner, region: 4, balance: 50, note: 9, tax: 42 })
        })?.executed()?.0;
        fs::write(dir.join("row"), row.id().to_le_bytes())?;
    } else {
        row = EntityRef::new(EntityId::from_le_bytes(fs::read(dir.join("row"))?.try_into().unwrap()))?;
    }
    let mut srv = WorthNetServer::<Bank>::new(home.clone(), identity(&s, &c.0)?, { let a = c.0.clone(); move |x| (x == a).then(|| b"peer".to_vec()) }, [11; 32], 64)?;
    srv.serve_replica(site.clone())?;
    fs::write(dir.join("verify"), srv.verifying_key())?;
    let mut daemon = WorthNetDaemon::new(srv)?;
    daemon.on_error(|e| println!("S daemon-error {e:?}"));
    let stop = daemon.shutdown();
    let mut worker = Some({
        let listener = mio::net::TcpListener::bind(format!("127.0.0.1:{port}").parse()?)?;
        std::thread::spawn(move || daemon.serve(listener).map_err(|e| e.to_string()))
    });
    let rep = home.replica_source(site.clone())?;
    let set = |n: i64| -> T { home.session(author)?.act::<Update, _>(Run::Fresh, author, None, |d| d.set(row, Account::BALANCE, n))?.executed()?; Ok(()) };
    let mut archive = None;
    println!("S ready");
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let a: Vec<&str> = line.split_whitespace().collect();
        let num = |i: usize| a.get(i).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
        let t = Instant::now();
        let res = (|| -> T<String> { Ok(match *a.first().unwrap_or(&"") {
            "set" => { set(num(1))?; String::new() }
            "note" => { home.session(author)?.act::<Update, _>(Run::Fresh, author, None, |d| d.set(row, Account::NOTE, num(1)))?.executed()?; String::new() }
            "par" => { // N writers on N rows of their own, M commits each
                let (n, m) = (num(1), num(2));
                std::thread::scope(|sc| { for _ in 0..n { sc.spawn(|| {
                    let ses = home.session(author).unwrap();
                    let mine = ses.act::<Update, _>(Run::Fresh, author, None, |d| { d.in_scope(SCOPE); let owner = d.insert(Customer { number: 2 })?; d.insert(Account { owner, region: 1, balance: 0, note: 0, tax: 0 }) }).unwrap().executed().unwrap().0;
                    for i in 0..m { while ses.act::<Update, _>(Run::Fresh, author, None, |d| d.set(mine, Account::BALANCE, i)).and_then(|a| a.executed()).is_err() {} }
                }); } });
                format!("commits/s={:.0}", (n * m) as f64 / t.elapsed().as_secs_f64())
            }
            "hold" => { // hold a gesture open with one edit while a follower tries to enrol
                let sess = home.session(author)?; let gest = sess.begin_gesture()?;
                gest.act::<Update, _>(Run::Fresh, gest.principal(), None, |d| d.set(row, Account::BALANCE, 1000))?.executed()?;
                std::thread::sleep(Duration::from_millis(num(1) as u64)); fs::read_to_string(dir.join("f1.status")).unwrap_or("follower has nothing".into())
            }
            "del" => { home.session(author)?.act::<Update, _>(Run::Fresh, author, None, |d| d.delete(row))?.executed()?; String::new() }
            "setreclaim" => { set(num(1))?; home.storage().reclaim_within_budget(ReclaimLimits::new(64, 4 << 20))?; String::new() }
            "midflight" => { // follower is made slow; authority changes while its answer is travelling
                let before = rep.released_rows(); let g = home.governance();
                let who = if a[1] == "data" { author } else { clerk };
                let sess = home.session(who)?;
                if a[1] == "expiry" {
                    g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"cs"))?;
                    let now = home.clock()?.unix_micros();
                    g.grant(&Grant::allow(g.grant_id(b"short"), clerk, Rights::of(&[Ability::Read]), GrantTarget::Scope(SCOPE)).expiring_at(Timestamp::from_unix_micros(now + 2_000_000)))?;
                    while fs::read_to_string(dir.join("f1.status"))?.split(' ').next().unwrap().parse::<u64>()? < num(2) as u64 { std::thread::sleep(Duration::from_millis(5)); }
                    std::thread::sleep(Duration::from_millis(400));
                    let left = now + 2_000_000 - home.clock()?.unix_micros();
                    std::thread::sleep(Duration::from_micros((left - 120_000).max(0) as u64));
                }
                let res = std::thread::scope(|sc| -> T<String> {
                    let h = sc.spawn(|| { let t = Instant::now(); (sess.replicated_row(row).map(|v| v.balance).map_err(|e| format!("{e:?}")), t.elapsed().as_millis()) });
                    std::thread::sleep(Duration::from_millis(100));
                    match a[1] { "suspend" => g.deactivate_principal(clerk)?, "ungrant" => { g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"cs"))?; }, "data" => set(777)?, _ => {} }
                    Ok(format!("{:?}", h.join().unwrap()))
                })?;
                format!("{res} remote releases={}", rep.released_rows() - before)
            }
            "burst" => { for i in 0..num(1) { set(i)?; } format!("commits/s={:.0}", num(1) as f64 / t.elapsed().as_secs_f64()) }
            // sustained writes at a rate, with a clerk reading in the gaps
            "load" => {
                let (hz, secs) = (num(1) as f64, num(2) as f64);
                let before = rep.released_rows(); let (mut n, mut reads) = (0, 0);
                let clerk_s = home.session(clerk)?;
                while t.elapsed().as_secs_f64() < secs {
                    set(n)?; n += 1;
                    let next = n as f64 / hz;
                    while t.elapsed().as_secs_f64() < next {
                        let v = clerk_s.replicated_row(row)?; reads += 1;
                        assert_eq!(v.balance, n - 1, "replica answer differs under load");
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
                format!("commits={n} reads={reads} remote={}", rep.released_rows() - before)
            }
            "read" | "readauthor" => {
                let who = home.session(if a[0] == "read" { clerk } else { author })?;
                let before = rep.released_rows();
                let l = who.pin()?.view(row).map(|v| (v.balance, v.tax, v.note)).map_err(|e| format!("{:?}", e));
                let t = Instant::now();
                let x = who.replicated_row(row).map(|v| (v.balance, v.tax, v.note)).map_err(|e| format!("{:?}", e));
                format!("local={l:?} replicated={x:?} remote={} same={} ms={}", rep.released_rows() - before, l == x, t.elapsed().as_millis())
            }
            "revoke" => { home.governance().deactivate_principal(clerk)?; String::new() }
            "ungrant" => { let g = home.governance(); g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"cs"))?; String::new() }
            "peeroff" => { home.governance().deactivate_principal(peer)?; String::new() }
            "blob" => {
                let sess = home.session(author)?;
                let mut up = sess.blobs().writer()?;
                let chunk: Vec<u8> = (0..65536u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
                for i in 0..num(1) * 16 { let mut c = chunk.clone(); c[..8].copy_from_slice(&(i ^ num(2) << 32).to_le_bytes()); up.push(&c)?; }
                let ticket = up.commit()?;
                sess.act::<Update, _>(Run::Fresh, author, None, |d| { d.in_scope(SCOPE); let r = d.insert(Attachment { file: None })?; d.attach_blob(r, Attachment::FILE, ticket)?; Ok(r) })?.executed()?;
                String::new()
            }
            "checkpoint" => format!("lsn={}", home.checkpoint()?),
            "reclaim" => format!("{:?}", home.storage().reclaim_within_budget(ReclaimLimits::new(64, 4 << 20))?),
            "archive" => {
                let mut dst = BackupArchive::create(&dir.join("archive"))?;
                let plan = ArchivePlan { archive_id: [8; 32], request: BackupRequest { attempt: [5; 32], deployment: [3; 32], limits: RecoveryLimits::default() }, hold_bytes_cap: 1 << 24, max_frames_per_range: 64 };
                let base = home.storage().start_archive(&mut dst, plan)?;
                home.storage().activate_archive(&base)?;
                archive = Some(dst); String::new()
            }
            "archivestep" => format!("{:?}", home.storage().archive_step(archive.as_mut().unwrap(), 64)?.acknowledged.map(|r| r.through())),
            "gesture" => {
                let sess = home.session(author)?;
                let gest = sess.begin_gesture()?;
                for i in 0..num(1) { gest.act::<Update, _>(Run::Fresh, gest.principal(), None, |d| d.set(row, Account::BALANCE, 1000 + i))?.executed()?; }
                std::thread::sleep(Duration::from_millis(num(2) as u64));
                let before = rep.released_rows();
                let v = home.session(clerk)?.replicated_row(row)?.balance;
                format!("while gesture open: clerk={v} remote={} follower={}", rep.released_rows() - before, fs::read_to_string(dir.join("f1.status")).unwrap_or_default())
            }
            "sleep" => { std::thread::sleep(Duration::from_millis(num(1) as u64)); String::new() }
            "sync" => { // wait until a clerk read is served remotely
                let sess = home.session(author)?; let lim = num(1).max(5) as u64;
                let before = rep.released_rows();
                loop { sess.replicated_row(row)?; if rep.released_rows() > before { break "remote".into() }
                    if t.elapsed() > Duration::from_secs(lim) { break "NEVER served remotely".into() } std::thread::sleep(Duration::from_millis(10)); }
            }
            "fstatus" => fs::read_to_string(dir.join("f1.status")).unwrap_or_default(),
            "quit" => { stop.request()?; format!("{:?}", worker.take().unwrap().join().unwrap()) }
            x => format!("unknown {x}"),
        })})();
        println!("S {line} -> {} [{} ms]", match res { Ok(x) => x, Err(e) => format!("ERROR {e:?}") }, t.elapsed().as_millis());
        if a.first() == Some(&"quit") { return Ok(()) }
    }
    Ok(())
}
fn main() -> T {
    let a: Vec<String> = std::env::args().collect();
    let dir = PathBuf::from(&a[2]);
    fs::create_dir_all(&dir)?;
    match a[1].as_str() {
        "keys" => { keys(&dir, "server")?; keys(&dir, "client")?; Ok(()) }
        "source" => source(&dir, &a[3], &a[4], a.get(5).map_or("src", |s| s)),
        _ => follower(&dir, &a[3], &a[4], &a[5]),
    }
}
