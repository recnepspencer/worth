use std::{io, process::ExitCode};

mod store_scrub_cli;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1).peekable();
    if args.next().is_some_and(|command| command == "store") {
        let mut out = io::stdout().lock();
        let mut err = io::stderr().lock();
        if args.next_if(|command| command == "scrub").is_some() {
            return store_scrub_cli::run(args, &mut out, &mut err);
        }
        return ExitCode::from(worth_store_inspect::run_cli(args, &mut out, &mut err) as u8);
    }
    eprintln!("Usage: worth-devtools store <inspect|verify|blobs|recover|scrub> <DIR>");
    ExitCode::from(2)
}
