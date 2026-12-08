use std::{io, process::ExitCode};

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|command| command == "store") {
        let status =
            worth_store_inspect::run_cli(args, &mut io::stdout().lock(), &mut io::stderr().lock());
        return ExitCode::from(status as u8);
    }
    eprintln!("Usage: worth-devtools store <inspect|verify|blobs|recover> <DIR>");
    ExitCode::from(2)
}
