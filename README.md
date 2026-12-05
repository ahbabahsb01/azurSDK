# azurSDK

IL2CPP SDK header generator and metadata/offset dumper for **Azur Promilia**
(Unity / IL2CPP x64, metadata v31).

It decrypts the game's `global-metadata.dat` in-process (the VM transform is
re-derived from `GameAssembly.dll`, nothing hardcoded), resolves field offsets
and method RVAs from the live module, and emits one C++17 header.

## Output

One `struct` per type in namespace `sdk`:

- field offsets as `static constexpr off_t off_<name> = 0x..;` (static fields
  flagged; static offset is into the static blob),
- method RVAs as `static constexpr rva_t fn_<name> = 0x..;` (relative to the
  module image base),
- the module's `il2cpp_*` export table in `sdk::il2cpp_api`.

Duplicate member or struct names get a numeric suffix (`fn_Update_2`,
`PlayerParty_2`). Compiler-generated helpers (`<>f__AnonymousType*`, `<Module>`,
`Microsoft.CodeAnalysis.*`, ...) are pruned unless `--helpers` is passed.

## Usage

```sh
# From an install directory (decrypt + generate in one step):
azursdk "C:/YostarGames/AZUPRO_JP" sdk.hpp

# Filter to a type-name substring:
azursdk "C:/YostarGames/AZUPRO_JP" player.hpp --filter Player

# Regenerate even when the manifest says the build is unchanged:
azursdk "C:/YostarGames/AZUPRO_JP" sdk.hpp --force

# Auto-regenerate whenever the game updates:
azursdk "C:/YostarGames/AZUPRO_JP" sdk.hpp --watch --interval 30

# Explicit pair (metadata must already be decrypted):
azursdk global-metadata.decrypted.dat GameAssembly.dll sdk.hpp
```

Then in an internal module:

```cpp
#include "sdk.hpp"

uintptr_t base = /* GetModuleHandleA("GameAssembly.dll") */;
using update_fn = void(__fastcall*)(void* self, float dt);
auto update = reinterpret_cast<update_fn>(base + sdk::Azur_Gameplay_PlayerModule_BasePlayerController::fn_Update);
```

## Auto update detection

Every generated header gets a sibling `<out>.manifest` recording the launcher
build id, the metadata SHA-256 and the module SHA-256. On the next run the
manifest is compared first: unchanged build -> generation is skipped;
changed build (game patched) -> the header is regenerated automatically.
`--watch` keeps the loop running, so a patched client is picked up on its own.
`--force` ignores the manifest.

## Companion tool: azup-dumper

`azup-dumper` is the metadata/offset workbench:

```
info    --game-dir <dir>              build id, engine version, module hashes, anti-cheat surface
pe      <module.dll>                 PE sections, image base, export summary
exports <module.dll> [substr]        list exports (default: il2cpp_*)
meta    <global-metadata.dat>        classify + container/entropy report
decode  <global-metadata.dat> <out>  strip the 0x150 container prefix
decrypt <global-metadata.dat> <GameAssembly.dll> <out>  VM decrypt
types   <global-metadata.dat>        list type names
strings <global-metadata.dat> <pat>  search the string heap
dump    <global-metadata.dat> [out]  type/field/method structural dump
methods <meta> <GameAssembly.dll> [out] [--filter s]  method name -> RVA
fields  <meta> <GameAssembly.dll> [out] [--filter s]  field name -> offset
cs      <meta> <GameAssembly.dll> [out.cs] [--filter s]  C#-style dump
crack   <game-dir> <out-dir> [--filter s] [--cs]  full pipeline
find    <meta> <GameAssembly.dll> <query>  quick RVA/offset lookup
sdk     <meta> <GameAssembly.dll> [out.hpp] [--filter s]  C++ SDK header
rt      --exe <name.exe> [--module M]  attach read-only, print module base+size
```

## Notes

- Nothing is hardcoded: table strides self-calibrate (the methods stride is
  cross-validated against the parameters table, the images stride against the
  type table), and offsets/RVAs are re-derived from `GameAssembly.dll` on
  every run, so regenerate after each patch.
- `global-metadata.dat` ships encrypted by a per-build VM transform; the
  decryptor reads the dispatcher out of the DLL machine code and re-derives
  the op table per build.

## Build

```sh
cargo build --release
# -> target/release/{azursdk,azup-dumper}.exe
```
