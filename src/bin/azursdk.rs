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

fn parse_args(argv: &[String]) -> Result<(gen::Args, bool), String> {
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
            "--install" | "--game-dir" | "--filter" | "--format" | "--interval" => {
                let value = it.next().filter(|v| !v.is_empty() && !v.starts_with('-'))
                    .ok_or_else(|| format!("{x} needs a value; see `azursdk --help`"))?;
                match x.as_str() {
                    "--install" | "--game-dir" => install = Some(value.clone()),
                    "--filter" => filter = Some(value.clone()),
                    "--format" => format = value.clone(),
                    _ => interval = value.parse::<u64>().ok().filter(|v| *v > 0)
                        .ok_or("--interval needs a positive number of seconds")?,
                }
            }
            "--force" => force = true,
            "--watch" => watch = true,
            "--helpers" => include_helpers = true,
            "--quiet" => quiet = true,
            "--" => { pos.extend(it.cloned()); break; }
            other if other.starts_with('-') => return Err(format!("unknown option {other}; see `azursdk --help`")),
            other => pos.push(other.to_string()),
        }
    }
    if pos.first().map(|p| p == "gen").unwrap_or(false) {
        pos.remove(0);
    }
    if pos.len() != 1 {
        return Err("provide exactly one output file or directory; see `azursdk --help`".into());
    }
    if !matches!(format.as_str(), "hpp" | "json" | "web") {
        return Err(format!("unknown format {format:?}; choose hpp, json, or web"));
    }
    let out = pos.remove(0);
    Ok((gen::Args { install, out, filter, force, watch, interval, include_helpers, format }, quiet))
}

fn ask(prompt: &str, default: &str) -> Result<String, String> {
    print!("  {prompt} {}", if default.is_empty() { String::new() } else { format!("[{default}] ") });
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).map_err(|e| format!("read input: {e}"))? == 0 {
        return Err("input closed; no SDK was generated".into());
    }
    let line = line.trim().to_string();
    if line.is_empty() {
        Ok(default.to_string())
    } else {
        Ok(line)
    }
}

fn pause() {
    print!("  press Enter to close...");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
}

fn install_choice(pick: &str, installs: &[std::path::PathBuf]) -> Result<std::path::PathBuf, String> {
    let pick = pick.trim();
    if !installs.is_empty() {
        if let Ok(n) = pick.parse::<usize>() {
            return installs.get(n.wrapping_sub(1)).cloned()
                .ok_or_else(|| format!("choose a number from 1 to {} or paste a game folder", installs.len()));
        }
    }
    let path = pick.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(pick);
    if path.is_empty() { return Err("paste the game folder, or type q to cancel".into()); }
    Ok(std::path::PathBuf::from(path))
}

/// Interactive wizard used when the binary is launched with no arguments.
/// It only asks when a choice is genuinely needed: the output defaults to
/// `sdk.hpp` and everything is dumped unless a filter is passed on the CLI.
fn wizard(ui: &Ui) -> Result<gen::Args, String> {
    ui.banner(VERSION);
    let installs = gen::detect_installs();
    if installs.is_empty() {
        ui.info("no install found automatically; paste the game folder, or type q to cancel");
        ui.info("choose the folder containing GameAssembly.dll; quoted paths are accepted");
    } else if installs.len() > 1 {
        ui.info("installs found:");
        for (i, p) in installs.iter().enumerate() {
            println!("    {} {}", ui.dim(&format!("{})", i + 1)), p.display());
        }
    }
    let install = loop {
        let picked = if installs.len() == 1 {
            installs[0].clone()
        } else {
            let pick = if installs.is_empty() { ask("install directory:", "")? }
                else { ask("pick one (number or path, q to cancel):", "1")? };
            if matches!(pick.to_lowercase().as_str(), "q" | "quit") {
                return Err("cancelled; no SDK was generated".into());
            }
            match install_choice(&pick, &installs) {
                Ok(path) => path,
                Err(error) => { ui.error(&error); continue; }
            }
        };
        match gen::resolve_install(&picked) {
            Ok(root) => break root.display().to_string(),
            Err(error) if installs.len() == 1 => return Err(error),
            Err(error) => ui.error(&error),
        }
    };
    ui.info(&format!("install: {}", ui.value(&install)));
    println!();
    Ok(gen::Args {
        install: Some(install),
        out: "sdk.hpp".to_string(),
        filter: None,
        force: false,
        watch: false,
        interval: 5,
        include_helpers: false,
        format: "hpp".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wizard_accepts_copy_as_path_and_validates_choices() {
        let installs = vec![std::path::PathBuf::from("first"), std::path::PathBuf::from("second")];
        assert_eq!(install_choice("2", &installs).unwrap(), installs[1]);
        assert!(install_choice("0", &installs).is_err());
        assert!(install_choice("3", &installs).is_err());
        assert!(install_choice("  ", &[]).is_err());
        assert!(install_choice("\"\"", &[]).is_err());
        assert_eq!(install_choice("  \"C:\\Games\\Azur Promilia\"  ", &[]).unwrap(),
            std::path::PathBuf::from("C:\\Games\\Azur Promilia"));
    }
}

fn main() {
    enable_vt();
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let interactive = argv.is_empty() && std::io::stdin().is_terminal();
    let no_color = std::env::var("NO_COLOR").is_ok();
    let color = !no_color && std::io::stdout().is_terminal();
    let ui = Ui::new(color, false);

    if argv.is_empty() && !interactive {
        // no args, no console input: plain usage
        println!("{}", cli::usage());
        std::process::exit(2);
    }

    if argv.first().is_some_and(|a| a == "help") || argv.iter().any(|a| a == "-h" || a == "--help") {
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
        match wizard(&ui) {
            Ok(args) => (args, false),
            Err(error) => {
                ui.error(&error);
                pause();
                std::process::exit(2);
            }
        }
    } else {
        match parse_args(&argv) {
            Ok(v) => v,
            Err(e) => {
                ui.error(&e);
                std::process::exit(2);
            }
        }
    };
    let ui = Ui::new(color, quiet);

    if a.watch {
        ui.banner(VERSION);
        gen::watch(&a, &ui, VERSION);
    }

    if !interactive { ui.banner(VERSION); }
    let code = match gen::run(&a, &ui, VERSION) {
        Ok(_) => 0,
        Err(e) => {
            ui.error(&e);
            println!();
            ui.info("check the game folder and output permissions; run `azursdk detect` or `azursdk --help`");
            1
        }
    };
    if interactive || std::io::stdin().is_terminal() && std::env::var("AZUP_PAUSE").is_ok() {
        println!();
        pause();
    }
    std::process::exit(code);
}
