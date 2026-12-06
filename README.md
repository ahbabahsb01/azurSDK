<div align="center">

<img src="assets/logo.png" width="104" alt="azurSDK logo" />

<h1>azurSDK</h1>
<p>Explore the Azur Promilia SDK in your browser, or generate one from your installed game.</p>

<p><a href="https://github.com/ahbabahsb01/azurSDK/releases/latest"><b>Download for Windows</b></a> &nbsp; / &nbsp; <a href="https://ahbabahsb01.github.io/azurSDK/"><b>Open SDK Explorer</b></a> &nbsp; / &nbsp; <a href="https://github.com/ahbabahsb01/azurSDK/issues">Report an issue</a></p>

<img src="https://img.shields.io/github/v/release/ahbabahsb01/azurSDK?style=flat-square&color=ff8052" alt="Latest release" />
<img src="https://img.shields.io/badge/Windows-x64-252620?style=flat-square" alt="Windows x64" />
<img src="https://img.shields.io/badge/IL2CPP-v31-252620?style=flat-square" alt="IL2CPP v31" />

</div>

## Start here

| I want to... | Start with |
|---|---|
| Look up a type, field offset, or method address | [Open SDK Explorer](https://ahbabahsb01.github.io/azurSDK/). No download or game installation needed. |
| Generate an SDK for my installed game build | [Download the Windows app](https://github.com/ahbabahsb01/azurSDK/releases/latest), then follow the steps below. |
| Build or contribute to the tool | Jump to [Build from source](#build-from-source). |

The Windows app opens a **desktop export window**. Choose the game, destination,
and format, then follow progress and open the result. The recommended export is
a C++17 SDK folder with a searchable offline catalog and headers by namespace.
The same executable also supports command-line exports and a terminal wizard.
The Explorer shows a published dataset snapshot; it does not connect to your running game.

The desktop window uses the [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/),
normally present on Windows 10/11. The app reports when it is missing; install
Microsoft's runtime and reopen the app. CLI exports and `--wizard` remain usable
without the desktop runtime.

## Run on Windows

**Requirements:** 64-bit Windows, a complete Azur Promilia installation, and a
writable folder for the exported files. The downloaded app does not require Rust
or Python. Normal SDK generation does not require the game to be running.

1. Open the [latest release](https://github.com/ahbabahsb01/azurSDK/releases/latest) and download the `azurSDK-...-win64.zip` asset. The GitHub **Source code** archives are not the ready-to-run app.
2. Use **Extract All** and open the extracted folder. Choose a location you can write to, rather than `Program Files`. Do not run the executable from inside the ZIP preview.
3. Double-click `azursdk.exe`. The desktop window searches for installations; review the selected game folder before exporting.
4. Pick a detected installation or browse to your own game folder. Choose the folder containing `GameAssembly.dll` and the game's data folder. A custom drive or renamed parent folder is supported; no fixed `C:` or `F:` path is required. Windows **Copy as path** quotes are accepted.
5. Keep **SDK folder** selected for the recommended layout, choose the destination, and start the export. Follow the status and progress log without closing the app during generation.
6. Choose **Open output** to see the files, or **Open guide** to browse the offline catalog and include instructions.

The desktop destination defaults to **Documents\azurSDK\SDK** in your Windows
Documents folder, including redirected Documents locations. You can choose
another writable destination outside the game installation. The app does not
start an export just because a game was detected.

```text
SDK/
  START.html                     Offline search and include guide
  sdk.hpp                        Umbrella include for the complete SDK
  build.json                     Build fingerprints, options, and counts
  manifest.txt                   Content hashes used for regeneration
  include/
    common.hpp                   Shared types and constants
    il2cpp_api.hpp               IL2CPP API RVAs
    namespaces/
      Azur_Gameplay_PlayerModule.hpp  One header per namespace
      ...
```

Open `START.html` directly in your browser; this catalog needs no server or
network. Add the SDK folder to your C++ include path and use `#include "sdk.hpp"`,
or use the exact standalone namespace include shown in the catalog. `sdk.hpp`
is now a small umbrella header for a folder export. Explicit `.hpp` commands
continue to produce the single-file format.

## Command-line quick start

Open PowerShell in the extracted folder. Use `.\azursdk.exe` rather than
`azursdk`; PowerShell needs the `.\` prefix for executables in the current folder.

```powershell
# Desktop window, the same as double-clicking
.\azursdk.exe

# Guided setup inside an interactive terminal
.\azursdk.exe --wizard

# List detected installations, or generate the recommended SDK folder
.\azursdk.exe detect
.\azursdk.exe exports\SDK

# Choose the game and output folder explicitly (replace the example path)
.\azursdk.exe --install "D:\My Games\Azur Promilia" "exports\PlayerSDK" --filter Player

# Show all options without reading game files or generating output
.\azursdk.exe --help
```

Command-line generation prints seven stages with timings, the destination, and errors with a
recovery hint. Parent folders for exports are created automatically. If multiple
game builds are installed, use `--install` to avoid choosing the wrong build.
Alternatively, set `AZUP_GAME_DIR` to one game folder.

### Output formats

| Command | Result |
|---|---|
| `.\azursdk.exe exports\SDK` | SDK folder with namespace headers, `build.json`, and offline `START.html` |
| `.\azursdk.exe sdk.hpp` | C++17 header with `off_*` field offsets and `fn_*` method RVAs |
| `.\azursdk.exe dump.json` | One JSON document for tooling and comparisons |
| `.\azursdk.exe exports\web-data --format web` | `index.json`, `types-NNNN.json` chunks, and `manifest.txt` for the Explorer |

An output ending in `.hpp` or `.h` selects the single header; `.json` selects
JSON; other paths select an SDK folder. `--format sdk|hpp|json|web` overrides
that choice. CLI destinations are relative to the current working folder;
the desktop app starts with your Documents destination instead.

`--filter Player` restricts the export to matching type or namespace names.
`--helpers` includes generated helper types normally left out.
`--quiet` prints only the absolute output path on success, including cached runs.
Set `NO_COLOR=1` to disable terminal colors; redirected output is already uncolored.

### Updates and regeneration

An existing export is reused only when the game fingerprints, generator version,
format, filter, helper setting, and every recorded content hash match. Older
manifests are regenerated once. A damaged file, changed filter, or missing chunk
triggers regeneration.

Exports are staged before replacement. A handled write or publication failure
preserves the previous result, and complete folder replacement removes obsolete
generated files. Nonempty output folders must belong to azurSDK; unrelated files
are kept safe by rejecting the replacement. Store your own source and notes
outside the generated folder. If Windows keeps an old export locked after a
successful replacement, the log identifies the retained backup folder.

```powershell
# Regenerate even when nothing appears to have changed
.\azursdk.exe exports\SDK --force

# Check for game updates every 30 seconds; stop with Ctrl+C
.\azursdk.exe exports\SDK --watch --interval 30
```

Watch mode skips unchanged results instead of rewriting them on every check.
Replace the executable with a newer release to update the tool itself; watch
mode does not download app updates.

## Use SDK Explorer

[Open the Explorer](https://ahbabahsb01.github.io/azurSDK/) on desktop or mobile.

1. Search a **type name or namespace**, then open a result. Use namespace and **With fields / With methods** filters to narrow the type list.
2. Use **Fields**, **Methods**, or **Filter members** inside the selected type to find a member, signature, offset, or RVA.
3. Click an address to copy it. The copy button beside the title copies the generated C++ type name.
4. Bookmark useful types and reopen them under **Saved types**. Bookmarks stay in this browser; they are not an account or a cloud backup.
5. Open **Feature lab** for curated movement, combat, and loot references. Choose a path, open a type, and use **Find [member]** to jump to a suggested starting point.

**Feature lab contains SDK references, not live gameplay controls.** In-game
behavior is unverified. Field offsets and method RVAs belong to the displayed
dataset build, not necessarily your current game patch.

| Shortcut | Action |
|---|---|
| `Ctrl+K` / `Cmd+K` | Focus type search |
| Up / Down, then Enter | Navigate and open results |
| Escape | Clear the current search or return to the mobile list |
| `Ctrl+/` / `Cmd+/` | Open help and keyboard shortcuts |

For a local copy, serve `docs/` over HTTP rather than opening `index.html` directly:

```powershell
# From the repository folder; Python is only needed for this local web server
py -3 -m http.server 8000 --directory docs
```

Then visit `http://localhost:8000`. Exporting `--format web` creates the dataset,
not the HTML/CSS/JavaScript viewer; use it with this repository's `docs/` files.
The published web dataset changes only when its files are regenerated and deployed.

## Troubleshooting

| What happened | What to do |
|---|---|
| No installation detected | Run `.\azursdk.exe detect`, or use `--install "C:\path\to\game"`. Choose the game folder, not the launcher executable. |
| Several installations found | Pick one in the desktop window or terminal wizard, or pass one concrete game folder with `--install`. A shared launcher folder may contain several builds. |
| Cannot find the exported SDK | Use **Open output** in the desktop app or read the absolute CLI output path. The desktop default is Documents\azurSDK\SDK; CLI relative paths use the working folder. |
| Double-click still shows `azurSDK 0.1.1` or a terminal-only header export | That executable is the previous release. Extract the latest ZIP to a new folder and launch its `azursdk.exe`; use `--version` to check it. An explicit `sdk.hpp` command still requests the single header. |
| Desktop startup reports `0x8007139F` | Close other azurSDK windows and reopen the app. Its WebView2 profile is in use with different settings. This conflict does not require reinstalling an already detected runtime. |
| Access denied / write failed | Export into a writable folder and check whether another program has locked the destination. The previous completed export is preserved on handled replacement failures. |
| Output overlaps the game installation | Choose an export destination outside the game folder. Game inputs and their aliases cannot be overwritten by the generator. |
| Output contains unrelated files | Select an empty output folder, or move your notes/source out of the generated folder before retrying. The generator does not delete unrelated files to make room. |
| Unknown option or format | Run `.\azursdk.exe --help`. Formats are exactly `sdk`, `hpp`, `json`, and `web`; options such as `--filter` need a value. |
| Decryption or metadata parsing fails | Use `GameAssembly.dll` and metadata from the same complete game build. If the patch is unsupported, report the build, tool version, command, and full error. |
| Explorer shows no results | Clear the search and reset filters. Feature lab and Saved types intentionally show only a subset. Global search is for types, not all member names. |
| Explorer cannot load its dataset | Use the hosted Explorer or a local HTTP server. Check that `docs/data/index.json` and the chunk files are present, then choose **Try again**. |
| Copy or bookmarks do not persist | Clipboard and browser storage can be blocked by browser settings. Saved types are local to the current browser profile. |

The Windows binary is unsigned, so SmartScreen may show an unknown-publisher
warning. A warning is not a safety guarantee in either direction: verify the
download source and published checksums when available, inspect the source, or
build it yourself. Do not disable your security software just to run this tool.
Normal generation reads local game files and writes exports; the tool has no
network or telemetry client.

## Build from source

Use the stable Rust **MSVC** toolchain, Visual Studio C++ Build Tools, and a Windows
SDK. The SDK's `rc.exe` embeds the icon, version information, and application
manifest. If it is unavailable, the build warns and may omit those resources.

```powershell
# From this repository's root
cargo build --release --bin azursdk --target-dir target
.\target\release\azursdk.exe --help

# Unit and CLI regressions, plus available local-artifact smoke tests
cargo test --all-targets --target-dir target
```

The executable is `target\release\azursdk.exe`. `--target-dir target` makes this
location explicit even if your Cargo configuration uses a shared target folder.
Artifact-dependent tests return early when the corresponding game files are absent.
To also exercise generation, integrity checks, safe destinations, all export
formats, and failed `crack` writes against your own installed game:

```powershell
$env:AZUP_TEST_GAME_DIR = "C:\Games\Azur Promilia"
cargo test --release --test smoke --target-dir target -- --ignored --test-threads=1
```

These opt-in tests read the selected game and write only to temporary output folders.

<details>
<summary><b>Developer reference: workbench and internals</b></summary>

The binary also provides `info`, `pe`, `exports`, `meta`, `decode`, `decrypt`,
`types`, `strings`, `dump`, `methods`, `fields`, `cs`, `crack`, `find`, and `rt`.
Run `.\azursdk.exe --help` for their arguments. For example:

```powershell
.\azursdk.exe info --game-dir "C:\Games\Azur Promilia"
.\azursdk.exe crack "C:\Games\Azur Promilia" exports --filter Player --cs
```

The generation pipeline locates a matching DLL/metadata pair, fingerprints the
build, decrypts the metadata when needed, calibrates metadata tables, resolves
field offsets and method RVAs, and writes the selected format. The VM transform
is derived from `GameAssembly.dll` rather than a fixed opcode table. Generated
headers contain C++17 structs under `namespace sdk`; method addresses are RVAs,
not absolute process addresses.

| Path | Purpose |
|---|---|
| `src/bin/azursdk.rs`, `src/desktop.rs`, `src/desktop.html` | Desktop host and workspace, terminal wizard, argument validation, command dispatch |
| `src/gen.rs` | Install detection, generation pipeline, manifests, watch mode |
| `src/output.rs` | Destination validation, staging, content integrity, replacement and rollback |
| `src/ui.rs` | Console progress and desktop observer messages |
| `src/il2cpp.rs`, `src/vm.rs` | Metadata tables and per-build decryption |
| `src/offsets.rs`, `src/sdk.rs`, `src/package.rs`, `src/export.rs` | Resolution, shared header model, SDK package, and data formats |
| `src/cli.rs`, `src/runtime.rs` | Advanced commands and read-only process inspection |
| `docs/` | Static Explorer and published dataset |
| `assets/`, `build.rs` | Branding and embedded Windows resources |
| `tools/make_icon.py` | Regenerate matching PNG, SVG, and ICO assets |

The generation core includes its own PE reader, metadata parser, SHA-256, and a
minimal x86-64 emulator for the metadata VM. The Windows desktop host uses
Tao/Wry, native file dialogs, and JSON messages; its interface is embedded in the
executable and does not load a remote website.

</details>
