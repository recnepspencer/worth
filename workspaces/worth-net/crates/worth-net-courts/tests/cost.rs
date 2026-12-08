//! Release courts for the HTTP boundary under durable storage contention.

use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

use http::StatusCode;
use tokio::{sync::Barrier, task::JoinSet, time::Instant};
use worth_http::facade::{WorthHttpRouter, WorthHttpServer};
use worth_query_host::{facade::WorthQueryHomeCloseOptions, Home};

use crate::{
    wire::{request, Client, Protocol, PEER},
    world,
};

const WRITERS: u64 = 16;
const COMMITS_PER_WRITER: u64 = 16;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "run alone in release to measure health during StrictFullSync commits"]
async fn liveness_responds_during_concurrent_strict_durable_commits() {
    let directory = tempfile::tempdir().unwrap();
    // The Directory fixture uses HomeConfig's StrictFullSync default.
    let home = Arc::new(world::open_with_documents(
        Some(directory.path()),
        WRITERS,
        0,
    ));
    let router = WorthHttpRouter::builder()
        .mount_health_probes("/healthz", "/readyz")
        .build()
        .unwrap();
    let server = WorthHttpServer::builder_shared(home.clone(), router)
        .build()
        .unwrap();
    let listener = server.listen((PEER.ip(), 0).into()).await.unwrap();
    let socket = tokio::net::TcpStream::connect(listener.local_addr())
        .await
        .unwrap();
    let mut probe = Client::handshake(socket, Protocol::H1).await.unwrap();
    assert_eq!(
        probe
            .send(request("GET", "/healthz", None, ""))
            .await
            .unwrap()
            .code,
        StatusCode::OK
    );

    let start = Arc::new(Barrier::new(WRITERS as usize + 1));
    let committed = Arc::new(AtomicUsize::new(0));
    let mut writers = JoinSet::new();
    for document in 1..=WRITERS {
        writers.spawn(write_revisions(
            home.clone(),
            start.clone(),
            committed.clone(),
            document,
        ));
    }
    let writers = tokio::spawn(async move {
        while let Some(joined) = writers.join_next().await {
            joined.unwrap();
        }
    });
    start.wait().await;

    while committed.load(Ordering::Acquire) == 0 && !writers.is_finished() {
        tokio::task::yield_now().await;
    }

    let mut probes = 0;
    let mut slowest = Duration::ZERO;
    while !writers.is_finished() {
        let latency = check_probe(&mut probe).await;
        if !writers.is_finished() {
            probes += 1;
            slowest = slowest.max(latency);
        }
    }
    writers.await.unwrap();
    assert!(probes > 0, "the probe must complete during the write burst");

    let reader = home
        .local_session(world::local_principal(), home.clock())
        .unwrap();
    for document in 1..=WRITERS {
        let rows = reader.query(world::ReadDocument { document }).unwrap();
        assert_eq!(rows[0].revision, COMMITS_PER_WRITER);
    }
    drop(reader);
    server
        .handle()
        .graceful_shutdown(Duration::from_secs(5))
        .await
        .unwrap();
    listener.wait().await.unwrap();
    Arc::into_inner(home)
        .unwrap()
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
    println!(
        "{WRITERS} writers, {} committed revisions, {probes} probes, slowest {slowest:?}",
        WRITERS * COMMITS_PER_WRITER
    );
}

async fn check_probe(probe: &mut Client) -> Duration {
    let start = Instant::now();
    let response = tokio::time::timeout(
        Duration::from_secs(1),
        probe.send(request("GET", "/healthz", None, "")),
    )
    .await
    .expect("liveness must respond during durable commits")
    .unwrap();
    assert_eq!(response.code, StatusCode::OK);
    start.elapsed()
}

async fn write_revisions(
    home: Arc<Home<world::Documents>>,
    start: Arc<Barrier>,
    committed: Arc<AtomicUsize>,
    document: u64,
) {
    start.wait().await;
    tokio::task::spawn_blocking(move || {
        let session = home
            .local_session(world::local_principal(), home.clock())
            .unwrap();
        for revision in 1..=COMMITS_PER_WRITER {
            session
                .run(world::ChangeDocument { document, revision })
                .unwrap();
            committed.fetch_add(1, Ordering::Release);
        }
    })
    .await
    .unwrap();
}
