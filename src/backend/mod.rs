//! Backend natif de Noos Flasher.
//!
//! Expose des fonctions Rust pures et un callback de progression temps réel,
//! consommés par l'interface Iced / libcosmic (Linux et Windows).

pub mod debloat;
pub mod drive;
#[cfg(target_os = "windows")]
pub mod drive_windows;
pub mod error;
pub mod updater;
pub mod writer;
#[cfg(target_os = "windows")]
pub mod writer_windows;
