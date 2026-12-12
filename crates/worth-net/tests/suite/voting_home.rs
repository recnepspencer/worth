mod processes;
mod recovery;
use super::keys::{Keys, Test};
use bank_program::Bank;
use std::{net::TcpListener, sync::Arc};
use worth_net::{VoterDriver, WorthNetDaemon};
use worth_query_host::{
    CampaignStatus, CursorKey, DirectoryMode, Error, Home, HomeConfig, HomeId, ManualClock,
    Timestamp,
};

#[test]
fn directory_voters_use_pinned_mutual_tls_and_reject_minority_reads() -> Test {
    let root = std::env::temp_dir().join(format!("worth-net-voters-{}", std::process::id()));
    std::fs::create_dir(&root)?;
    let keys = [Keys::new()?, Keys::new()?, Keys::new()?];
    let start = |mode| start(Some(&root), &keys, mode).map(|(nodes, _)| nodes);
    let nodes = start(DirectoryMode::CreateOnly)?;
    let [(a, link), (b, _), (c, _)] = nodes.as_slice() else {
        return Err("missing voters".into());
    };
    assert!(matches!(b.leader(), Err(Error::NotLeader)));
    assert_eq!(a.campaign()?, CampaignStatus::Ready);
    let actor = elected(a)?.governance().register_principal(b"writer")?;
    let drill = recovery::begin(&elected(a)?, actor, &root)?;
    let old = a
        .session(actor)
        .map_err(|e| format!("open writer session: {e:?}"))?;
    old.pin()?;
    a.synchronize()?;
    let provider = recovery::Interrupted::new(a, link);
    assert!(a.drive_effects(7, &provider, 1).is_err());
    assert!(old.pin().is_err());
    assert!(a.leader().is_err());
    assert_eq!(b.campaign()?, CampaignStatus::Ready);
    assert_eq!(elected(b)?.governance().find_principal(b"writer")?.0, actor);
    assert_eq!(
        b.drive_effects(7, &provider, 1)
            .map_err(|e| format!("reconcile on successor: {e:?}"))?
            .reconciled,
        1
    );
    provider.assert_once()?;
    drill.check(b, &keys)?;
    link.online(true);
    b.synchronize()?;
    assert_eq!(b.status()?.store.committed, a.status()?.store.committed);
    assert_eq!(b.status()?.store.committed, c.status()?.store.committed);
    assert!(!a.status()?.ready);
    let prior = b.status()?.store.committed;
    elected(b)?.checkpoint()?;
    assert_eq!(b.status()?.store.snapshot_boundary, prior);
    b.synchronize()?;
    drop(old);
    drop(nodes);
    let restarted = start(DirectoryMode::ExistingOnly)?;
    for (node, _) in &restarted {
        let status = node.status()?;
        assert_eq!(status.store.snapshot_boundary, prior);
        assert_eq!(status.store.committed, prior);
        assert!(!status.ready);
    }
    let (winner, _) = restarted.first().ok_or("missing voter")?;
    assert_eq!(winner.campaign()?, CampaignStatus::Ready);
    assert_eq!(
        elected(winner)?.governance().find_principal(b"writer")?.0,
        actor
    );
    assert_eq!(winner.status()?.store.committed.lsn, prior.lsn + 1);
    drop(restarted);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[track_caller]
fn elected(node: &worth_query_host::VotingHome<Bank>) -> Test<Home<Bank>> {
    let caller = std::panic::Location::caller();
    node.leader()
        .map_err(|e| format!("leader at {caller}: {e:?}, status {:?}", node.status()).into())
}

const SEEDS: [[u8; 32]; 3] = [[41; 32], [42; 32], [43; 32]];

type Nodes = Vec<(worth_query_host::VotingHome<Bank>, VoterDriver)>;
fn start(
    root: Option<&std::path::Path>,
    keys: &[Keys; 3],
    mode: DirectoryMode,
) -> Test<(Nodes, TcpListener)> {
    let bind = || TcpListener::bind("127.0.0.1:0");
    let listeners = [bind()?, bind()?, bind()?];
    let second = listeners[1].try_clone()?;
    let mut addresses = Vec::new();
    for (key, listener) in keys.iter().zip(&listeners) {
        addresses.push((
            VoterDriver::pin(&key.cert)?,
            listener.local_addr()?,
            "localhost".try_into()?,
        ));
    }
    let mut nodes = Vec::new();
    for (i, (key, listener)) in keys.iter().zip(listeners).enumerate() {
        let local = VoterDriver::pin(&key.cert)?;
        let peers = addresses
            .iter()
            .filter(|p| p.0 != local)
            .cloned()
            .collect::<Vec<_>>()
            .try_into()
            .map_err(|_| "expected two peers")?;
        let config = HomeConfig::new(
            HomeId::from_bytes([1; 16]),
            Arc::new(ManualClock::new(Timestamp::from_unix_micros(1))),
            CursorKey::new([2; 32]),
        );
        let builder = match root {
            Some(root) => Home::<Bank>::directory(root.join(i.to_string()), mode, config),
            None => Home::<Bank>::builder(
                worth_query_host::RamMedia::new(&worth_query_host::RamDisk::new()),
                config,
            ),
        };
        use worth_query_host::{FsMedia, RamDisk, RamMedia, VoterWitness};
        let index = addresses.iter().filter(|p| p.0 < local).count();
        let witness = if let Some(root) = root {
            let medium = FsMedia::open(root.join(format!("witness-{i}")))?;
            match mode {
                DirectoryMode::CreateOnly => {
                    VoterWitness::enroll(medium, *SEEDS.get(index).ok_or("unknown member")?)?
                }
                DirectoryMode::ExistingOnly => VoterWitness::open(medium)?,
            }
        } else {
            VoterWitness::enroll(
                RamMedia::new(&RamDisk::new()),
                *SEEDS.get(index).ok_or("unknown member")?,
            )?
        };
        nodes.push(WorthNetDaemon::<Bank>::register_voter(
            listener,
            key.trust(keys)?,
            peers,
            [9; 32],
            mode,
            |site| {
                builder.open_voter(site.with_witness(witness, SEEDS.map(VoterWitness::derive_pin)))
            },
        )?);
    }

    Ok((nodes, second))
}

#[test]
fn idle_connections_do_not_block_consensus_or_shutdown() -> Test {
    use std::{net::TcpStream, time::Duration};
    use worth_query_host::{Clock, SystemClock};
    let keys = [Keys::new()?, Keys::new()?, Keys::new()?];
    let (mut nodes, second) = start(None, &keys, DirectoryMode::CreateOnly)?;
    let (_c, link) = nodes.pop().ok_or("missing third voter")?;
    link.online(false);
    let (_b, listener) = nodes.pop().ok_or("missing second voter")?;
    let (a, _driver) = nodes.pop().ok_or("missing first voter")?;
    let address = second.local_addr()?;
    drop(second);
    let idle = [TcpStream::connect(address)?, TcpStream::connect(address)?];
    let clock = SystemClock::new();
    let start = clock.monotonic();
    assert_eq!(a.campaign()?, CampaignStatus::Ready);
    let elected = clock.monotonic();
    assert!(elected.saturating_duration_since(start) < Duration::from_millis(1500));
    let another = TcpStream::connect(address)?;
    a.leader()?.governance().register_principal(b"writer")?;
    let appended = clock.monotonic();
    assert!(appended.saturating_duration_since(elected) < Duration::from_millis(1500));
    drop(listener);
    assert!(clock.monotonic().saturating_duration_since(appended) < Duration::from_millis(750));
    drop((idle, another));
    Ok(())
}

#[test]
fn expired_quorum_read_refuses_then_recovers_in_the_same_term() -> Test {
    use std::time::Duration;
    use worth_query_host::{Clock, SystemClock};
    let keys = [Keys::new()?, Keys::new()?, Keys::new()?];
    let (mut nodes, silent) = start(None, &keys, DirectoryMode::CreateOnly)?;
    let (_c, link) = nodes.pop().ok_or("missing third voter")?;
    let (_b, listener) = nodes.pop().ok_or("missing second voter")?;
    let (a, _driver) = nodes.pop().ok_or("missing first voter")?;
    assert_eq!(a.campaign()?, CampaignStatus::Ready);
    a.synchronize()?;
    let term = a.status()?.store.term;

    // B's port remains bound, but nobody answers TLS. With C offline,
    // the fresh ReadIndex cannot succeed on the previous response.
    drop(listener);
    link.online(false);
    let clock = SystemClock::new();
    let start = clock.monotonic();
    assert!(matches!(a.leader(), Err(Error::NotLeader)));
    assert!(clock.monotonic().saturating_duration_since(start) >= Duration::from_secs(2));
    link.online(true);
    let status = a.status()?;
    assert!(status.ready);
    assert_eq!(status.store.term, term);
    elected(&a)?.governance().register_principal(b"writer")?;
    drop(silent);
    Ok(())
}

#[test]
fn renewed_certificate_reopens_the_same_member_and_keeps_the_log() -> Test {
    let root = std::env::temp_dir().join(format!("worth-voter-renew-{}", std::process::id()));
    std::fs::create_dir(&root)?;
    let mut keys = [Keys::new()?, Keys::new()?, Keys::new()?];
    let pair = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)?;
    let issue = |serial: u64| -> Test<_> {
        let mut params = rcgen::CertificateParams::new(vec!["localhost".to_string()])?;
        params.serial_number = Some(serial.into());
        Ok(params.self_signed(&pair)?.der().clone())
    };
    keys[0].key = pair.serialize_der();
    keys[0].cert = issue(1)?;
    let (nodes, _) = start(Some(&root), &keys, DirectoryMode::CreateOnly)?;
    let a = &nodes.first().ok_or("missing voter")?.0;
    assert_eq!(a.campaign()?, CampaignStatus::Ready);
    let actor = elected(a)?.governance().register_principal(b"writer")?;
    a.synchronize()?;
    let prior = a.status()?.store;
    drop(nodes);
    let original = keys[0].cert.clone();
    keys[0].cert = issue(2)?;
    assert_ne!(keys[0].cert, original);
    assert_eq!(
        VoterDriver::pin(&keys[0].cert)?,
        VoterDriver::pin(&original)?
    );
    assert_ne!(
        VoterDriver::pin(&keys[1].cert)?,
        VoterDriver::pin(&original)?
    );
    let (nodes, _) = start(Some(&root), &keys, DirectoryMode::ExistingOnly)?;
    let successor = &nodes.first().ok_or("missing voter")?.0;
    assert_eq!(successor.status()?.store.committed, prior.committed);
    assert_eq!(successor.campaign()?, CampaignStatus::Ready);
    assert_eq!(
        elected(successor)?
            .governance()
            .find_principal(b"writer")?
            .0,
        actor
    );
    drop(nodes);
    std::fs::remove_dir_all(root)?;
    Ok(())
}
