// azursdk -- IL2CPP SDK generator for Azur Promilia, and the metadata/offset
// workbench behind it. One binary:
//
//   azursdk                        Windows desktop app
//   azursdk --wizard               interactive console alternative
//   azursdk <SDK-folder> [...]     structured SDK export
//   azursdk <out.hpp> [...]        single header, install auto-detected
//   azursdk <command> ...          workbench commands (see `azursdk help`)
//
// With command-line arguments the same binary remains suitable for scripts.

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
    let mut format = None;
    let mut it = argv.iter();
    while let Some(x) = it.next() {
        match x.as_str() {
            "--install" | "--game-dir" | "--filter" | "--format" | "--interval" => {
                let value = it.next().filter(|v| !v.is_empty() && !v.starts_with('-'))
                    .ok_or_else(|| format!("{x} needs a value; see `azursdk --help`"))?;
                match x.as_str() {
                    "--install" | "--game-dir" => install = Some(value.clone()),
                    "--filter" => filter = Some(value.clone()),
                    "--format" => format = Some(value.clone()),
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
    let out = pos.remove(0);
    let format = format.unwrap_or_else(|| match std::path::Path::new(&out).extension()
        .and_then(|s| s.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("hpp" | "h") => "hpp".into(),
        Some("json") => "json".into(),
        _ => "sdk".into(),
    });
    if !matches!(format.as_str(), "sdk" | "hpp" | "json" | "web") {
        return Err(format!("unknown format {format:?}; choose sdk, hpp, json, or web"));
    }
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
/// Console alternative to the desktop app, available with --wizard.
fn wizard(ui: &Ui) -> Result<gen::Args, String> {
    ui.banner(VERSION);
    let installs = gen::detect_installs();
    if installs.is_empty() {
        ui.info("no install found automatically; paste the game folder, or type q to cancel");
        ui.info("choose the folder containing GameAssembly.dll; quoted paths are accepted");
    } else if installs.len() > 1 {
        ui.info("installs found:");
        for (i, p) in installs.iter().enumerate() {
            println!("    {} {}", ui.dim(&format!("{})", i + 1)), azup_dumper::output::display(p));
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
            Ok(root) => break azup_dumper::output::display(&root),
            Err(error) if installs.len() == 1 => return Err(error),
            Err(error) => ui.error(&error),
        }
    };
    ui.info(&format!("install: {}", ui.value(&install)));
    println!();
    ui.info("choose what to export:");
    println!("    1  SDK folder    headers by namespace + offline catalog (recommended)");
    println!("    2  C++ header    one sdk.hpp file");
    println!("    3  JSON          one document for other tools");
    println!("    4  Web dataset   index + chunks for SDK Explorer");
    let (format, default_out) = loop {
        match ask("format (1-4, q to cancel):", "1")?.as_str() {
            "1" => break ("sdk", "exports/SDK"),
            "2" => break ("hpp", "exports/sdk.hpp"),
            "3" => break ("json", "exports/dump.json"),
            "4" => break ("web", "exports/web-data"),
            "q" | "quit" => return Err("cancelled; no SDK was generated".into()),
            _ => ui.error("choose 1, 2, 3, or 4"),
        }
    };
    let output = install_choice(&ask("output path:", default_out)?, &[])?;
    let filter = ask("type or namespace filter (Enter for all):", "")?;
    let include_helpers = loop {
        match ask("include compiler helper types? (y/n):", "n")?.to_lowercase().as_str() {
            "y" | "yes" => break true,
            "n" | "no" => break false,
            _ => ui.error("enter y or n"),
        }
    };
    ui.info(&format!("format: {format}"));
    ui.info(&format!("output: {}", std::path::absolute(&output).map_err(|e| e.to_string())?.display()));
    ui.info(&format!("filter: {}", if filter.is_empty() { "all types" } else { &filter }));
    if !matches!(ask("start export? (y/n):", "y")?.to_lowercase().as_str(), "y" | "yes") {
        return Err("cancelled; no SDK was generated".into());
    }
    Ok(gen::Args {
        install: Some(install),
        out: output.display().to_string(),
        filter: if filter.is_empty() { None } else { Some(filter) },
        force: false,
        watch: false,
        interval: 5,
        include_helpers,
        format: format.to_string(),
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

    #[test]
    fn output_extension_preserves_shipped_single_file_commands() {
        for (out, expected) in [("SDK", "sdk"), ("exports/SDK", "sdk"),
            ("sdk.hpp", "hpp"), ("SDK.HPP", "hpp"), ("sdk.h", "hpp"), ("dump.json", "json")] {
            let (args, _) = parse_args(&[out.into()]).unwrap();
            assert_eq!(args.format, expected);
        }
        let (args, _) = parse_args(&["SDK".into(), "--format".into(), "web".into()]).unwrap();
        assert_eq!(args.format, "web");
    }
}

fn main() {
    enable_vt();
    let mut argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.len() == 1 && matches!(argv[0].as_str(), "--version" | "-V") {
        println!("azurSDK {VERSION}");
        return;
    }
    let requested_wizard = argv.first().is_some_and(|arg| arg == "--wizard");
    if requested_wizard { argv.remove(0); }
    if requested_wizard && (!argv.is_empty() || !std::io::stdin().is_terminal()) {
        eprintln!("--wizard needs an interactive terminal and no other arguments");
        std::process::exit(2);
    }
    // Windows starts the desktop app here; command-line exports retain console output.
    #[cfg(windows)]
    if !requested_wizard && (argv.is_empty() || argv == ["--gui"]) {
        if let Err(error) = azup_dumper::desktop::run() {
            eprintln!("cannot open azurSDK: {error}");
            std::process::exit(1);
        }
        return;
    }
    let interactive = requested_wizard || argv.is_empty() && std::io::stdin().is_terminal();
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
            if argv.len() != 1 { ui.error("usage: azursdk detect"); std::process::exit(2); }
            let all = gen::detect_installs();
            if all.is_empty() {
                ui.info("no Azur Promilia install found (set AZUP_GAME_DIR or pass --install <dir>)");
                std::process::exit(3);
            }
            for p in &all {
                println!("{}", azup_dumper::output::display(p));
            }
            return;
        }
        if DUMPER.contains(&cmd.as_str()) {
            match cli::dispatch(&argv) {
                Ok(code) => std::process::exit(code),
                Err(e) => {
                    ui.error(&e);
                    std::process::exit(if e.starts_with("usage:") { 2 } else { 1 });
                }
            }
        }
    }

    let (a, quiet) = if interactive {
        match wizard(&ui) {
            Ok(args) => (args, false),
            Err(error) => {
                let cancelled = error.starts_with("cancelled;");
                if cancelled { ui.info(&error); } else { ui.error(&error); }
                pause();
                std::process::exit(if cancelled { 0 } else { 2 });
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
