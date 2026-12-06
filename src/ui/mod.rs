mod app;
mod views;

use cosmic::iced::{Limits, Size};

/// Identifiant d'application utilisé par COSMIC, Wayland, Polkit et le fichier `.desktop`.
pub const APP_ID: &str = "io.github.chomiam.NoosFlasher";

/// Indique si l'application tourne sous le bureau COSMIC (qui fournit les icônes et CSD natives).
pub fn is_cosmic_desktop() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::env::var("XDG_CURRENT_DESKTOP")
            .map(|v| v.to_ascii_uppercase().contains("COSMIC"))
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Sélectionne un thème d'icônes symboliques présent sur le système lorsque le thème `Cosmic`
/// n'est pas installé (ex. KDE, GNOME, XFCE, AppImage).
#[cfg(target_os = "linux")]
fn fallback_icon_theme() -> Option<String> {
    use std::path::Path;

    let has_theme = |name: &str| {
        Path::new("/usr/share/icons").join(name).is_dir()
            || std::env::var_os("HOME")
                .map(|h| Path::new(&h).join(".local/share/icons").join(name).is_dir())
                .unwrap_or(false)
    };

    if has_theme("Cosmic") {
        return None;
    }

    for candidate in ["Adwaita", "breeze", "Papirus", "hicolor"] {
        if has_theme(candidate) {
            return Some(candidate.to_string());
        }
    }
    None
}

pub fn run(initial_iso: Option<String>) -> cosmic::iced::Result {
    let use_csd = is_cosmic_desktop();
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut settings = cosmic::app::Settings::default()
        .client_decorations(use_csd)
        .size(Size::new(860.0, 760.0))
        .size_limits(Limits::NONE.min_width(640.0).min_height(560.0));

    #[cfg(target_os = "linux")]
    if let Some(theme) = fallback_icon_theme() {
        settings = settings.default_icon_theme(theme);
    }

    cosmic::app::run::<app::NoosFlasherApp>(settings, app::Flags { initial_iso })
}
