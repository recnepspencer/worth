use super::bank::*;
use bank_program::Minimum;
use std::{io::Write, sync::Arc};
use worth_net::*;
use worth_query_decl::{Ability, EntityId, Rights};
use worth_query_host::{Grant, GrantTarget, MAIN};

const N: u8 = 16;

fn readers(w: &World) -> Test<Vec<EntityId>> {
    (1..=N)
        .map(|i| {
            let who = w.home.govern(|tx| tx.set_principal(&[i], true))?.0;
            for (tag, right, target) in [
                (0, Ability::Enter, GrantTarget::Branch(MAIN)),
                (1, Ability::Read, GrantTarget::Scope(SCOPE)),
            ] {
                w.home.govern(|tx| {
                    tx.grant(&Grant::allow(
                        worth_query_host::grant_named(&[tag, i]),
                        who,
                        Rights::of(&[right]),
                        target,
                    ))
                })?;
            }
            Ok(who)
        })
        .collect()
}

// Same empty registry, first warm audience and insertion order as the server.
// Count the entire host watch, including its notification and delivery storage.
fn watch_bytes(w: &World, principals: &[EntityId]) -> Test<i64> {
    let poll = mio::Poll::new()?;
    let wake = Arc::new(mio::Waker::new(poll.registry(), mio::Token(1))?);
    let open = |id| -> Test<_> {
        let wake = wake.clone();
        let streams = Arc::new(w.home.session(id)?.live_streams()?);
        Ok(streams.relayed(Minimum { amount: 1 }, move || drop(wake.wake()))?)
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

fn park(
    s: &mut Server,
    server: &Keys,
    client: &Keys,
    amount: u8,
    rows: usize,
) -> Test<(ConnectionId, i64)> {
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
    Ok((id, bytes.bytes_current))
}

fn profile(distinct: bool, multi: bool, budget: i64) -> Test {
    let w = World::new()?;
    let mut principals = Vec::new();
    if distinct {
        principals = readers(&w)?;
    }
    if multi {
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
                .map(|(_, key)| caller(key))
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
    let mut parked = Vec::with_capacity(rest.len());
    let mut subscription = 0;
    let mut result: Test = Ok(());
    let stats = allocation_counter::measure(|| {
        result = (1..=N).zip(rest).try_for_each(|(i, client)| {
            let rows = if multi { usize::from(N + 2 - i) } else { 1 };
            let (id, bytes) = park(&mut s, &server, client, i, rows)?;
            parked.push(id);
            subscription += bytes;
            Ok(())
        });
    });
    result?;
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .census()?
            .live_subscriptions,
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
    assert!(
        total <= n * budget,
        "{} bytes per peer of {budget}",
        total / n
    );
    if !distinct {
        // The warm reader keeps the first row and the watch alive. All
        // other rows and pool nodes must retire with their final owner.
        let released = allocation_counter::measure(|| {
            for &id in &parked {
                s.disconnect(id);
            }
        });
        let retained = stats.bytes_current + released.bytes_current;
        assert!(retained <= 0, "retained {retained} bytes");
    }
    Ok(())
}

/// A page's own interest is posted by the rows it reads, so commits
/// elsewhere never evaluate it, and a page of many rows keeps them.
const SHARED_WATCH: i64 = 3200;
/// A reader sharing no watch also keeps its authority and the posting tree
/// its disclosures route through.
const OWN_WATCH: i64 = 4224;

#[test]
fn distinct_principals_park_within_the_budget_of_their_own_watches() -> Test {
    profile(true, false, OWN_WATCH)
}

#[test]
fn overlapping_multi_row_pages_of_one_reader_park_within_the_shared_watch_budget() -> Test {
    profile(false, true, SHARED_WATCH)
}

#[test]
fn distinct_principals_with_overlapping_multi_row_pages_park_within_their_budget() -> Test {
    profile(true, true, OWN_WATCH)
}

#[test]
fn replacing_a_page_retires_its_departed_rows_and_preserves_survivor_ids() -> Test {
    let w = World::new()?;
    let (server, client) = (Keys::new()?, Keys::new()?);
    let mut s = w.server(&server, &client, b"reader")?;
    let (id, mut c, initial) = open(&mut s, &server, &client, None)?;
    let WorthFrame::Reset {
        page: ProjectionValue::Page(first),
        ..
    } = initial
    else {
        return Err("missing initial page".into());
    };
    let survivor = first.first().ok_or("missing row")?.id;
    let mut deliver = || -> Test<_> {
        c.credit(LIVE, 1)?;
        let mut request = Vec::new();
        c.step(&[], &mut request, now())?;
        let mut out = Vec::with_capacity(2 * MAX_FRAME_BYTES);
        let mut result = Ok(());
        let stats = allocation_counter::measure(|| {
            result = s.step(id, &request, Some(&mut out)).map(|_| ());
        });
        result?;
        let frames = c.step(&out, &mut Vec::new(), now())?;
        let [WorthFrame::Delta { changes, .. }] = frames.as_slice() else {
            return Err("expected delta".into());
        };
        Ok((stats.bytes_current, changes.clone()))
    };
    let added = (1..=N)
        .map(|i| insert(&w.home, w.author, i64::from(i)))
        .collect::<Test<Vec<_>>>()?;
    let (growth, enters) = deliver()?;
    assert_eq!(enters.len(), added.len());
    for row in added {
        w.remove(row)?;
    }
    let (retired, leaves) = deliver()?;
    assert_eq!(leaves.len(), enters.len());
    // Only the nonconsecutive identifier of the original survivor
    // may remain in addition to the original one-row baseline.
    assert!(growth + retired <= 8, "retained {} bytes", growth + retired);
    w.balance(81)?;
    let (_, update) = deliver()?;
    assert!(matches!(update.as_slice(), [ProjectionValue::Update(row)] if row.id == survivor));
    Ok(())
}
