<div align="center">

<img src="assets/logo.png" width="132" alt="azurSDK logo" />

<img src="https://readme-typing-svg.demolab.com?font=JetBrains+Mono&weight=700&size=34&pause=1000&color=8B5CF6&center=true&vCenter=true&random=false&width=760&lines=azurSDK;IL2CPP+SDK+generator;metadata+dumper+for+Azur+Promilia" alt="azurSDK" />

<p>
  <img src="https://img.shields.io/badge/Rust-0.1.0-000?style=for-the-badge&logo=rust&logoColor=white&color=B7410E" alt="Rust" />
  <img src="https://img.shields.io/badge/IL2CPP-v31-8B5CF6?style=for-the-badge" alt="IL2CPP v31" />
  <img src="https://img.shields.io/badge/Platform-Windows-0078D4?style=for-the-badge&logo=windows" alt="Windows" />
  <img src="https://img.shields.io/badge/License-MIT-green?style=for-the-badge" alt="MIT" />
</p>

<p><a href="https://ahbabahsb01.github.io/azurSDK/"><b>▸ browse the dump online</b></a></p>

<img src="https://capsule-render.vercel.app/api?type=waving&color=0:0f0c29,50:302b63,100:24243e&height=120&section=header&text=&fontSize=0" width="100%" />

</div>

## What it does

One binary. It finds your Azur Promilia install on its own, then turns it into a
ready-to-include C++17 header:

- **auto-detects** the install across every fixed drive (`YostarGames` layouts,
  `SteamLibrary`, `Games/YostarGames`), matching on Azur Promilia's own markers --
  `azursdk detect` lists every install found -- or takes `--install <dir>` / `AZUP_GAME_DIR`,
- **decrypts** `global-metadata.dat` in-process -- the VM op table is re-derived from `GameAssembly.dll` machine code, nothing hardcoded,
- **resolves** field offsets and method RVAs straight from the module,
- **emits** one `struct` per type with `off_*` / `fn_*` constants,
- **detects updates** -- a manifest of build id + hashes means a patched client is regenerated automatically.

```text
install dir (auto-detected)
   │  find global-metadata.dat + GameAssembly.dll
   ▼
VM decrypt (ops re-derived per build)
   ▼
metadata tables (self-calibrated strides)
   ▼
sdk.hpp  +  sdk.hpp.manifest ──► skip if unchanged / rebuild if patched
```

## Quick start

Just run it with no arguments (or double-click `azursdk.exe`). If exactly one
install is found it starts immediately and writes `sdk.hpp`; it only asks when
there is a choice to make (several installs, or none detected). The window
stays open until you press Enter.

```sh
cargo build --release

# wizard (asks only when needed), then generates sdk.hpp
azursdk

# or straight to a header (install auto-detected)
azursdk sdk.hpp

# see what was detected (several clients / regions can coexist)
azursdk detect

# explicit install dir, filtered to a namespace or type substring
azursdk --install "F:/YostarGames/AZUPRO_JP" player.hpp --filter Player

# regenerate whenever the game patches
azursdk sdk.hpp --watch --interval 30

# other output formats
azursdk dump.json --format json      # one JSON document
azursdk docs/data --format web      # index + chunks for the web viewer
```

Every run prints the stages with timings:

```text
  azurSDK 0.1.0  · IL2CPP SDK generator for Azur Promilia
  ─────────────────────────────────────────────────────────────

  [1/7] locate install          F:\YostarGames  1.31s
  [2/7] read game files         metadata 53.0 MB · GameAssembly 296.7 MB  162ms
  [3/7] check build             AZUPRO_JP 1.0.2 · changed / new  1.55s
  [4/7] decrypt metadata (VM)
        ████████████████████████  100%  868,358 / 868,358
        53.0 MB decrypted  248ms
  [5/7] parse metadata          v31 · 53,640 types · 441,653 methods  3ms
  [6/7] resolve + generate      24,127 structs · filter Player  1.43s
  [7/7] write header            37.3 MB · sdk.hpp.manifest  0ms

  done  4.70s  →  sdk.hpp  37.3 MB  24,127 structs
```

Set `NO_COLOR=1` to disable colors; `--quiet` prints only the output path.

Then in your module:

```cpp
#include "sdk.hpp"

uintptr_t base = /* GetModuleHandleA("GameAssembly.dll") */;
using update_fn = void(__fastcall*)(void* self, float dt);
auto update = reinterpret_cast<update_fn>(base + sdk::Azur_Gameplay_PlayerModule_BasePlayerController::fn_Update);
```

## Output formats

| `--format` | output | use |
|---|---|---|
| `hpp` (default) | C++17 header | include in a module |
| `json` | one JSON document | tooling, diffing |
| `web` | `<dir>/index.json` + `<dir>/types-NNNN.json` | the web viewer in `docs/` |

The web viewer at https://ahbabahsb01.github.io/azurSDK/ is served from `docs/`
by GitHub Pages; regenerate its data with `azursdk docs/data --format web`.

## Workbench commands

The same binary carries the dumper:

```text
info  pe  exports  meta  decode  decrypt  types  strings  dump
methods  fields  cs  crack  find  rt  help  detect
```

`azursdk help` lists them. Highlights:

- `azursdk info` -- build id, module hashes, anti-cheat surface of the detected install
- `azursdk crack <game-dir> <out-dir> --cs` -- full pipeline: decrypt + types + fields + methods + dump.cs
- `azursdk find <meta> <GameAssembly.dll> <query>` -- quick RVA/offset lookup
- `azursdk rt --exe AzurPromiliaJP.exe` -- attach read-only to the running game

## How the metadata is cracked

The client ships a custom container (`0x1357FEDA`) wrapping a per-build VM transform.
`azursdk` locates the dispatcher in `GameAssembly.dll`, decodes each opcode's
handler, and replays the 64-byte program over every chunk -- key and bytecode come
from the file header, so the whole thing re-derives itself after every patch.

```
XOR      buf[p] ^= key[k] ^ imm
SUB      buf[p] -= key[k] ; buf[p] +/-= imm
ROT      buf[p] = ror8(buf[p], (key[k] +/- n) & 7)
SWAP     swap(buf[p], buf[q])
SUBDEC   r = buf[q]-1 ; buf[p] -= r ; buf[q] = r
```

## Trust / why an AV may flag it

A game-dumping tool is unsigned and touches `GameAssembly.dll`, so SmartScreen
and some AVs will warn -- that is expected, not proof of malware. What you can
check yourself:

- **The source is right here.** Everything the binary does is in `src/`; build
  it yourself with `cargo build --release` and compare.
- **No network, no telemetry.** The tool only reads the game files and writes
  the header you ask for (plus its `.manifest`).
- **Release matches the tag.** The released exe is built from the tagged
  commit with `cargo build --release`.
- **Unsigned by design.** Removing the SmartScreen warning requires a paid
  code-signing certificate; without one, the "unknown publisher" badge stays.

If Windows blocks the download, right-click the zip -> Properties -> Unblock, or
run `Unblock-File` in PowerShell.

## Project layout

```
src/
  cli.rs      workbench commands (info/decrypt/methods/fields/cs/crack/find/rt)
  gen.rs      generation pipeline + install detection
  ui.rs       terminal colors, stage lines, progress bar
  il2cpp.rs   metadata tables + self-calibration
  vm.rs       per-build VM decrypt
  offsets.rs  field offsets / method RVAs from the module
  sdk.rs      C++ header generator
  pe.rs       minimal PE reader        meta.rs   container classification
  runtime.rs  read-only process reader sha256.rs  build fingerprints
  bin/azursdk.rs  entry point: wizard, generate, update detection, dispatch
assets/
  icon.ico  logo.png  azursdk.rc  azursdk.manifest   (embedded via build.rs)
tools/
  calib.rs       table-layout diagnostics (not part of the build)
  make_icon.py   regenerates assets/icon.ico + logo.png
```

<div align="center">

<img src="https://capsule-render.vercel.app/api?type=waving&color=0:0f0c29,50:302b63,100:24243e&height=100&section=footer" width="100%" />

</div>
