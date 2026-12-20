//! El icono de Studio (`studio.rc`), el mismo que el de Harusaka.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rerun-if-changed=studio.rc");
        println!("cargo:rerun-if-changed=../assets/harusaka.ico");
        embed_resource::compile("studio.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("no se pudo compilar studio.rc");
    }
}
