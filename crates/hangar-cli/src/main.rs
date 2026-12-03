//! `hangar` without the window: run with no command it prints the usage, since only the GTK
//! window's `hangar` and `hangar-next` open a window.

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = hangar_cli::run(&args).unwrap_or_else(|| {
        eprintln!("{}", hangar_cli::usage());
        2
    });
    std::process::ExitCode::from(code)
}
