use super::*;
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use std::io::Write;

// Measure 512 additional reporters so a single allocator region commit
// does not dominate the per-peer resident slope.
const PEERS: u16 = 1024;
const BATCH: usize = 16;

fn enrolled_clients(w: &World) -> Test<(Server, Vec<Keys>)> {
    let mut params = CertificateParams::new(Vec::new())?;
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let key = KeyPair::generate()?;
    let root = Keys {
        cert: params.self_signed(&key)?.der().clone(),
        key: key.serialize_der(),
    };
    let issuer = Issuer::new(params, key);
    let clients = (0..PEERS)
        .map(|i| -> Test<_> {
            let who = w
                .home
                .govern(|tx| tx.set_principal(&i.to_be_bytes(), true))?
                .0;
            w.home.govern(|tx| {
                tx.grant(&Grant::allow(
                    worth_query_host::grant_named(&i.to_be_bytes()),
                    who,
                    Rights::of(&[Ability::Enter]),
                    GrantTarget::Branch(MAIN),
                ))
            })?;
            let key = KeyPair::generate()?;
            let cert =
                CertificateParams::new(vec!["localhost".into()])?.signed_by(&key, &issuer)?;
            Ok(Keys {
                cert: cert.der().clone(),
                key: key.serialize_der(),
            })
        })
        .collect::<Test<Vec<_>>>()?;
    let mapping: Vec<_> = (0u16..)
        .zip(&clients)
        .map(|(i, k)| (k.cert.clone(), i))
        .collect();
    let mut server = Server::new(
        w.home.clone(),
        w.server.identity(&root)?,
        move |der| {
            mapping
                .iter()
                .find(|(cert, _)| cert.as_ref() == der)
                .map(|(_, i)| caller(&i.to_be_bytes()))
        },
        [1; 32],
        usize::from(PEERS),
    )?;
    server.register_report::<Load>(MAIN)?;
    Ok((server, clients))
}

fn park(server: &mut Server, service: &Keys, key: &Keys) -> Test {
    let mut c = Client::new(
        key.identity(service)?,
        "localhost".try_into()?,
        server.verifying_key(),
    )?;
    c.enroll::<Load>()?;
    let Stream { id, mut c } = Stream::open(server, c)?;
    c.report(1, &Load(4))?;
    let mut request = Vec::new();
    c.step(&[], &mut request, start())?;
    let mut response = Vec::new();
    server.step(id, &request, Some(&mut response))?;
    c.step(&response, &mut Vec::new(), start())?;
    assert_eq!(c.take_report_status(), Some((1, ReportStatus::Accepted)));
    Ok(())
}

#[test]
fn parked_distinct_reporters_include_transport_bindings_and_live_slots() -> Test {
    let w = World::new()?;
    let (mut server, clients) = enrolled_clients(&w)?;
    // Warm up TLS and the registry. Count the slab once, including
    // growth during the measured interval, by starting at half capacity.
    let (warm, measured) = clients
        .split_at_checked(clients.len() / 2)
        .ok_or("missing clients")?;
    for key in warm {
        park(&mut server, &w.server, key)?;
    }
    let rss = || {
        memory_stats::memory_stats()
            .map(|s| s.physical_mem)
            .ok_or("no process counters")
    };
    let mut samples = Vec::with_capacity(1 + measured.len() / BATCH);
    samples.push(rss()?);
    let mut result: Test = Ok(());
    let stats = allocation_counter::measure(|| {
        result = measured.chunks(BATCH).try_for_each(|chunk| {
            for key in chunk {
                park(&mut server, &w.server, key)?;
            }
            samples.push(rss()?);
            Ok(())
        });
    });
    result?;
    let allocated = usize::try_from(stats.bytes_current)?.div_ceil(measured.len());
    // Median pairwise slope across batches smooths page-sized RSS jumps.
    let mut slopes = Vec::new();
    for (i, &before) in samples.iter().enumerate() {
        for (j, &after) in samples.iter().enumerate().skip(i + 1) {
            slopes.push(after.saturating_sub(before).div_ceil(BATCH * (j - i)));
        }
    }
    slopes.sort_unstable();
    let resident = slopes.get(slopes.len() / 2).ok_or("missing RSS samples")?;
    writeln!(
        std::io::stderr(),
        "Parked reporter bytes per peer: {allocated} allocated, {resident} RSS, samples {samples:?}"
    )?;
    assert!(allocated <= 3072 && *resident <= 3072);
    Ok(())
}
