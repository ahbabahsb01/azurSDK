<div align="center">

<img src="https://readme-typing-svg.demolab.com?font=JetBrains+Mono&weight=700&size=34&pause=1000&color=8B5CF6&center=true&vCenter=true&random=false&width=760&lines=azurSDK;IL2CPP+SDK+generator;metadata+dumper+for+Azur+Promilia" alt="azurSDK" />

<p>
  <img src="https://img.shields.io/badge/Rust-0.2.0-000?style=for-the-badge&logo=rust&logoColor=white&color=B7410E" alt="Rust" />
  <img src="https://img.shields.io/badge/IL2CPP-v31-8B5CF6?style=for-the-badge" alt="IL2CPP v31" />
  <img src="https://img.shields.io/badge/Platform-Windows-0078D4?style=for-the-badge&logo=windows" alt="Windows" />
  <img src="https://img.shields.io/badge/License-MIT-green?style=for-the-badge" alt="MIT" />
</p>

<img src="https://capsule-render.vercel.app/api?type=waving&color=0:0f0c29,50:302b63,100:24243e&height=120&section=header&text=&fontSize=0" width="100%" />

</div>

## What it does

`azurSDK` turns a live Azur Promilia install into a ready-to-include C++17 header:

- **decrypts** `global-metadata.dat` in-process -- the VM op table is re-derived from `GameAssembly.dll` machine code, nothing hardcoded,
- **resolves** field offsets and method RVAs straight from the module,
- **emits** one `struct` per type with `off_*` / `fn_*` constants,
- **detects updates** -- a manifest of build id + hashes means a patched client is regenerated automatically.

```text
game-dir ──► find metadata + GameAssembly.dll
              │
              ▼
        VM decrypt (ops re-derived per build)
              │
              ▼
        metadata tables (self-calibrated strides)
              │
              ▼
        sdk.hpp  +  sdk.hpp.manifest ──► skip if unchanged / rebuild if patched
```

## Quick start

```sh
cargo build --release

# generate (decrypt + dump) from an install directory
azursdk "C:/YostarGames/AZUPRO_JP" sdk.hpp

# filter to a namespace or type substring
azursdk "C:/YostarGames/AZUPRO_JP" player.hpp --filter Player

# regenerate whenever the game patches
azursdk "C:/YostarGames/AZUPRO_JP" sdk.hpp --watch --interval 30
```

Then in your module:

```cpp
#include "sdk.hpp"

uintptr_t base = /* GetModuleHandleA("GameAssembly.dll") */;
using update_fn = void(__fastcall*)(void* self, float dt);
auto update = reinterpret_cast<update_fn>(base + sdk::Azur_Gameplay_PlayerModule_BasePlayerController::fn_Update);
```

## How the metadata is cracked

The client ships a custom container (`0x1357FEDA`) wrapping a per-build VM transform.
`azup-dumper` locates the dispatcher in `GameAssembly.dll`, decodes each opcode's
handler, and replays the 64-byte program over every chunk -- key and bytecode come
from the file header, so the whole thing re-derives itself after every patch.

```
XOR      buf[p] ^= key[k] ^ imm
SUB      buf[p] -= key[k] ; buf[p] +/-= imm
ROT      buf[p] = ror8(buf[p], (key[k] +/- n) & 7)
SWAP     swap(buf[p], buf[q])
SUBDEC   r = buf[q]-1 ; buf[p] -= r ; buf[q] = r
```

## Companion: `azup-dumper`

```
info  decrypt  meta  methods  fields  cs  crack  find  sdk  rt  types  strings  dump  pe  exports  decode
```

`info` reports the build id, module hashes and anti-cheat surface; `crack` runs the
whole pipeline into an output folder; `rt` attaches read-only to the running game.

## Project layout

```
src/
  il2cpp.rs   metadata tables + self-calibration
  vm.rs       per-build VM decrypt
  offsets.rs  field offsets / method RVAs from the module
  sdk.rs      C++ header generator
  pe.rs       minimal PE reader      meta.rs   container classification
  runtime.rs  read-only process reader  sha256.rs  build fingerprints
  bin/
    azursdk.rs     CLI + update detection
    azup-dumper.rs workbench CLI
    calib.rs       table-layout diagnostics
```

<div align="center">

<img src="https://capsule-render.vercel.app/api?type=waving&color=0:0f0c29,50:302b63,100:24243e&height=100&section=footer" width="100%" />

</div>
