//! Carga diferida de `winhttp.dll`: solo la usa el proceso hijo `--fetch`
//! (ver `src/net.rs`). Sin esto, el residente la cargaría al arrancar
//! aunque nunca la llame.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:winhttp.dll");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
    }
}
