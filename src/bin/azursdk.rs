// azursdk -- IL2CPP SDK generator for Azur Promilia, and the metadata/offset
// workbench behind it. One binary:
//
//   azursdk                        interactive wizard (asks, then dumps)
//   azursdk <out.hpp> [...]        generate, install dir auto-detected
//   azursdk <command> ...          workbench commands (see `azursdk help`)
//
// When launched without arguments (double-click on Windows), the wizard asks
// what to do and pauses before exiting so the window does not vanish.

use std::io::{IsTerminal, Write};

use azup_dumper::cli;
use azup_dumper::ui::{enable_vt, Ui};
use azup_dumper::gen;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn parse_args() -> Result<(gen::Args, bool), String> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut pos: Vec<String> = Vec::new();
    let mut install = None;
    let mut filter = None;
    let mut force = false;
    let mut watch = false;
    let mut interval = 5u64;
    let mut include_helpers = false;
    let mut quiet = false;
    let mut format = "hpp".to_string();
    let mut it = argv.iter();
    while let Some(x) = it.next() {
        match x.as_str() {
            "--install" | "--game-dir" => install = it.next().cloned(),
            "--filter" => filter = it.next().cloned(),
            "--force" => force = true,
            "--watch" => watch = true,
            "--helpers" => include_helpers = true,
            "--quiet" => quiet = true,
            "--format" => format = it.next().cloned().unwrap_or_else(|| "hpp".into()),
            "--interval" => {
                interval = it.next().and_then(|v| v.parse().ok()).ok_or("--interval needs seconds")?
            }
            other if other.starts_with("--") => {}
            other => pos.push(other.to_string()),
        }
    }
    if pos.first().map(|p| p == "gen").unwrap_or(false) {
        pos.remove(0);
    }
    let out = pos.first().cloned().ok_or(
        "usage: azursdk [--install <dir>] <out.hpp> [--force] [--watch] [--filter s] | azursdk <command> ...",
    )?;
    Ok((gen::Args { install, out, filter, force, watch, interval, include_helpers, format }, quiet))
}

fn ask(prompt: &str, default: &str) -> String {
    print!("  {prompt} {}", if default.is_empty() { String::new() } else { format!("[{default}] ") });
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    let line = line.trim().to_string();
    if line.is_empty() {
        default.to_string()
    } else {
        line
    }
}

fn pause() {
    print!("  press Enter to close...");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
}

/// Interactive wizard used when the binary is launched with no arguments.
/// It only asks when a choice is genuinely needed: the output defaults to
/// `sdk.hpp` and everything is dumped unless a filter is passed on the CLI.
fn wizard(ui: &Ui) -> gen::Args {
    ui.banner(VERSION);
    let installs = gen::detect_installs();
    let install = if installs.is_empty() {
        ui.info("no install found automatically");
        ask("install directory:", "")
    } else if installs.len() == 1 {
        ui.info(&format!("install: {}", ui.value(&installs[0].display().to_string())));
        installs[0].display().to_string()
    } else {
        ui.info("installs found:");
        for (i, p) in installs.iter().enumerate() {
            println!("    {} {}", ui.dim(&format!("{})", i + 1)), p.display());
        }
        let pick = ask("pick one (number or path):", "1");
        match pick.parse::<usize>() {
            Ok(n) if n >= 1 && n <= installs.len() => installs[n - 1].display().to_string(),
            _ => pick,
        }
    };
    println!();
    gen::Args {
        install: Some(install),
        out: "sdk.hpp".to_string(),
        filter: None,
        force: true,
        watch: false,
        interval: 5,
        include_helpers: false,
        format: "hpp".to_string(),
    }
}

fn main() {
    enable_vt();
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let interactive = argv.is_empty() && std::io::stdin().is_terminal();
    let no_color = std::env::var("NO_COLOR").is_ok();
    let ui = Ui::new(!no_color, false);

    if argv.is_empty() && !interactive {
        // no args, no console input: plain usage
        println!("{}", cli::usage());
        std::process::exit(2);
    }

    if argv.first().map(|a| a == "-h" || a == "--help" || a == "help").unwrap_or(false) {
        println!("{}", cli::usage());
        return;
    }

    const DUMPER: &[&str] = &[
        "info", "pe", "exports", "meta", "decode", "decrypt", "types", "strings", "dump",
        "methods", "fields", "cs", "crack", "find", "rt", "help", "detect",
    ];
    if let Some(cmd) = argv.first() {
        if cmd == "detect" {
            let all = gen::detect_installs();
            if all.is_empty() {
                ui.info("no Azur Promilia install found (set AZUP_GAME_DIR or pass --install <dir>)");
                std::process::exit(3);
            }
            for p in &all {
                println!("{}", p.display());
            }
            return;
        }
        if DUMPER.contains(&cmd.as_str()) {
            match cli::dispatch(&argv) {
                Ok(code) => std::process::exit(code),
                Err(e) => {
                    ui.error(&e);
                    std::process::exit(1);
                }
            }
        }
    }

    let (a, quiet) = if interactive {
        (wizard(&ui), false)
    } else {
        match parse_args() {
            Ok(v) => v,
            Err(e) => {
                ui.error(&e);
                std::process::exit(2);
            }
        }
    };
    let ui = Ui::new(!no_color, quiet);

    if a.watch {
        ui.banner(VERSION);
        gen::watch(&a, &ui, VERSION);
    }

    ui.banner(VERSION);
    let code = match gen::run(&a, &ui, VERSION) {
        Ok(_) => 0,
        Err(e) => {
            ui.error(&e);
            println!();
            ui.info("troubleshooting: check the install dir, or run `azursdk detect`");
            1
        }
    };
    if interactive || std::io::stdin().is_terminal() && std::env::var("AZUP_PAUSE").is_ok() {
        println!();
        pause();
    }
    std::process::exit(code);
}

