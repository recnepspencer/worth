//! Loopback operator example for the Bank program. Create a private,
//! empty demo directory. Start "source DIR PORT", then "follower DIR PORT".
//! Type read, set 27, status or quit. Each side reopens its own Home.
//! Use deployment secrets and provision certificates separately in production.
use bank_program::{Account, Attachment, Bank, Customer, EntityRef, Operations, Update};
use std::{
    error::Error as E,
    fs,
    io::{BufRead, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use worth_net::{Identity, WorthNetClient, WorthNetDaemon, WorthNetServer};
use worth_query_host::{
    Ability, ArchivePlan, BackupArchive, BackupRequest, CursorKey, DirectoryMode, EntityId, Grant,
    GrantTarget, Home, HomeConfig, HomeId, RecoveryLimits, ReplicaSite, Rights, Run, ScopeKey,
    MAIN,
};
type T<X = ()> = Result<X, Box<dyn E>>;
const HOME: HomeId = HomeId::from_bytes([1; 16]);
const SCOPE: ScopeKey = ScopeKey::new(0);
fn keys(dir: &Path, who: &str) -> T<(Vec<u8>, Vec<u8>)> {
    let (c, k) = (
        dir.join(format!("{who}.crt")),
        dir.join(format!("{who}.key")),
    );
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
    Ok(Identity::new(
        vec![me.0.clone().into()],
        rustls::pki_types::PrivatePkcs8KeyDer::from(me.1.clone()).into(),
        roots,
    ))
}
fn config() -> HomeConfig {
    HomeConfig::server_default(HOME, CursorKey::new([2; 32]))
}
fn site(s: &[u8], c: &[u8]) -> T<ReplicaSite> {
    Ok(ReplicaSite::new(
        [3; 32],
        [4; 32],
        1,
        Operations::Replicate.ability(),
        [5; 32],
        (s, c),
    )?)
}

fn mode(dir: &Path) -> DirectoryMode {
    if dir.exists() {
        DirectoryMode::ExistingOnly
    } else {
        DirectoryMode::CreateOnly
    }
}

fn follower(dir: &Path, port: u16) -> T {
    let (s, c) = (keys(dir, "server")?, keys(dir, "client")?);
    let path = dir.join("follower");
    let replica =
        Home::<Bank>::directory(&path, mode(&path), config()).open_replica(site(&s.0, &c.0)?)?;
    let mut client = WorthNetClient::new(
        identity(&c, &s.0)?,
        "localhost".try_into()?,
        fs::read(dir.join("verify"))?,
    )?;
    let registration = client.follow(&replica)?;
    let worker = std::thread::spawn(move || client.run_follower(([127, 0, 0, 1], port).into()));
    writeln!(std::io::stdout(), "ready")?;
    for line in std::io::stdin().lock().lines() {
        if line? == "quit" {
            break;
        }
        let status = replica.status()?;
        writeln!(
            std::io::stdout(),
            "{:?} installed={} applied={} reseed={:?}",
            registration.status(),
            status.durable.is_some(),
            status.applied.is_some(),
            status.reseed
        )?;
    }
    registration.cancel()?;
    worker.join().map_err(|_| "follower worker failed")??;
    if !registration.drain(Duration::from_secs(2))? {
        return Err("follower still active".into());
    }
    Ok(())
}

fn source(dir: &Path, port: u16) -> T {
    let path = dir.join("source");
    let fresh = !path.exists();
    let (s, c) = (keys(dir, "server")?, keys(dir, "client")?);
    let (home, _) = Home::<Bank>::directory(&path, mode(&path), config())
        .on_schedule::<Update>(|_, _| Ok(()))
        .open()?;
    let g = home.governance();
    let site = site(&s.0, &c.0)?;
    let names: [&[u8]; 3] = [b"peer", b"author", b"clerk"];
    let row;
    if fresh {
        for n in names {
            g.register_principal(n)?;
        }
    }
    let [peer, author, clerk] = [
        g.find_principal(b"peer")?.0,
        g.find_principal(b"author")?.0,
        g.find_principal(b"clerk")?.0,
    ];
    if fresh {
        for (who, b) in [(peer, b"p"), (author, b"a"), (clerk, b"c")] {
            g.grant(&Grant::allow(
                g.grant_id(b),
                who,
                Rights::of(&[
                    Ability::Enter,
                    Ability::Commit,
                    Ability::Fork,
                    Ability::Merge,
                    Ability::Read,
                    Ability::Write,
                ]),
                GrantTarget::Branch(MAIN),
            ))?;
        }
        g.grant(&Grant::allow(
            g.grant_id(b"as"),
            author,
            Rights::of(&[Ability::Read, Ability::Write]),
            GrantTarget::Scope(SCOPE),
        ))?;
        g.grant(&Grant::allow(
            g.grant_id(b"cs"),
            clerk,
            Rights::of(&[Ability::Read]),
            GrantTarget::Scope(SCOPE),
        ))?;
        g.grant(&Grant::allow(
            g.grant_id(b"rep"),
            peer,
            Rights::of(&[Operations::Replicate.ability()]),
            site.target(HOME),
        ))?;
        row = home
            .session(author)?
            .act::<Update, _>(Run::Fresh, author, None, |d| {
                d.in_scope(SCOPE);
                let owner = d.insert(Customer { number: 1 })?;
                d.insert(Account {
                    owner,
                    region: 4,
                    balance: 50,
                    note: 9,
                    tax: 42,
                })
            })?
            .executed()?
            .0;
        fs::write(dir.join("row"), row.id().to_le_bytes())?;
    } else {
        row = EntityRef::new(EntityId::from_le_bytes(
            fs::read(dir.join("row"))?
                .try_into()
                .map_err(|_| "invalid row")?,
        ))?;
    }
    let mut srv = WorthNetServer::<Bank>::new(
        home.clone(),
        identity(&s, &c.0)?,
        {
            let a = c.0.clone();
            move |x| (x == a).then(|| b"peer".to_vec())
        },
        [11; 32],
        64,
    )?;

    let registration = srv.serve_replica(site.clone())?;
    fs::write(dir.join("verify"), srv.verifying_key())?;
    let daemon = WorthNetDaemon::new(srv)?;
    let stop = daemon.shutdown();
    let listener = mio::net::TcpListener::bind(([127, 0, 0, 1], port).into())?;
    let worker = std::thread::spawn(move || daemon.serve(listener));
    let source = home.replica_source(site)?;
    let writer = home.session(author)?;
    let reader = home.session(clerk)?;
    let mut gesture = None;
    writeln!(std::io::stdout(), "ready")?;
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let mut args = line.split_whitespace();
        let op = args.next().ok_or("empty command")?;
        let n = args.next().unwrap_or("0").parse::<i64>()?;
        match op {
            "quit" => break,
            "status" => {
                writeln!(std::io::stdout(), "{:?}", registration.status())?;
                continue;
            }
            "read" => {
                let expected = reader.pin()?.view(row)?;
                let before = source.released_rows();
                let actual = reader.replicated_row(row)?;
                if expected.balance != actual.balance
                    || expected.tax != actual.tax
                    || expected.note != actual.note
                {
                    return Err("read mismatch".into());
                }
                writeln!(
                    std::io::stdout(),
                    "matched remote={}",
                    source.released_rows() > before
                )?;
                continue;
            }
            "checkpoint" => {
                home.checkpoint()?;
            }
            "set" => {
                writer
                    .act::<Update, _>(Run::Fresh, author, None, |d| {
                        d.set(row, Account::BALANCE, n)
                    })?
                    .executed()?;
            }
            "burst" => parallel(&home, author, n)?,
            "hold" => {
                let g = writer.begin_gesture()?;
                g.act::<Update, _>(Run::Fresh, g.principal(), None, |d| {
                    d.set(row, Account::BALANCE, n)
                })?
                .executed()?;
                gesture = Some(g);
            }
            "close" => drop(gesture.take()),
            "archive" => {
                let mut dst = BackupArchive::create(dir.join("archive"))?;
                let plan = ArchivePlan {
                    archive_id: [8; 32],
                    request: BackupRequest {
                        attempt: [5; 32],
                        deployment: [3; 32],
                        limits: RecoveryLimits::default(),
                    },
                    hold_bytes_cap: 1 << 24,
                    max_frames_per_range: 64,
                };
                let base = home.storage().start_archive(&mut dst, plan)?;
                home.storage().activate_archive(&base)?;
            }
            "blob" => {
                let mut upload = writer.blobs().writer()?;
                let mut chunk = vec![0; 65536];
                for i in 0..n * 16 {
                    chunk
                        .get_mut(..8)
                        .ok_or("short block")?
                        .copy_from_slice(&(i ^ n << 32).to_le_bytes());
                    upload.push(&chunk)?;
                }
                let ticket = upload.commit()?;
                writer
                    .act::<Update, _>(Run::Fresh, author, None, |d| {
                        d.in_scope(SCOPE);
                        let r = d.insert(Attachment { file: None })?;
                        d.attach_blob(r, Attachment::FILE, ticket)
                    })?
                    .executed()?;
            }
            _ => return Err("unknown command".into()),
        }
        writeln!(std::io::stdout(), "ok")?;
    }
    drop((gesture, writer, reader));
    registration.cancel()?;
    stop.request()?;
    worker.join().map_err(|_| "source worker failed")??;
    Ok(())
}
fn parallel(home: &Home<Bank>, author: worth_query_host::PrincipalId, n: i64) -> T {
    std::thread::scope(|scope| -> T {
        let mut jobs = Vec::new();
        for i in 0..8 {
            jobs.push(scope.spawn(move || -> Result<(), worth_query_host::Error> {
                let session = home.session(author)?;
                let (row, _) = session
                    .act::<Update, _>(Run::Fresh, author, None, |d| {
                        d.in_scope(SCOPE);
                        let owner = d.insert(Customer { number: i + 2 })?;
                        d.insert(Account {
                            owner,
                            region: 1,
                            balance: 0,
                            note: 0,
                            tax: 0,
                        })
                    })?
                    .executed()?;
                for value in 1..=n {
                    loop {
                        match session
                            .act::<Update, _>(Run::Fresh, author, None, |d| {
                                d.set(row, Account::BALANCE, value)
                            })
                            .and_then(|a| a.executed())
                        {
                            Ok(_) => break,
                            Err(e) if e.is_conflict() => continue,
                            Err(e) => return Err(e),
                        }
                    }
                }
                Ok(())
            }));
        }
        for job in jobs {
            job.join().map_err(|_| "writer failed")??;
        }
        Ok(())
    })
}
fn main() -> T {
    let mut args = std::env::args().skip(1);
    let role = args.next().ok_or("source or follower")?;
    let dir = PathBuf::from(args.next().ok_or("directory")?);
    let port = args.next().ok_or("TCP port")?.parse()?;
    match role.as_str() {
        "source" => source(&dir, port),
        "follower" => follower(&dir, port),
        _ => Err("unknown role".into()),
    }
}
