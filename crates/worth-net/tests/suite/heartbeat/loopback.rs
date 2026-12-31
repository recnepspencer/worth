use super::*;
use std::io::Read;
use worth_query_ops::{OpsDraftAdvancedExt, PinnedSnapshotOpsExt};

fn receive(c: &mut Client, socket: &mut std::net::TcpStream) -> Test<Option<(u64, ReportStatus)>> {
    let mut buf = [0; 4096];
    c.step(&[], &mut *socket, start())?;
    for _ in 0..16 {
        let count = socket.read(&mut buf)?;
        if count == 0 {
            break;
        }
        let frames = c.step(buf.get(..count).ok_or("bad read")?, &mut *socket, start())?;
        if matches!(frames.as_slice(), [WorthFrame::UpToDate { .. }]) {
            return Ok(None);
        }
        if let Some(receipt) = c.take_report_status() {
            return Ok(Some(receipt));
        }
    }
    Err("no response".into())
}

#[test]
fn loopback_heartbeats_cost_no_wal_and_gate_a_durable_placement() -> Test {
    let w = World::new()?;
    let server = w.server(b"worker")?;
    let mut client = w.client(&server)?;
    let daemon = WorthNetDaemon::new(server)?;
    let stop = daemon.shutdown();
    let listener = mio::net::TcpListener::bind("127.0.0.1:0".parse()?)?;
    let mut socket = std::net::TcpStream::connect(listener.local_addr()?)?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    socket.set_write_timeout(Some(Duration::from_secs(5)))?;
    socket.set_nodelay(true)?;
    let worker = std::thread::spawn(move || daemon.serve(listener));
    let outcome = (|| -> Test {
        assert_eq!(receive(&mut client, &mut socket)?, None);
        assert_eq!(
            client.negotiated_group(),
            Some(rustls::NamedGroup::X25519MLKEM768)
        );
        let planner = w.home.session(w.planner)?;
        let head = planner.pin()?.commit();
        let before = worth_query_ops::OpsHome::new(&w.home).media_counters();
        for value in 1..=1000u32 {
            let seq = u64::from(value);
            client.report(seq, &Health(value))?;
            assert_eq!(
                receive(&mut client, &mut socket)?,
                Some((seq, ReportStatus::Accepted))
            );
        }
        assert_eq!(
            worth_query_ops::OpsHome::new(&w.home)
                .media_counters()
                .since(&before)
                .write_bytes,
            0
        );
        assert_eq!(planner.pin()?.commit(), head);
        let (grant, _) = planner
            .act(Run::fresh(w.worker, Place {}), |d, _| {
                let Health(free) = d.require_fresh::<Health>(w.worker)?;
                if free < 1000 {
                    return Err(worth_query_host::Error::observation_unavailable());
                }
                d.acquire_lease(w.worker, w.worker, None, Duration::from_secs(5))
            })?
            .executed()?;
        assert_eq!(grant.generation, 1);
        assert_eq!(
            planner.pin().and_then(|pin| pin.lease(w.worker))?,
            Some(grant)
        );
        Ok(())
    })();
    drop(socket);
    stop.request()?;
    worker.join().map_err(|_| "daemon stopped")??;
    outcome
}
