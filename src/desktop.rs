// Embedded desktop surface and its deliberately small, local-only IPC bridge.
// Only the event-loop thread touches the window or WebView. Workers return owned
// values through Tao's proxy, whose closed-loop errors safely drop late results.

use crate::{gen, output, ui::Ui};
use serde_json::{json, Value};
use std::ffi::{c_void, OsString};
use std::hash::{Hash, Hasher};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::platform::windows::WindowExtWindows;
use tao::window::{Theme, Window, WindowBuilder};
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

const REPOSITORY: &str = "https://github.com/ahbabahsb01/azurSDK";
const GUIDE: &str = "https://github.com/ahbabahsb01/azurSDK#readme";
const EXPLORER: &str = "https://ahbabahsb01.github.io/azurSDK/";
const RUNTIME: &str = "https://developer.microsoft.com/microsoft-edge/webview2/";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format { Sdk, Hpp, Json, Web }

impl Format {
    fn parse(value: &str) -> Result<Self, String> {
        match value {
            "sdk" => Ok(Self::Sdk), "hpp" => Ok(Self::Hpp), "json" => Ok(Self::Json), "web" => Ok(Self::Web),
            _ => Err("Choose SDK folder, C++ header, JSON, or web data as the export format.".into()),
        }
    }

    fn key(self) -> &'static str {
        match self { Self::Sdk => "sdk", Self::Hpp => "hpp", Self::Json => "json", Self::Web => "web" }
    }

    fn directory(self) -> bool { matches!(self, Self::Sdk | Self::Web) }

    fn filename(self) -> &'static str {
        match self {
            Self::Sdk => "SDK", Self::Hpp => "azur-promilia-sdk.hpp",
            Self::Json => "azur-promilia-sdk.json", Self::Web => "WebData",
        }
    }
}

#[derive(Clone, Debug)]
struct Completed { output: PathBuf, format: Format }

#[derive(Debug)]
enum AppEvent {
    Ipc(String),
    Detected(Result<Vec<PathBuf>, String>),
    Picked { field: String, result: Result<Option<PathBuf>, String> },
    Log(String),
    Finished { result: Result<bool, String>, output: PathBuf, format: Format },
}

struct Host {
    ready: bool,
    busy: bool,
    scanning: bool,
    picking: bool,
    default_output: PathBuf,
    completed: Option<Completed>,
}

impl Host {
    fn handle(&mut self, event: AppEvent, webview: &WebView, window: &Window, proxy: &EventLoopProxy<AppEvent>) -> Result<(), String> {
        match event {
            AppEvent::Ipc(body) => {
                let request = match serde_json::from_str::<Value>(&body) {
                    Ok(request) if request.is_object() => request,
                    _ => return notice(webview, "The desktop request was not valid. Please retry the action."),
                };
                match request.get("action").and_then(Value::as_str).unwrap_or("") {
                    "ready" => {
                        if self.ready { return Ok(()); }
                        self.ready = true;
                        emit(webview, json!({"type":"init", "version":env!("CARGO_PKG_VERSION"), "output":output::display(&self.default_output)}))?;
                        window.set_visible(true);
                        window.set_focus();
                        // Keep startup failures printable; detach only once the HTML bridge is ready.
                        unsafe { FreeConsole(); }
                        self.scan(webview, proxy)
                    }
                    _ if !self.ready => notice(webview, "The desktop is still starting. Please wait a moment."),
                    "scan" => self.scan(webview, proxy),
                    "browse" => self.browse(&request, webview, window, proxy),
                    "generate" => self.generate(&request, webview, proxy),
                    "open" => self.open(&request, webview, window),
                    _ => notice(webview, "That action is not available in this desktop app."),
                }
            }
            AppEvent::Detected(result) => {
                self.scanning = false;
                match result {
                    Ok(paths) => emit(webview, json!({"type":"detected", "paths":paths.iter().map(|p| output::display(p)).collect::<Vec<_>>()})),
                    Err(error) => emit(webview, json!({"type":"detected", "paths":[], "error":error})),
                }
            }
            AppEvent::Picked { field, result } => {
                self.picking = false;
                window.set_focus();
                match result {
                    Ok(path) => emit(webview, json!({"type":"picked", "field":field, "path":path.as_deref().map(output::display)})),
                    Err(error) => {
                        emit(webview, json!({"type":"picked", "field":field, "path":null}))?;
                        notice(webview, &error)
                    }
                }
            }
            AppEvent::Log(text) => emit(webview, json!({"type":"log", "text":friendly_text(&text)})),
            AppEvent::Finished { result, output: path, format } => {
                self.busy = false;
                match result {
                    Ok(generated) => {
                        self.completed = Some(Completed { output: path.clone(), format });
                        emit(webview, json!({"type":"finished", "ok":true, "generated":generated, "output":output::display(&path)}))
                    }
                    Err(error) => emit(webview, json!({"type":"finished", "ok":false,
                        "error":format!("{}\n\nRequested destination: {}", friendly_text(&error), output::display(&path))})),
                }
            }
        }
    }

    fn scan(&mut self, webview: &WebView, proxy: &EventLoopProxy<AppEvent>) -> Result<(), String> {
        if self.scanning { return Ok(()); }
        if self.busy { return notice(webview, "Wait for the current export to finish before rescanning."); }
        self.scanning = true;
        let proxy = proxy.clone();
        if let Err(error) = std::thread::Builder::new().name("azursdk-detect".into()).spawn(move || {
            let result = std::panic::catch_unwind(gen::detect_installs)
                .map_err(|_| "Installation detection stopped. Browse or paste your game folder instead.".into());
            let _ = proxy.send_event(AppEvent::Detected(result));
        }) {
            self.scanning = false;
            emit(webview, json!({"type":"detected", "paths":[], "error":format!("Could not start detection: {error}. You can still browse to your game folder.")}))?;
        }
        Ok(())
    }

    fn browse(&mut self, request: &Value, webview: &WebView, window: &Window, proxy: &EventLoopProxy<AppEvent>) -> Result<(), String> {
        if self.busy || self.picking {
            return notice(webview, "Finish the current export or folder selection before browsing again.");
        }
        let field = match request.get("field").and_then(Value::as_str) {
            Some("install") => "install", Some("out") => "out",
            _ => return notice(webview, "Choose either the game folder or export destination to browse."),
        };
        let format = match request.get("format").and_then(Value::as_str).map(Format::parse).transpose() {
            Ok(format) => format.unwrap_or(Format::Sdk),
            Err(error) => return notice(webview, &error),
        };
        let path = match request.get("path") {
            None | Some(Value::Null) => PathBuf::new(),
            Some(Value::String(path)) if valid_text(path, 65_536) => PathBuf::from(unquote(path)),
            _ => return notice(webview, "The folder path is not valid. You can paste a Windows folder path instead."),
        };
        let filename = if field == "out" && !format.directory() {
            Some(path.file_name().filter(|name| !name.is_empty()).unwrap_or_else(|| std::ffi::OsStr::new(format.filename())).to_os_string())
        } else { None };
        let initial = if filename.is_some() { path.parent().unwrap_or(&path) } else { &path };
        // Build with the parent on the UI thread, then run its modal COM dialog on
        // a worker. Keep the parent alive until the dialog has returned.
        let mut picker = rfd::FileDialog::new().set_parent(window).set_title(if field == "install" {
            "Choose the Azur Promilia game folder"
        } else { "Choose the export destination folder" });
        if !initial.as_os_str().is_empty() { picker = picker.set_directory(initial); }
        let field = field.to_string();
        let failure_field = field.clone();
        self.picking = true;
        let proxy = proxy.clone();
        if let Err(error) = std::thread::Builder::new().name("azursdk-folder-picker".into()).spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| picker.pick_folder()))
                .map(|folder| folder.map(|folder| filename.map_or_else(|| folder.clone(), |name| folder.join(name))))
                .map_err(|_| "Windows could not open the folder picker. Paste your folder path instead.".into());
            let _ = proxy.send_event(AppEvent::Picked { field, result });
        }) {
            self.picking = false;
            emit(webview, json!({"type":"picked", "field":failure_field, "path":null}))?;
            notice(webview, &format!("Could not open the folder picker: {error}. Paste your folder path instead."))?;
        }
        Ok(())
    }

    fn generate(&mut self, request: &Value, webview: &WebView, proxy: &EventLoopProxy<AppEvent>) -> Result<(), String> {
        if self.busy { return notice(webview, "An export is already running. Keep this window open until it finishes."); }
        if self.picking {
            return emit(webview, json!({"type":"finished", "ok":false, "error":"Finish choosing the folder before starting an export."}));
        }
        let (args, path, format) = match generation_args(request) {
            Ok(args) => args,
            Err(error) => return emit(webview, json!({"type":"finished", "ok":false, "error":error})),
        };
        emit(webview, json!({"type":"started"}))?;
        self.busy = true;
        let proxy = proxy.clone();
        if let Err(error) = std::thread::Builder::new().name("azursdk-export".into()).spawn(move || {
            let log_proxy = proxy.clone();
            let ui = Ui::with_observer(Arc::new(move |text| { let _ = log_proxy.send_event(AppEvent::Log(text)); }));
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| gen::run(&args, &ui, env!("CARGO_PKG_VERSION"))))
                .unwrap_or_else(|_| Err("The export worker stopped unexpectedly. The requested destination was not reported as a successful export. Review the activity log and retry.".into()));
            let _ = proxy.send_event(AppEvent::Finished { result, output: path, format });
        }) {
            self.busy = false;
            emit(webview, json!({"type":"finished", "ok":false, "error":format!("Could not start the export worker: {error}")}))?;
        }
        Ok(())
    }

    fn open(&self, request: &Value, webview: &WebView, window: &Window) -> Result<(), String> {
        let target = match request.get("target").and_then(Value::as_str) {
            Some("explorer") => EXPLORER.to_string(),
            Some("github") => REPOSITORY.to_string(),
            Some("docs") => GUIDE.to_string(),
            Some(action @ ("output" | "guide")) => {
                if self.busy { return notice(webview, "Wait for the export to finish before opening its files."); }
                let Some(completed) = &self.completed else {
                    return notice(webview, "Generate an export successfully before opening its output or guide.");
                };
                if action == "guide" {
                    if completed.format == Format::Sdk { output::display(&completed.output.join("START.html")) }
                    else { GUIDE.into() }
                } else if completed.format.directory() {
                    output::display(&completed.output)
                } else { output::display(completed.output.parent().unwrap_or(&completed.output)) }
            }
            _ => return notice(webview, "That link is not available in this app."),
        };
        let result = unsafe { ShellExecuteW(window.hwnd(), wide("open").as_ptr(), wide(&target).as_ptr(), null(), null(), 1) };
        if result <= 32 {
            return notice(webview, &format!("Windows could not open {target}. Your export remains available at its displayed location."));
        }
        Ok(())
    }
}

fn generation_args(request: &Value) -> Result<(gen::Args, PathBuf, Format), String> {
    let required = |key: &str, label: &str| -> Result<String, String> {
        let text = request.get(key).and_then(Value::as_str).ok_or_else(|| format!("Choose {label} before generating."))?;
        let text = unquote(text);
        if text.is_empty() || !valid_text(&text, 65_536) { return Err(format!("Enter a valid {label}.")); }
        Ok(text)
    };
    let install = required("install", "the game folder")?;
    let destination = required("out", "an export destination")?;
    let format = Format::parse(request.get("format").and_then(Value::as_str).ok_or("Choose an export format.")?)?;
    let filter = match request.get("filter") {
        None | Some(Value::Null) => None,
        Some(Value::String(filter)) if valid_text(filter, 4096) => {
            let filter = filter.trim();
            (!filter.is_empty()).then(|| filter.to_string())
        }
        _ => return Err("The type / namespace filter is not valid.".into()),
    };
    let helpers = match request.get("helpers") {
        None => false, Some(Value::Bool(value)) => *value,
        _ => return Err("The helper-types option is not valid.".into()),
    };
    let path = std::path::absolute(destination).map_err(|error| format!("Cannot resolve the export destination: {error}"))?;
    Ok((gen::Args {
        install: Some(install), out: path.to_string_lossy().into_owned(), filter,
        force: false, watch: false, interval: 5, include_helpers: helpers, format: format.key().into(),
    }, path, format))
}

fn emit(webview: &WebView, event: Value) -> Result<(), String> {
    // Serialize values, never interpolate paths or generator messages into JavaScript.
    let json = serde_json::to_string(&event).map_err(|error| format!("Serialize desktop event: {error}"))?;
    webview.evaluate_script(&format!("window.azurEvent({json});"))
        .map_err(|error| format!("The desktop interface stopped responding: {error}"))
}

fn notice(webview: &WebView, message: &str) -> Result<(), String> { emit(webview, json!({"type":"notice", "message":message})) }

/// Launch the embedded Windows application without starting any export automatically.
pub fn run() -> Result<(), String> {
    let mut event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();
    let available = event_loop.primary_monitor().map(|monitor| {
        let size = monitor.size().to_logical::<f64>(monitor.scale_factor());
        (size.width - 80.0, size.height - 100.0)
    }).unwrap_or((1180.0, 820.0));
    let window = WindowBuilder::new().with_title("azurSDK")
        .with_inner_size(LogicalSize::new(available.0.clamp(800.0, 1180.0), available.1.clamp(540.0, 820.0)))
        .with_min_inner_size(LogicalSize::new(800.0, 540.0))
        .with_theme(Some(Theme::Dark)).with_visible(false)
        .build(&event_loop).map_err(|error| format!("Create azurSDK desktop window: {error}"))?;
    let _icons = unsafe { Icons::attach(window.hwnd()) };
    // WebView2 rejects shared profiles with differing environment options
    // (0x8007139F). Keep developer/runtime overrides out of the normal profile.
    let mut options = std::collections::hash_map::DefaultHasher::new();
    for key in ["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER"] {
        std::env::var_os(key).hash(&mut options);
    }
    let profile = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir).join("azurSDK/WebView2")
        .join(format!("desktop-{:016x}", options.finish()));
    std::fs::create_dir_all(&profile).map_err(|error| format!("Create desktop profile {}: {error}", output::display(&profile)))?;
    let mut context = WebContext::new(Some(profile.clone()));
    let proxy = event_loop.create_proxy();
    let ipc_proxy = proxy.clone();
    // Recent WebView2 versions report NavigateToString as a data URL. Allow
    // precisely this embedded document, never arbitrary data: HTML from a link.
    let embedded_url = Arc::new(format!("data:text/html;charset=utf-8;base64,{}", base64(include_str!("desktop.html").as_bytes())));
    let navigation_url = Arc::clone(&embedded_url);
    let webview = match WebViewBuilder::new_with_web_context(&mut context)
        .with_html(include_str!("desktop.html"))
        .with_background_color((17, 18, 16, 255))
        .with_theme(wry::Theme::Dark)
        .with_devtools(false)
        .with_browser_accelerator_keys(false)
        .with_default_context_menus(false)
        .with_navigation_handler(move |url| url == "about:blank" || url == *navigation_url)
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_ipc_handler(move |request| {
            // Grant the bridge only to Wry's embedded document identity, even
            // when a runtime reports it as a data URL rather than about:blank.
            let source = request.uri().to_string();
            if (source == "about:blank" || source == *embedded_url) && request.body().len() <= 262_144 {
                let _ = ipc_proxy.send_event(AppEvent::Ipc(request.into_body()));
            }
        })
        .build(&window)
    {
        Ok(webview) => webview,
        Err(error) => {
            let error = match wry::webview_version() {
                Ok(version) => format!("Microsoft Edge WebView2 {version} is installed, but the desktop view could not start.\n\n{}\n\nDesktop profile: {}\n\nDetails: {error}\n\nThe terminal commands remain available without opening the GUI.",
                    if error.to_string().contains("8007139F") {
                        "Another azurSDK or debugging session is using this profile with incompatible runtime options. Close other azurSDK windows and relaunch normally. Reinstalling the runtime is not required for this profile conflict."
                    } else { "Check that the desktop profile is writable, then close other azurSDK windows and retry." }, output::display(&profile)),
                Err(version_error) => format!("The Microsoft Edge WebView2 Runtime could not be located.\n\nInstall the Evergreen WebView2 Runtime from Microsoft's official page:\n{RUNTIME}\n\nRuntime lookup: {version_error}\nDetails: {error}\n\nThe terminal commands remain available without opening the GUI."),
            };
            show_error(window.hwnd(), &error);
            return Err(error);
        }
    };
    let mut host = Host {
        ready: false, busy: false, scanning: false, picking: false,
        default_output: documents().join("azurSDK").join("SDK"), completed: None,
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut failure = None;
    event_loop.run_return(|event, _, flow| {
        *flow = if host.ready { ControlFlow::Wait } else { ControlFlow::WaitUntil(deadline) };
        let result = match event {
            Event::UserEvent(event) => host.handle(event, &webview, &window, &proxy),
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                if host.busy {
                    notice(&webview, "An export is still running. Keep this window open until it finishes; cancellation is not available.")
                } else if host.picking {
                    notice(&webview, "Close the folder picker before closing azurSDK.")
                } else { *flow = ControlFlow::Exit; Ok(()) }
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) if !host.ready => {
                Err("The desktop interface did not finish loading. Restart azurSDK or use its terminal commands. Your game and exports have not been changed.".into())
            }
            _ => Ok(()),
        };
        if let Err(error) = result {
            if failure.is_none() { show_error(window.hwnd(), &error); }
            failure = Some(error);
        }
        // Even a broken renderer must not cause an active export or native
        // picker to outlive its parent. Finish that operation before returning.
        if failure.is_some() && !host.busy && !host.picking { *flow = ControlFlow::Exit; }
    });
    match failure { Some(error) => Err(error), None => Ok(()) }
}

fn valid_text(text: &str, max_bytes: usize) -> bool { text.len() <= max_bytes && !text.contains('\0') }

fn unquote(text: &str) -> String {
    let text = text.trim();
    if text.len() >= 2 && ((text.starts_with('"') && text.ends_with('"')) || (text.starts_with('\'') && text.ends_with('\''))) {
        text[1..text.len() - 1].trim().into()
    } else { text.into() }
}

fn friendly_text(text: &str) -> String { text.replace(r"\\?\UNC\", r"\\").replace(r"\\?\", "") }
fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() }

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut result = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let a = chunk[0];
        let b = chunk.get(1).copied().unwrap_or(0);
        let c = chunk.get(2).copied().unwrap_or(0);
        result.push(DIGITS[(a >> 2) as usize] as char);
        result.push(DIGITS[(((a & 3) << 4) | (b >> 4)) as usize] as char);
        result.push(if chunk.len() > 1 { DIGITS[(((b & 15) << 2) | (c >> 6)) as usize] as char } else { '=' });
        result.push(if chunk.len() > 2 { DIGITS[(c & 63) as usize] as char } else { '=' });
    }
    result
}

fn documents() -> PathBuf {
    unsafe {
        const DOCUMENTS: Guid = Guid { a: 0xfdd39ad0, b: 0x238f, c: 0x46af, d: [0xad, 0xb4, 0x6c, 0x85, 0x48, 0x03, 0x69, 0xc7] };
        let mut path = null_mut();
        if SHGetKnownFolderPath(&DOCUMENTS, 0x4000, 0, &mut path) >= 0 && !path.is_null() {
            let result = path_from_wide(path);
            CoTaskMemFree(path as *mut c_void);
            return result;
        }
        let mut fallback = [0u16; 260];
        if SHGetFolderPathW(0, 5, 0, 0, fallback.as_mut_ptr()) >= 0 {
            return path_from_wide(fallback.as_ptr());
        }
    }
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Documents")
}

unsafe fn path_from_wide(text: *const u16) -> PathBuf {
    let mut length = 0;
    while *text.add(length) != 0 { length += 1; }
    PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(text, length)))
}

fn show_error(owner: isize, message: &str) {
    unsafe { MessageBoxW(owner, wide(message).as_ptr(), wide("azurSDK - desktop error").as_ptr(), 0x10); }
}

struct Icons { large: isize, small: isize }

impl Icons {
    unsafe fn attach(hwnd: isize) -> Self {
        let icons = Self { large: load_icon(32), small: load_icon(16) };
        if icons.large != 0 { SendMessageW(hwnd, 0x80, 1, icons.large); }
        if icons.small != 0 { SendMessageW(hwnd, 0x80, 0, icons.small); }
        icons
    }
}

impl Drop for Icons {
    fn drop(&mut self) { unsafe { for icon in [self.large, self.small] { if icon != 0 { DestroyIcon(icon); } } } }
}

unsafe fn load_icon(size: i32) -> isize {
    let resource = LoadImageW(GetModuleHandleW(null()), 1usize as *const u16, 1, size, size, 0);
    if resource != 0 { return resource; }
    let data = include_bytes!("../assets/icon.ico");
    if data.len() < 6 { return 0; }
    let count = u16::from_le_bytes([data[4], data[5]]) as usize;
    let mut best = None;
    for i in 0..count {
        let offset = 6 + i * 16;
        if offset + 16 > data.len() { break; }
        let width = if data[offset] == 0 { 256 } else { data[offset] as i32 };
        let length = u32::from_le_bytes(data[offset + 8..offset + 12].try_into().unwrap()) as usize;
        let start = u32::from_le_bytes(data[offset + 12..offset + 16].try_into().unwrap()) as usize;
        if start.checked_add(length).is_some_and(|end| end <= data.len()) {
            let score = (width - size).abs();
            if best.is_none_or(|(previous, _, _)| score < previous) { best = Some((score, start, length)); }
        }
    }
    best.map_or(0, |(_, start, length)| CreateIconFromResourceEx(data[start..].as_ptr(), length as u32, 1, 0x0003_0000, size, size, 0))
}

#[repr(C)]
struct Guid { a: u32, b: u16, c: u16, d: [u8; 8] }

#[link(name = "kernel32")]
extern "system" { fn GetModuleHandleW(name: *const u16) -> isize; fn FreeConsole() -> i32; }
#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(hwnd: isize, text: *const u16, title: *const u16, flags: u32) -> i32;
    fn SendMessageW(hwnd: isize, message: u32, wparam: usize, lparam: isize) -> isize;
    fn LoadImageW(instance: isize, name: *const u16, kind: u32, x: i32, y: i32, flags: u32) -> isize;
    fn DestroyIcon(icon: isize) -> i32;
    fn CreateIconFromResourceEx(bits: *const u8, size: u32, icon: i32, version: u32, x: i32, y: i32, flags: u32) -> isize;
}
#[link(name = "ole32")]
extern "system" { fn CoTaskMemFree(memory: *mut c_void); }
#[link(name = "shell32")]
extern "system" {
    fn SHGetKnownFolderPath(folder: *const Guid, flags: u32, token: isize, path: *mut *mut u16) -> i32;
    fn SHGetFolderPathW(hwnd: isize, folder: i32, token: isize, flags: u32, path: *mut u16) -> i32;
    fn ShellExecuteW(hwnd: isize, operation: *const u16, file: *const u16, parameters: *const u16, directory: *const u16, show: i32) -> isize;
}
