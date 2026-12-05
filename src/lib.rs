// azup-dumper library: IL2CPP metadata parsing, VM decrypt, offset/RVA resolution,
// and SDK generation. The `azurSDK` app depends on this crate.

pub mod il2cpp;
pub mod meta;
pub mod offsets;
pub mod pe;
pub mod runtime;
pub mod sdk;
pub mod sha256;
pub mod vm;
