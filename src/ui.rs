// ui.rs -- small terminal UI for the azursdk CLI: colors, stage lines, live
// progress bars, humanized sizes/durations. No external crates.

use std::io::{IsTerminal, Write};
use std::time::Duration;

pub struct Ui {
    pub color: bool,
    pub quiet: bool,
    live: bool,
    last_pct: std::cell::Cell<usize>,
}

impl Ui {
    pub fn new(color: bool, quiet: bool) -> Ui {
        Ui {
            color,
            quiet,
            live: std::io::stdout().is_terminal(),
            last_pct: std::cell::Cell::new(usize::MAX),
        }
    }

    fn paint(&self, code: &str, s: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }

    pub fn accent(&self, s: &str) -> String {
        self.paint("38;2;255;128;82", s)
    }
    pub fn dim(&self, s: &str) -> String {
        self.paint("90", s)
    }
    pub fn ok(&self, s: &str) -> String {
        self.paint("32", s)
    }
    pub fn warn(&self, s: &str) -> String {
        self.paint("33", s)
    }
    pub fn err(&self, s: &str) -> String {
        self.paint("31", s)
    }
    pub fn value(&self, s: &str) -> String {
        self.paint("36", s)
    }
    pub fn bold(&self, s: &str) -> String {
        self.paint("1", s)
    }

    pub fn banner(&self, version: &str) {
        if self.quiet {
            return;
        }
        println!();
        println!(
            "  {} {}  {}",
            self.bold("azurSDK"),
            self.dim(version),
            self.dim("· IL2CPP SDK generator for Azur Promilia")
        );
        println!("  {}", self.dim("─────────────────────────────────────────────────────────────"));
        println!();
    }

    /// One-line stage: `[n/total] label  detail  time`.
    pub fn stage(&self, n: usize, total: usize, label: &str, detail: &str, dt: Duration) {
        if self.quiet {
            return;
        }
        println!(
            "  {} {:<24} {}  {}",
            self.dim(&format!("[{n}/{total}]")),
            self.value(&format!("{label:<24}")),
            detail,
            self.dim(&duration(dt))
        );
    }

    /// Header of a stage that will show a live progress bar beneath it.
    pub fn stage_head(&self, n: usize, total: usize, label: &str) {
        if self.quiet {
            return;
        }
        println!("  {} {}", self.dim(&format!("[{n}/{total}]")), self.value(label));
    }

    /// Rewrites a single bar line (only when stdout is a terminal).
    pub fn progress(&self, done: usize, total: usize) {
        if self.quiet {
            return;
        }
        let frac = if total == 0 { 1.0 } else { done as f64 / total as f64 };
        if !self.live {
            // piped: emit a line every ~10% instead of redrawing
            let pct = (frac * 100.0) as usize;
            if pct >= 10 && pct.is_multiple_of(10) && pct != self.last_pct.get() {
                self.last_pct.set(pct);
                println!("        decrypt {pct}%  ({} / {})", thousands(done), thousands(total));
            }
            return;
        }
        const WIDTH: usize = 24;
        let filled = ((frac * WIDTH as f64).round() as usize).min(WIDTH);
        let bar = format!("{}{}", "█".repeat(filled), "░".repeat(WIDTH - filled));
        print!(
            "\r\x1b[2K        {}  {:>3}%  {} / {}",
            self.accent(&bar),
            (frac * 100.0) as usize,
            thousands(done),
            thousands(total)
        );
        let _ = std::io::stdout().flush();
    }

    /// Closes a progress stage with its final detail line.
    pub fn progress_end(&self, detail: &str, dt: Duration) {
        if self.quiet {
            return;
        }
        if self.live {
            print!("\r\x1b[2K");
        }
        println!("        {}  {}", detail, self.dim(&duration(dt)));
    }

    /// Compact summary line for stages that finish instantly.
    pub fn stage_inline(&self, n: usize, total: usize, label: &str, detail: &str, dt: Duration) {
        if self.quiet {
            return;
        }
        if self.live {
            println!(
                "  {} {:<24} {}  {}",
                self.dim(&format!("[{n}/{total}]")),
                self.value(&format!("{label:<24}")),
                detail,
                self.dim(&duration(dt))
            );
        } else {
            println!("  [{n}/{total}] {label}: {detail} ({})", duration(dt));
        }
    }

    pub fn info(&self, msg: &str) {
        if !self.quiet {
            println!("  {} {}", self.dim("·"), msg);
        }
    }

    pub fn error(&self, msg: &str) {
        eprintln!("  {} {}", self.err("error"), msg);
    }

    pub fn summary(&self, dt: Duration, out: &str, size: usize, structs: usize) {
        if self.quiet {
            println!("{out}");
            return;
        }
        println!();
        let size = if size > 0 { format!("  {}", self.dim(&bytes(size))) } else { String::new() };
        let count = if structs > 0 { format!("  {} structs", thousands(structs)) } else { String::new() };
        println!(
            "  {} {}  →  {}{}{}",
            self.ok("done"),
            self.dim(&duration(dt)),
            self.bold(out),
            size,
            count
        );
    }
}

pub fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn bytes(n: usize) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

pub fn duration(d: Duration) -> String {
    let ms = d.as_millis();
    if ms < 1000 {
        format!("{ms}ms")
    } else if d.as_secs() < 60 {
        format!("{:.2}s", d.as_secs_f64())
    } else {
        format!("{}m {:02}s", d.as_secs() / 60, d.as_secs() % 60)
    }
}

/// Enable ANSI/VT processing and UTF-8 output on the Windows console.
#[cfg(windows)]
pub fn enable_vt() {
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
    const CP_UTF8: u32 = 65001;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(n: u32) -> isize;
        fn GetConsoleMode(h: isize, mode: *mut u32) -> i32;
        fn SetConsoleMode(h: isize, mode: u32) -> i32;
        fn SetConsoleOutputCP(cp: u32) -> i32;
    }
    unsafe {
        SetConsoleOutputCP(CP_UTF8);
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        let mut mode = 0u32;
        if GetConsoleMode(h, &mut mode) != 0 {
            SetConsoleMode(h, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
        }
    }
}

#[cfg(not(windows))]
pub fn enable_vt() {}
