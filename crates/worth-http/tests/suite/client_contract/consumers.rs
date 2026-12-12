use super::*;
use std::{
    io::{self, Read, Write},
    net::{TcpListener, TcpStream},
    process::Command,
    time::Duration,
};

// Let the language's HTTP library make the request. Feed its actual bytes
// through the public plaintext reactor and return the actual HTTP reply.
pub(super) fn exercise(mut command: Command, routes: WorthHttpRouter<Bank>, world: World) -> Test {
    let server = WorthHttpServer::new(world.home.clone(), routes, Auth, HttpLimits::default())?;
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let addr = listener.local_addr()?;
    let mut reactor = server.reactor()?;
    std::thread::scope(|scope| -> Test {
        let child = scope.spawn(move || -> io::Result<_> {
            let result = command.env("BANK", addr.to_string()).status();
            // EOF wakes accept even when the consumer failed before its first call.
            drop(TcpStream::connect(addr)?);
            result.map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!("failed to run {:?}: {e}", command.get_program()),
                )
            })
        });
        let mut count = 0;
        let mut delivered = false;
        let mut live: Vec<(ConnectionId, TcpStream)> = Vec::new();
        loop {
            let (mut stream, _) = listener.accept()?;
            stream.set_read_timeout(Some(Duration::from_secs(5)))?;
            let mut buffer = [0; 8192];
            let mut n = stream.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            let id = reactor.connect(None)?;
            let mut upgraded = false;
            loop {
                let mut response = Vec::new();
                let input = buffer.get(..n).ok_or("oversize")?;
                let progress = reactor.step(id, input, &mut response)?;
                assert!(progress.consumed == n || progress.closed);
                if !response.is_empty() {
                    stream.write_all(&response)?;
                    if response.starts_with(b"HTTP/1.1 101 ") {
                        upgraded = true;
                    } else if !progress.needs_step && !progress.wants_write {
                        break;
                    }
                }
                if progress.needs_step || progress.wants_write {
                    n = 0;
                    continue;
                }
                n = stream.read(&mut buffer)?;
                assert_ne!(n, 0, "incomplete request");
            }
            if upgraded {
                // Keep subscriptions open while the consumer posts a real write.
                live.push((id, stream));
            } else {
                reactor.disconnect(id);
                // The next HTTP request after the write is the consumer's
                // barrier: it has received the deltas and is listening again.
                if delivered {
                    world.home.governance().deactivate_principal(world.clerk)?;
                }
                for (peer, socket) in &mut live {
                    let update = step(&mut reactor, *peer, &[])?;
                    if !update.is_empty() {
                        socket.write_all(&update)?;
                        if delivered {
                            socket.shutdown(std::net::Shutdown::Write)?;
                        }
                    }
                }
            }
            if !upgraded && !live.is_empty() {
                delivered = true;
            }
            count += 1;
        }
        assert!(child
            .join()
            .map_err(|_| "consumer thread failed")??
            .success());
        assert!(count >= 3);
        Ok(())
    })
}

pub(super) fn python() -> Command {
    Command::new(if cfg!(windows) { "python" } else { "python3" })
}

#[test]
fn python_reads_pages_writes_and_preserves_full_width_integers() -> Test {
    let dir = Output::new("python")?;
    let world = open()?;
    world.balance(i64::MAX)?;
    let mut routes = subscriptions::bank(&world, "/by-owner", "/file")?;
    actions::wide(&mut routes, &world)?;
    routes.query::<Board, Page>("/board")?;
    routes
        .client_contract()?
        .plan(ClientTarget::Python)?
        .sync_dir(dir.0.join("client"))?;
    wire_keys::generate(&dir, ClientTarget::Python)?;
    fs::write(dir.0.join("usage.py"), include_str!("usage.py"))?;
    assert!(python()
        .current_dir(&dir.0)
        .args([
            "-B",
            "-m",
            "mypy",
            "--strict",
            "--explicit-package-bases",
            "--python-version",
            "3.10",
            "usage.py",
            "client",
            "awkward"
        ])
        .status()?
        .success());
    let mut python = python();
    python
        .current_dir(&dir.0)
        .args(["-B", "-c", include_str!("consumer.py")]);
    exercise(python, routes, world)
}

#[test]
fn strict_typescript_reads_selected_fields_and_checks_write_outcomes() -> Test {
    let dir = Output::new("ts")?;
    let world = open()?;
    world.balance(i64::MAX)?;
    let routes = subscriptions::bank(&world, "/by-owner", "/file")?;
    routes
        .client_contract()?
        .plan(ClientTarget::TypeScript)?
        .sync_dir(dir.0.join("client"))?;
    wire_keys::generate(&dir, ClientTarget::TypeScript)?;
    fs::write(dir.0.join("consumer.ts"), include_str!("consumer.ts"))?;
    fs::write(
        dir.0.join("tsconfig.json"),
        r#"{"compilerOptions":{"module":"Node16","target":"ES2022","noEmitOnError":true}}"#,
    )?;
    assert!(Command::new(if cfg!(windows) { "tsc.cmd" } else { "tsc" })
        .current_dir(&dir.0)
        .args(["--strict", "--noUnusedLocals", "--incremental"])
        .status()
        .map_err(|e| format!("failed to run tsc: {e}"))?
        .success());
    let mut node = Command::new("node");
    node.current_dir(&dir.0).arg("consumer.js");
    exercise(node, routes, world)
}
