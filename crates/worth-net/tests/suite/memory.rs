use super::bank::*;
use bank_program::Minimum;
use std::{io::Write, sync::Arc};
use worth_net::*;
use worth_query_host::{Ability, Grant, GrantTarget, PrincipalId, Rights, MAIN};

const N: u8 = 16;

fn readers(w: &World) -> Test<Vec<PrincipalId>> {
    let g = w.home.governance();
    (1..=N)
        .map(|i| {
            let who = g.register_principal(&[i])?;
            for (tag, right, target) in [
                (0, Ability::Enter, GrantTarget::Branch(MAIN)),
                (1, Ability::Read, GrantTarget::Scope(SCOPE)),
            ] {
                g.grant(&Grant::allow(
                    g.grant_id(&[tag, i]),
                    who,
                    Rights::of(&[right]),
                    target,
                ))?;
            }
            Ok(who)
        })
        .collect()
}

// Same empty registry, first warm audience and insertion order as the server.
// Count the entire host watch, including its notification and delivery storage.
fn watch_bytes(w: &World, principals: &[PrincipalId]) -> Test<i64> {
    let poll = mio::Poll::new()?;
    let wake = Arc::new(mio::Waker::new(poll.registry(), mio::Token(1))?);
    let open = |id| -> Test<_> {
        let wake = wake.clone();
        Ok(Arc::new(
            w.home
                .session(id)?
                .live_streams()?
                .immediate_pages(move || drop(wake.wake()))?,
        ))
    };
    let _warm = open(w.reader)?;
    let mut parked = Vec::with_capacity(principals.len());
    let mut result: Test = Ok(());
    let bytes = allocation_counter::measure(|| {
        result = principals.iter().try_for_each(|id| {
            parked.push(open(*id)?);
            Ok(())
        });
    });
    result?;
    Ok(bytes.bytes_current)
}

fn park(s: &mut Server, server: &Keys, client: &Keys, amount: u8, rows: usize) -> Test<i64> {
    let mut c = Client::new(
        client.identity(server)?,
        "localhost".try_into()?,
        s.verifying_key(),
    )?;
    let id = s.connect()?;
    let mut request = Vec::new();
    // Keep all output buffer growth outside the subscription counter.
    let mut response = Vec::with_capacity(2 * MAX_FRAME_BYTES);
    for _ in 0..2 {
        request.clear();
        c.step(&response, &mut request, now())?;
        response.clear();
        s.step(id, &request, Some(&mut response))?;
    }
    assert!(response.is_empty());
    c.subscribe(ProjectionStream::<Minimum>::new(vec![amount]), None)?;
    request.clear();
    c.step(&[], &mut request, now())?;
    let mut result = Ok(());
    let bytes = allocation_counter::measure(|| {
        result = s.step(id, &request, Some(&mut response)).map(|_| ());
    });
    result?;
    let frames = c.step(&response, &mut Vec::new(), now())?;
    let [WorthFrame::Reset {
        page: ProjectionValue::Page(page),
        ..
    }] = frames.as_slice()
    else {
        return Err("missing page".into());
    };
    assert_eq!(page.len(), rows);
    Ok(bytes.bytes_current)
}

fn profile(distinct: bool) -> Test {
    let w = World::new()?;
    let mut principals = Vec::new();
    if distinct {
        principals = readers(&w)?;
    } else {
        for amount in 1..=N {
            insert(&w.home, w.author, i64::from(amount))?;
        }
    }
    let watch = watch_bytes(&w, &principals)?;
    let server = Keys::new()?;
    let clients = (0..=N).map(|_| Keys::new()).collect::<Test<Vec<_>>>()?;
    let mapping: Vec<_> = (0..=N)
        .zip(&clients)
        .map(|(i, key)| {
            (
                key.cert.clone(),
                if distinct && i > 0 {
                    vec![i]
                } else {
                    b"reader".to_vec()
                },
            )
        })
        .collect();
    let mut s = Server::new(
        w.home.clone(),
        server.trust(&clients)?,
        move |der| {
            mapping
                .iter()
                .find(|(cert, _)| cert.as_ref() == der)
                .map(|(_, key)| key.clone())
        },
        [11; 32],
        64,
    )?;
    s.register::<Minimum>(|p| {
        Some(Minimum {
            amount: i64::from(*p.first()?),
        })
    })?;
    let ids = (0..32)
        .map(|_| s.connect())
        .collect::<Result<Vec<_>, _>>()?;
    for id in ids {
        s.disconnect(id);
    }
    let (first, rest) = clients.split_first().ok_or("no clients")?;
    park(&mut s, &server, first, 50, 1)?;
    let mut subscription = 0;
    let mut result: Test = Ok(());
    let stats = allocation_counter::measure(|| {
        result = (1..=N).zip(rest).try_for_each(|(i, client)| {
            let rows = if distinct { 1 } else { usize::from(N + 2 - i) };
            subscription += park(&mut s, &server, client, i, rows)?;
            Ok(())
        });
    });
    result?;
    assert_eq!(
        w.home.census()?.live_subscriptions,
        1 + u64::try_from(principals.len())?
    );
    let n = i64::from(N);
    let slab = i64::try_from(s.parked_bytes())?;
    let total = stats.bytes_current + n * slab;
    writeln!(
        std::io::stderr(),
        "{N} peers: slab {}, TLS {}, watch {watch}, projection {}, total {total}, excluding watch {}",
        n * slab,
        stats.bytes_current - subscription,
        subscription - watch,
        total - watch
    )?;
    assert!(total <= n * 3072);
    Ok(())
}

#[test]
fn distinct_principals_fit_three_kib_per_parked_peer() -> Test {
    profile(true)
}

#[test]
fn overlapping_multi_row_pages_fit_three_kib_per_parked_peer() -> Test {
    profile(false)
}
