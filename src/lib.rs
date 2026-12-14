//! Núcleo do Criador de Modelos, separado da interface.
//!
//! Tudo aqui é independente de GUI: dá pra reaproveitar em CLI, testes
//! ou em novas ferramentas.

pub mod colors;
pub mod history;
pub mod mesh;
pub mod model3mf;
pub mod processing;
pub mod render3d;
pub mod vectorize;
