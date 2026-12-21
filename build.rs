//! Opciones del enlazador.
//!
//! - Carga diferida de `winhttp.dll`: solo la usan los procesos hijo `--fetch`
//!   y `--pick-place` (ver `src/net.rs` y `src/place.rs`). Sin esto, el
//!   residente la cargaría al arrancar aunque nunca la llame.
//! - Carga diferida de `iphlpapi.dll`: solo la usa el proveedor `system` si
//!   algún widget muestra la velocidad de la red (ver `src/sys.rs`).
//! - El manifiesto (`harusaka.manifest`), con los controles de Windows de
//!   estilo actual.
//! - El icono (`harusaka.rc`, con `assets/harusaka.ico`).

fn main() {
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:winhttp.dll");
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:iphlpapi.dll");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
        let manifest = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap())
            .join("harusaka.manifest");
        println!("cargo:rerun-if-changed=harusaka.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest.display()
        );
        println!("cargo:rerun-if-changed=harusaka.rc");
        println!("cargo:rerun-if-changed=assets/harusaka.ico");
        embed_resource::compile("harusaka.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("no se pudo compilar harusaka.rc");
    }
}
