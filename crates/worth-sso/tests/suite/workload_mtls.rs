//! A service workload follows its identity home's revocation watermark
//! over PQ-mTLS: the identity home's network service admits a peer only
//! by the leaf certificate a registered, unrevoked workload holds, and
//! the frames it streams feed an App Home's cache.
use super::{
    federation::STALE,
    fixture::*,
    sso_world::World,
    workloads::{access, assertion, bearer, exchange, spec, workload_key, PURPOSE},
};
use rustls::{
    pki_types::{CertificateDer, PrivatePkcs8KeyDer},
    NamedGroup, RootCertStore,
};
use std::time::Duration;
use worth_http::HttpAuthenticator;
use worth_net::{
    ConnectionId, Error as NetError, WorthFrame, WorthNetClient, WorthNetServer, LIVE,
};
use worth_query_decl::{PurposeId, Timestamp};
use worth_sso::*;

type Server = WorthNetServer<Identity>;
type Client = WorthNetClient<Identity>;
const SERVICE: &str = "app-home-a";

/// A self-signed certificate and its PKCS#8 key.
struct Keys {
    cert: CertificateDer<'static>,
    key: Vec<u8>,
}

impl Keys {
    fn new() -> Test<Self> {
        let made = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
        let (cert, key) = (made.cert.der().clone(), made.signing_key.serialize_der());
        Ok(Self { cert, key })
    }

    /// This peer's identity, trusting `peers`.
    fn trusting(&self, peers: &[&Keys]) -> Test<worth_net::Identity> {
        let mut roots = RootCertStore::empty();
        for peer in peers {
            roots.add(peer.cert.clone())?;
        }
        let key = PrivatePkcs8KeyDer::from(self.key.clone()).into();
        Ok(worth_net::Identity::new(
            vec![self.cert.clone()],
            key,
            roots,
        ))
    }
}

fn register(idp: &Idp, name: &str, kind: WorkloadKind, keys: &Keys) -> Test {
    let print = CertFingerprint::of(keys.cert.as_ref());
    let (purpose, ttl) = (PurposeId::new(7), Duration::from_secs(60));
    idp.idp.register_workload(WorkloadSpec::new(
        name, kind, print, purpose, AUDIENCE, ttl,
    )?)?;
    Ok(())
}

/// The identity home's network service, trusting each of `peers`.
fn serve(idp: &Idp, server: &Keys, peers: &[&Keys]) -> Test<Server> {
    Ok(idp.idp.net_server(server.trusting(peers)?, [11; 32], 16)?)
}

fn now(idp: &Idp) -> Test<Timestamp> {
    Ok(idp.home.clock()?)
}

/// Connects as `client`, follows the watermark and answers its first frame.
fn follow(
    idp: &Idp,
    s: &mut Server,
    server: &Keys,
    client: &Keys,
) -> Test<(ConnectionId, Client, WorthFrame)> {
    let mut c = Client::new(
        client.trusting(&[server])?,
        "localhost".try_into()?,
        s.verifying_key(),
    )?;
    c.subscribe(watermark_stream(), None)?;
    let id = s.connect()?;
    let mut response = Vec::new();
    for _ in 0..10 {
        let mut request = Vec::new();
        if let [first] = c.step(&response, &mut request, now(idp)?)?.as_slice() {
            return Ok((id, c, first.clone()));
        }
        response.clear();
        s.step(id, &request, Some(&mut response))?;
    }
    Err("no first watermark".into())
}

/// The next frame the service streams to `c`.
fn read(idp: &Idp, c: &mut Client, s: &mut Server, id: ConnectionId) -> Test<WorthFrame> {
    let mut response = Vec::new();
    s.step(id, &[], Some(&mut response))?;
    match c.step(&response, &mut Vec::new(), now(idp)?)?.as_slice() {
        [frame] => Ok(frame.clone()),
        frames => Err(format!("{} frames", frames.len()).into()),
    }
}

/// A workload is one caller on both transports: the same directory key,
/// purpose and kind of login, ended by the same revocation. Only how long
/// its credential lasts differs, a token's or its registration's.
#[test]
fn a_workload_is_the_same_caller_over_http_and_over_mtls() -> Test {
    let w = World::open()?;
    let idp = w.sso.identity();
    let (tls, key) = (Keys::new()?, workload_key()?);
    let print = CertFingerprint::of(tls.cert.as_ref());
    idp.register_workload(spec("by-token", key.verifying_key().clone())?)?;
    idp.register_workload(spec("by-certificate", print)?)?;
    let now = w.app.clock()?;
    let signed = assertion(&key, "by-token", 1, now)?;
    let headers = bearer(&access(&exchange(&w, &signed, "")?)?)?;
    let http = w.sso.authenticator();
    let by_token = http.verify(&headers, now)?;
    let by_certificate = idp
        .workload_for_certificate(tls.cert.as_ref())
        .ok_or("a workload")?;
    for (caller, name) in [(&by_token, "by-token"), (&by_certificate, "by-certificate")] {
        let key = format!("worth:workload:{name}").into_bytes();
        assert_eq!(
            (&caller.principal_key[..], caller.purpose),
            (&key[..], Some(PURPOSE))
        );
        assert!(
            caller.session_id.is_some() && caller.is_unexpired(now),
            "{name}"
        );
        assert!(http.is_session_active(caller, now), "{name}");
        idp.revoke_workload(name)?;
        assert!(!http.is_session_active(caller, now), "{name}");
    }
    assert_eq!(idp.workload_for_certificate(tls.cert.as_ref()), None);
    Ok(())
}

/// A certificate names its workload only while the login it was registered
/// under stands, though the registration itself is never revoked.
#[test]
fn a_certificate_names_nobody_once_its_principal_is_deactivated() -> Test {
    let idp = Idp::new()?;
    let peer = Keys::new()?;
    register(&idp, SERVICE, WorkloadKind::Service, &peer)?;
    let named = || idp.idp.workload_for_certificate(peer.cert.as_ref());
    let caller = named().ok_or("a workload")?;
    let g = worth_query_ops::OpsHome::new(&idp.home).governance();
    let (principal, _) = g.find_principal(&caller.principal_key)?;
    g.deactivate_principal(principal)?;
    assert_eq!(named(), None);
    Ok(())
}

fn refused(result: Test<(ConnectionId, Client, WorthFrame)>) -> Option<NetError> {
    let error = result.err()?;
    match error.downcast::<NetError>() {
        Ok(error) => Some(*error),
        Err(_) => None,
    }
}

#[test]
fn a_service_workload_follows_the_signed_watermark_over_pq_mtls() -> Test {
    let idp = Idp::new()?;
    let (server, peer) = (Keys::new()?, Keys::new()?);
    register(&idp, SERVICE, WorkloadKind::Service, &peer)?;
    idp.idp.publish_watermark()?;
    let mut s = serve(&idp, &server, &[&peer])?;
    let (id, mut c, first) = follow(&idp, &mut s, &server, &peer)?;
    assert_eq!(c.negotiated_group(), Some(NamedGroup::X25519MLKEM768));

    let pinned = idp.idp.ring().verifying_keys()?;
    let cache = FederatedRevocationCache::new(
        pinned,
        RevocationPolicy {
            max_staleness: STALE,
        },
    )?;
    let health = cache
        .apply_frame(&first, now(&idp)?)?
        .ok_or("a watermark")?;
    assert_eq!((health.epoch, health.staleness_breached), (1, false));

    c.credit(LIVE, 1)?;
    let mut request = Vec::new();
    assert!(c.step(&[], &mut request, now(&idp)?)?.is_empty());
    s.step(id, &request, None)?;
    idp.clock.advance(Duration::from_secs(15))?;
    idp.idp.publish_watermark()?;
    assert!(
        s.wait(Some(Duration::ZERO))?,
        "the publish wakes the stream"
    );
    let next = read(&idp, &mut c, &mut s, id)?;
    let health = cache
        .apply_frame(&next, now(&idp)?)?
        .ok_or("a newer watermark")?;
    assert_eq!((health.epoch, health.lag_micros), (2, 0));
    let fresh =
        Timestamp::from_unix_micros(now(&idp)?.unix_micros() + i64::try_from(STALE.as_micros())?);
    assert_eq!(cache.fresh_until(), Some(fresh));
    Ok(())
}

#[test]
fn only_a_registered_unrevoked_service_certificate_follows_the_watermark() -> Test {
    let idp = Idp::new()?;
    let (server, service, worker, stranger) =
        (Keys::new()?, Keys::new()?, Keys::new()?, Keys::new()?);
    register(&idp, SERVICE, WorkloadKind::Service, &service)?;
    register(&idp, "indexer", WorkloadKind::Worker, &worker)?;
    idp.idp.publish_watermark()?;
    let mut s = serve(&idp, &server, &[&service, &worker, &stranger])?;

    let unregistered = refused(follow(&idp, &mut s, &server, &stranger));
    assert!(
        matches!(unregistered, Some(NetError::Unauthorized)),
        "{unregistered:?}"
    );
    assert!(
        follow(&idp, &mut s, &server, &worker).is_err(),
        "a worker follows nothing"
    );
    follow(&idp, &mut s, &server, &service)?;

    idp.idp.revoke_workload(SERVICE)?;
    let revoked = refused(follow(&idp, &mut s, &server, &service));
    assert!(
        matches!(revoked, Some(NetError::Unauthorized)),
        "{revoked:?}"
    );
    Ok(())
}
