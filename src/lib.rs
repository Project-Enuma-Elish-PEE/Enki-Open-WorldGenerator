//! Enki OWG como biblioteca: o gerador pode ser usado pelo binário, por outros
//! crates Rust e pela biblioteca dinâmica (`native`) carregada no launcher.
//!
//! O alvo `cdylib` exporta uma ABI C mínima (ver `native.rs`), consumida pelo
//! Java via FFM (`java.lang.foreign`).

// documentação é parte do contrato público: nada público sem doc
#![warn(missing_docs)]

#[cfg(feature = "render")]
pub mod app;
#[cfg(feature = "render")]
pub mod egui_painter;
#[cfg(all(feature = "render", target_os = "android"))]
pub mod hud;
pub mod client;
pub mod maps;
pub mod native;
pub mod obj;
pub mod persist;
#[cfg(feature = "render")]
pub mod render;
pub mod terrain;
pub mod tree;
