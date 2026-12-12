//! The harness uses pipes only for control and exchanging public pins.
//! Votes, matches and ReadIndex go over the managed TLS listeners.
use super::*;
use std::{
    env,
    io::{Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
};

const VOTER: &str = "WORTH_TEST_VOTER_DIRECTORY";
fn packet(output: &mut impl Write, bytes: &[u8]) -> Test {
    output.write_all(&u16::try_from(bytes.len())?.to_be_bytes())?;
    output.write_all(bytes)?;
    output.flush()?;
    Ok(())
}
fn receive(input: &mut impl Read) -> Test<Vec<u8>> {
    let mut size = [0; 2];
    input.read_exact(&mut size)?;
    let mut bytes = vec![0; usize::from(u16::from_be_bytes(size))];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}
fn child(path: &Path) -> Test {
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stderr().lock();
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let key = Keys::new()?;
    packet(&mut output, &key.cert)?;
    packet(&mut output, &listener.local_addr()?.port().to_be_bytes())?;
    let mut keys = Vec::new();
    let mut peers = Vec::new();
    for _ in 0..2 {
        let cert = receive(&mut input)?;
        let port = u16::from_be_bytes(receive(&mut input)?.as_slice().try_into()?);
        peers.push((
            VoterDriver::pin(&cert)?,
            ([127, 0, 0, 1], port).into(),
            "localhost".try_into()?,
        ));
        keys.push(Keys {
            cert: cert.into(),
            key: Vec::new(),
        });
    }
    let config = HomeConfig::new(
        HomeId::from_bytes([4; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(5))),
        CursorKey::new([9; 32]),
    );
    let mode = DirectoryMode::CreateOnly;
    let builder = Home::<Bank>::directory(path, mode, config);
    use worth_query_host::{FsMedia, VoterWitness};
    let local = VoterDriver::pin(&key.cert)?;
    let index = peers.iter().filter(|p| p.0 < local).count();
    let witness = VoterWitness::enroll(
        FsMedia::open(path.with_extension("witness"))?,
        *SEEDS.get(index).ok_or("unknown member")?,
    )?;
    let (node, driver) = WorthNetDaemon::<Bank>::register_voter(
        listener,
        key.trust(&keys)?,
        peers.try_into().map_err(|_| "peer count")?,
        [8; 32],
        mode,
        |site| builder.open_voter(site.with_witness(witness, SEEDS.map(VoterWitness::derive_pin))),
    )?;
    packet(&mut output, b"ready")?;
    loop {
        let mut command = [0];
        input.read_exact(&mut command)?;
        let result = match command[0] {
            b'e' => {
                if matches!(node.campaign(), Ok(CampaignStatus::Ready)) {
                    let status = node.status()?;
                    if status.ready {
                        status.store.term
                    } else {
                        0
                    }
                } else {
                    0
                }
            }
            b's' => {
                node.synchronize()?;
                node.status()?.store.committed.lsn
            }
            b't' => node.status()?.store.committed.lsn,
            b'w' => {
                node.leader()?.governance().register_principal(b"writer")?;
                node.status()?.store.committed.lsn
            }
            b'p' => {
                driver.online(false);
                u64::from(node.leader().is_ok())
            }
            b'r' => {
                driver.online(true);
                0
            }
            b'x' => return Ok(()),
            _ => return Err("bad control".into()),
        };
        packet(&mut output, &result.to_be_bytes())?;
    }
}
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _stop = self.0.kill();
        let _exit = self.0.wait();
    }
}
impl Process {
    fn new(path: &Path) -> Test<Self> {
        Ok(Self(Command::new(env::current_exe()?).env(VOTER,path)
            .arg("--exact").arg("suite::voting_home::processes::concurrent_candidates_require_distinct_authenticated_voters")
            .stdin(Stdio::piped()).stderr(Stdio::piped()).spawn()?))
    }
    fn send(&mut self, command: u8) -> Test {
        self.0
            .stdin
            .as_mut()
            .ok_or("input")?
            .write_all(&[command])?;
        Ok(())
    }
    fn recv(&mut self) -> Test<Vec<u8>> {
        receive(self.0.stderr.as_mut().ok_or("output")?)
    }
    fn answer(&mut self) -> Test<u64> {
        Ok(u64::from_be_bytes(self.recv()?.as_slice().try_into()?))
    }
    fn turn(&mut self, command: u8) -> Test<u64> {
        self.send(command)?;
        self.answer()
    }
}
#[test]
fn concurrent_candidates_require_distinct_authenticated_voters() -> Test {
    if let Some(path) = env::var_os(VOTER) {
        return child(Path::new(&path));
    }
    let path = env::temp_dir().join(format!("worth-election-{}", std::process::id()));
    std::fs::create_dir(&path)?;
    let mut nodes = [
        Process::new(&path.join("a"))?,
        Process::new(&path.join("b"))?,
        Process::new(&path.join("c"))?,
    ];
    let mut addresses = Vec::new();
    for node in &mut nodes {
        addresses.push((node.recv()?, node.recv()?));
    }
    for (i, node) in nodes.iter_mut().enumerate() {
        for (j, (cert, port)) in addresses.iter().enumerate() {
            if i != j {
                let input = node.0.stdin.as_mut().ok_or("input")?;
                packet(input, cert)?;
                packet(input, port)?;
            }
        }
        assert_eq!(node.recv()?, b"ready");
    }
    let [a, b, c] = &mut nodes;
    a.send(b'e')?;
    b.send(b'e')?;
    let (first, second) = (a.answer()?, b.answer()?);
    assert!(first == 0 || first != second);
    // A split vote or interrupted barrier can require a fresh round.
    let (leader, next) = if a.turn(b'e')? > 0 {
        (a, b)
    } else if b.turn(b'e')? > 0 {
        (b, a)
    } else {
        assert!(c.turn(b'e')? > 0);
        c.turn(b's')?;
        assert!(a.turn(b'e')? > 0);
        (a, b)
    };
    let prefix = leader.turn(b'w')?;
    assert_eq!(leader.turn(b's')?, prefix);
    assert_eq!(leader.turn(b'p')?, 0);
    assert!(next.turn(b'e')? > 0);
    leader.turn(b'r')?;
    let after = next.turn(b's')?;
    assert!(after > prefix);
    assert_eq!(leader.turn(b't')?, after);
    assert_eq!(c.turn(b't')?, after);
    for node in &mut nodes {
        node.send(b'x')?;
        assert!(node.0.wait()?.success());
    }
    std::fs::remove_dir_all(path)?;
    Ok(())
}
