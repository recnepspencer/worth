mod adversarial;
mod bank_recovery;
mod continuity;
mod outcome;
mod source_damage;
mod stream;
use super::bank::*;
use bank_program::{Bank, Operations};
use std::time::Duration;
use worth_net::ConnectionId;
use worth_query_host::{
    CursorKey, Grant, Home, HomeConfig, HomeId, RamDisk, RamMedia, ReadReplica, ReplicaSite, Rights,
};

const HOME: HomeId = HomeId::from_bytes([1; 16]);

fn site(w: &World, server: &Keys, client: &Keys) -> Test<ReplicaSite> {
    let ability = Operations::Replicate.ability();
    let site = ReplicaSite::new(
        [3; 32],
        [4; 32],
        1,
        ability,
        [5; 32],
        (&server.cert, &client.cert),
    )?;
    let g = w.home.governance();
    assert!(w
        .home
        .replica_source(site.clone())?
        .authorize(w.reader)
        .is_err());
    g.grant(&Grant::allow(
        g.grant_id(b"replicate"),
        w.reader,
        Rights::of(&[ability]),
        site.target(HOME),
    ))?;
    Ok(site)
}
fn config(w: &World) -> HomeConfig {
    HomeConfig::new(HOME, w.clock.clone(), CursorKey::new([2; 32]))
}
fn open_replica(w: &World, disk: &RamDisk, site: &ReplicaSite) -> Test<ReadReplica<Bank>> {
    Ok(Home::<Bank>::builder(RamMedia::new(disk), config(w)).open_replica(site.clone())?)
}
struct Link {
    s: Server,
    c: Client,
    id: ConnectionId,
    response: Vec<u8>,
}
impl Link {
    fn new(w: &World, server: &Keys, client: &Keys, r: &ReadReplica<Bank>) -> Test<Self> {
        Ok(Self::registered(w, server, client, r)?.0)
    }
    fn registered(
        w: &World,
        server: &Keys,
        client: &Keys,
        r: &ReadReplica<Bank>,
    ) -> Test<(
        Self,
        worth_net::ReplicaRegistration,
        worth_net::ReplicaRegistration,
    )> {
        let mut s = w.server(server, client, b"reader")?;
        let serving = s.serve_replica(r.site().clone())?;
        let mut c = Client::new(
            client.identity(server)?,
            "localhost".try_into()?,
            s.verifying_key(),
        )?;
        let following = c.follow(r)?;
        let id = s.connect()?;
        Ok((
            Self {
                s,
                c,
                id,
                response: Vec::new(),
            },
            serving,
            following,
        ))
    }
    fn request(&mut self) -> Test<Vec<u8>> {
        let mut request = Vec::new();
        assert!(self.c.step(&self.response, &mut request, now())?.is_empty());
        self.response.clear();
        Ok(request)
    }
    fn send(&mut self, request: &[u8]) -> Test {
        let p = self.s.step(self.id, request, Some(&mut self.response))?;
        assert_eq!(p.consumed, request.len());
        Ok(())
    }
    fn sync(&mut self, r: &ReadReplica<Bank>) -> Test {
        for _ in 0..8192 {
            let request = self.request()?;
            self.send(&request)?;
            if r.status()?.applied.is_some()
                && r.status()?.reseed != Some(worth_query_host::ReseedReason::Retired)
                && self.response.is_empty()
            {
                return Ok(());
            }
        }
        Err("replica failed to catch up".into())
    }
    fn read(&mut self, w: &World, site: &ReplicaSite, revoke: bool) -> Test {
        let clerk = w.home.session(w.author)?;
        let local = clerk.pin()?.view(w.row)?;
        let before = self.c.replica_executions();
        let source = w.home.replica_source(site.clone())?;
        let released = source.released_rows();
        std::thread::scope(|scope| -> Test {
            let task = scope.spawn(|| clerk.replicated_row(w.row));
            for _ in 0..10 {
                self.s.wait(Some(Duration::from_millis(20)))?;
                self.send(&[])?;
                if !self.response.is_empty() {
                    break;
                }
            }
            let answer = self.request()?;
            assert_eq!(self.c.replica_executions(), before + 1);
            if revoke {
                w.home.governance().deactivate_principal(w.author)?;
            }
            self.send(&answer)?;
            let result = task.join().map_err(|_| "read panicked")?;
            if revoke {
                assert!(result.is_err());
            } else {
                let row = result?;
                assert_eq!(row.balance, local.balance);
                assert_eq!(row.tax, local.tax);
            }
            assert_eq!(source.released_rows(), released + u64::from(!revoke));
            Ok(())
        })
    }
}

fn packets(
    w: &World,
    site: &ReplicaSite,
    resume: &[u8],
) -> Test<(worth_query_host::ReplicaPoint, Vec<Vec<u8>>)> {
    let source = w.home.replica_source(site.clone())?;
    let mut shipment = source.next(w.reader, resume)?.ok_or("missing transfer")?;
    let mut packets = Vec::new();
    loop {
        let (bytes, last) = source.part(&mut shipment)?;
        packets.push(bytes);
        if last {
            return Ok((shipment.point(), packets));
        }
    }
}
fn deliver(r: &ReadReplica<Bank>, packets: &[Vec<u8>]) -> Test<worth_query_host::ReplicaPoint> {
    let mut inbox = Default::default();
    let (end, parts) = packets.split_last().ok_or("no descriptor")?;
    for p in parts {
        assert!(r.receive(&mut inbox, p)?.is_none());
    }
    r.receive(&mut inbox, end)?
        .ok_or_else(|| "incomplete".into())
}

fn trace(path: &str, states: &[String], expected: &str) -> Test {
    let observed = format!(
        "{{\n  \"vars\": [\"s\"],\n  \"states\": [\n    {{}},\n{}\n  ]\n}}\n",
        states.join(",\n")
    );
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        std::fs::write(
            format!(
                "{}/../../proofs/quint/{path}.itf.json",
                env!("CARGO_MANIFEST_DIR")
            ),
            observed,
        )?;
    } else {
        assert_eq!(observed, expected);
    }
    Ok(())
}

#[test]
fn replicated_row_executes_remotely_and_rechecks_standing() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let site = site(&w, &server, &client)?;
    let disk = RamDisk::new();
    let r = open_replica(&w, &disk, &site)?;
    let mut link = Link::new(&w, &server, &client, &r)?;
    link.sync(&r)?;
    link.read(&w, &site, false)?;
    let source = w.home.replica_source(site.clone())?;
    let sample = |op: &str, link: &Link| -> Test<String> {
        Ok(format!(
            r#"    {{ "op": "{op}", "executed": {}, "released": {}, "diverged": {} }}"#,
            link.c.replica_executions(),
            source.released_rows(),
            r.status()?.reseed == Some(worth_query_host::ReseedReason::Diverged)
        ))
    };
    let first = sample("read", &link)?;
    w.balance(91)?;
    let clerk = w.home.session(w.author)?;
    assert_eq!(
        clerk.replicated_row(w.row)?.balance,
        clerk.pin()?.view(w.row)?.balance
    );
    assert_eq!(link.c.replica_executions(), 1);
    link.sync(&r)?;
    assert_eq!(r.status()?.main_head, Some(clerk.pin()?.commit()));
    link.read(&w, &site, true)?;
    trace(
        "host/replica",
        &[first, sample("suspend", &link)?],
        include_str!("../../../../proofs/quint/host/replica.itf.json"),
    )?;
    Ok(())
}

#[test]
fn replica_durable_before_apply_survives_crash_without_writer_open() -> Test {
    let w = World::new()?;
    let site = site(&w, &Keys::new()?, &Keys::new()?)?;
    let disk = RamDisk::new();
    let r = open_replica(&w, &disk, &site)?;
    let (cut, base) = packets(&w, &site, &[])?;
    let mut truncated = base.clone();
    truncated.last_mut().ok_or("no descriptor")?.pop();
    assert!(deliver(&r, &truncated).is_err());
    assert_eq!(r.status()?.durable, None);
    assert_eq!(deliver(&r, &base)?, cut);
    r.apply()?;
    assert_eq!(deliver(&r, &base)?, cut);
    let old = r.status()?;
    w.balance(73)?;
    let (point, delta) = packets(&w, &site, &r.resume()?)?;
    assert_eq!(deliver(&r, &delta)?, point);
    assert_eq!(r.status()?.durable, Some(point));
    assert_eq!(r.status()?.applied, Some(cut));
    assert!(r.resume().is_err());
    assert_eq!(deliver(&r, &delta)?, point);
    let sample = |op: &str, r: &ReadReplica<Bank>| -> Test<String> {
        let s = r.status()?;
        let ack = s.durable.ok_or("missing ack")?.lsn() - cut.lsn();
        let applied = s.applied.ok_or("missing root")?.lsn() - cut.lsn();
        let local =
            s.incarnation.ok_or("missing incarnation")? - old.incarnation.ok_or("missing base")?;
        Ok(format!(
            r#"    {{ "op": "{op}", "ack": {ack}, "applied": {applied}, "local": {local} }}"#
        ))
    };
    let first = sample("receive", &r)?;
    drop(r);
    disk.crash();
    assert!(Home::<Bank>::builder(RamMedia::new(&disk), config(&w))
        .open()
        .is_err());
    let r = open_replica(&w, &disk, &site)?;
    assert_eq!(r.status()?.incarnation, old.incarnation);
    assert_eq!(r.status()?.applied, Some(point));
    assert_eq!(deliver(&r, &delta)?, point);
    assert_eq!(
        r.status()?.main_head,
        Some(w.home.session(w.author)?.pin()?.commit())
    );
    trace(
        "store/replica",
        &[first, sample("restart", &r)?],
        include_str!("../../../../proofs/quint/store/replica.itf.json"),
    )?;
    drop(r);
    let name = "wal/0000000000000001.wal";
    let bytes = disk.contents(name).ok_or("missing WAL")?;
    let last = bytes.last().ok_or("empty WAL")?;
    assert!(disk.corrupt(name, bytes.len() - 1, &[!last]));
    assert!(open_replica(&w, &disk, &site).is_err());
    Ok(())
}
