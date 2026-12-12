use super::*;
use std::{
    io::{self, Read, Write},
    net::{TcpListener, TcpStream},
    process::Command,
    time::Duration,
};

// Let the language's HTTP library make the request. Feed its actual bytes
// through the public plaintext reactor and return the actual HTTP reply.
fn exercise(mut command: Command, routes: WorthHttpRouter<Bank>) -> Test {
    let world = open()?;
    world.balance(i64::MAX)?;
    let server = WorthHttpServer::new(world.home, routes, Auth, HttpLimits::default())?;
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let addr = listener.local_addr()?;
    let mut reactor = server.reactor()?;
    std::thread::scope(|scope| -> Test {
        let child = scope.spawn(move || -> io::Result<_> {
            let result = command.env("BANK", addr.to_string()).status();
            // EOF wakes accept even when the consumer failed before its first call.
            drop(TcpStream::connect(addr)?);
            result
        });
        let mut count = 0;
        loop {
            let (mut stream, _) = listener.accept()?;
            stream.set_read_timeout(Some(Duration::from_secs(5)))?;
            let mut buffer = [0; 8192];
            let mut n = stream.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            let id = reactor.connect(None)?;
            loop {
                let response = step(&mut reactor, id, buffer.get(..n).ok_or("oversize")?)?;
                if !response.is_empty() {
                    stream.write_all(&response)?;
                    break;
                }
                n = stream.read(&mut buffer)?;
                assert_ne!(n, 0, "incomplete request");
            }
            reactor.disconnect(id);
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

#[test]
fn python_reads_disclosed_pages_and_preserves_full_width_integers() -> Test {
    let dir = Output::new("python")?;
    let mut routes = router("/flags")?;
    routes.query::<Board, Page>("/board")?;
    routes
        .client_contract()?
        .plan(ClientTarget::Python)?
        .sync_dir(dir.0.join("client"))?;
    let mut python = Command::new("python3");
    python
        .current_dir(&dir.0)
        .args(["-B", "-c", include_str!("consumer.py")]);
    exercise(python, routes)
}

#[test]
fn strict_typescript_reads_only_selected_fields_and_checks_responses() -> Test {
    for tool in ["tsc", "node"] {
        if let Err(e) = Command::new(tool).arg("--version").output() {
            if e.kind() == io::ErrorKind::NotFound {
                writeln!(
                    io::stderr(),
                    "skipping TypeScript consumer: {tool} unavailable"
                )?;
                return Ok(());
            }
            return Err(e.into());
        }
    }
    let dir = Output::new("ts")?;
    let routes = router("/flags")?;
    routes
        .client_contract()?
        .plan(ClientTarget::TypeScript)?
        .sync_dir(dir.0.join("client"))?;
    fs::write(dir.0.join("consumer.ts"), include_str!("consumer.ts"))?;
    fs::write(
        dir.0.join("tsconfig.json"),
        r#"{"compilerOptions":{"module":"Node16","target":"ES2022","noEmitOnError":true}}"#,
    )?;
    assert!(Command::new("tsc")
        .current_dir(&dir.0)
        .args(["--strict", "--incremental"])
        .status()?
        .success());
    let mut node = Command::new("node");
    node.current_dir(&dir.0).arg("consumer.js");
    exercise(node, routes)
}
