mod app;
mod views;

use cosmic::iced::{Limits, Size};

/// Identifiant d'application utilisé par COSMIC, Wayland, Polkit et le fichier `.desktop`.
pub const APP_ID: &str = "io.github.chomiam.NoosFlasher";

pub fn run(initial_iso: Option<String>) -> cosmic::iced::Result {
    let settings = cosmic::app::Settings::default()
        .size(Size::new(860.0, 760.0))
        .size_limits(Limits::NONE.min_width(640.0).min_height(560.0));

    cosmic::app::run::<app::NoosFlasherApp>(settings, app::Flags { initial_iso })
}
