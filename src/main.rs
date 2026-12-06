#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Noos Flasher — créateur de clés USB bootables Linux et Windows UEFI.
//!
//! Sur Linux, le binaire sert à la fois d'interface graphique Iced / libcosmic et de
//! worker privilégié lancé par `pkexec` (`--privileged-worker`).
//! Sur Windows, l'exécutable embarque un manifeste UAC (`requireAdministrator`) et
//! pilote directement les disques USB amovibles.

mod backend;
mod ui;

// Compatibilité des chemins historiques du backend (`crate::drive`, etc.).
pub use backend::{debloat, drive, error, writer};

fn main() -> cosmic::iced::Result {
    let args: Vec<String> = std::env::args().collect();

    #[cfg(target_os = "linux")]
    {
        if args.iter().any(|arg| arg == "--privileged-worker-check") {
            std::process::exit(0);
        }

        if args.iter().any(|arg| arg == "--privileged-worker") {
            let exit_code = backend::writer::run_privileged_worker_from_args(&args);
            std::process::exit(exit_code);
        }
    }

    let initial_iso = args.into_iter().skip(1).find(|arg| !arg.starts_with('-'));
    ui::run(initial_iso)
}
