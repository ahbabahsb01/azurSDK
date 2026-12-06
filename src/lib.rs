// azurSDK library: IL2CPP metadata parsing, VM decrypt, offset/RVA resolution,
// SDK generation, and the dumper/workbench CLI commands behind `azursdk`.

pub mod cli;
#[cfg(windows)]
pub mod desktop;
pub mod export;
pub mod gen;
pub mod il2cpp;
pub mod meta;
pub mod offsets;
pub mod output;
pub mod package;
pub mod pe;
pub mod runtime;
pub mod sdk;
pub mod sha256;
pub mod ui;
pub mod vm;
