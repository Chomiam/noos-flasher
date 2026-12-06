use cosmic::app::ContextDrawer;
use cosmic::iced::{Alignment, Length};
use cosmic::widget::{
    self, button, column, container, dropdown, icon, row, scrollable, settings, text,
};
use cosmic::{Element, theme};

use crate::backend::debloat;
use crate::backend::writer::{FileSystemType, FlashMode, PartitionScheme};

use super::app::{LogLevel, Message, NoosFlasherApp, Preset, PreviewTab};

const MODE_LABELS: [&str; 2] = [
    "Mode DD — Écriture directe (Linux / IMG)",
    "Windows UEFI — Partitionnement + extraction + debloat",
];
const SCHEME_LABELS: [&str; 2] = ["GPT (UEFI moderne)", "MBR (BIOS / UEFI-CSM)"];
#[cfg(target_os = "linux")]
const FS_LABELS: [&str; 2] = [
    "FAT32 (UEFI universel + découpage wimlib)",
    "NTFS (fichiers > 4 Gio natifs)",
];
#[cfg(target_os = "windows")]
const FS_LABELS: [&str; 2] = [
    "FAT32 (UEFI universel + découpage DISM)",
    "NTFS (fichiers > 4 Gio natifs)",
];

fn format_bytes_compact(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} Gio", bytes as f64 / GIB)
    } else {
        format!("{:.1} Mio", bytes as f64 / MIB)
    }
}

pub fn flash_view(app: &NoosFlasherApp) -> Element<'_, Message> {
    let spacing = theme::spacing();
    let mut main_col = column::with_capacity(5).spacing(spacing.space_m);

    // Bannière discrète si une nouvelle version GitHub est disponible
    if let Some(update) = &app.available_update
        && !app.update_banner_dismissed
    {
        let update_actions = row::with_capacity(3)
            .spacing(spacing.space_xs)
            .align_y(Alignment::Center)
            .push(
                button::suggested("Télécharger")
                    .on_press(Message::OpenUrl(update.download_url.clone())),
            )
            .push(button::standard("Notes").on_press(Message::OpenUrl(update.release_url.clone())))
            .push(
                button::icon(icon::from_name("window-close-symbolic"))
                    .on_press(Message::DismissUpdateBanner),
            );

        let update_banner = settings::section().add(
            settings::item::builder(format!("Nouvelle version disponible : {}", update.version))
                .description(format!(
                    "Version installée : v{} — mise à jour prête sur GitHub",
                    env!("CARGO_PKG_VERSION")
                ))
                .control(update_actions),
        );
        main_col = main_col.push(update_banner);
    }

    // -----------------------------------------------------------------------
    // 1. Image disque (.iso / .img)
    // -----------------------------------------------------------------------
    let browse_btn = button::standard(if app.iso.is_some() {
        "Changer…"
    } else {
        "Parcourir…"
    })
    .on_press_maybe((!app.is_flashing).then_some(Message::BrowseIso));

    let iso_section = if app.is_inspecting_iso {
        settings::section()
            .title("1. Image disque")
            .add(settings::item(
                "Analyse en cours…",
                text::caption("Inspection des signatures d'amorçage et de la structure ISO"),
            ))
    } else if let Some(iso) = &app.iso {
        let mut boot_tags = Vec::new();
        if iso.is_hybrid_mbr {
            boot_tags.push("Hybride MBR");
        }
        if iso.has_gpt_header {
            boot_tags.push("GPT");
        }
        if iso.has_el_torito {
            boot_tags.push("El Torito");
        }
        if iso.is_udf {
            boot_tags.push("UDF");
        }
        let boot_summary = if boot_tags.is_empty() {
            "Image disque standard".to_string()
        } else {
            boot_tags.join(" · ")
        };

        let mut sec = settings::section().title("1. Image disque").add(
            settings::item::builder(&iso.file_name)
                .description(format!(
                    "{} — {} · {}",
                    iso.kind_label, iso.size_formatted, boot_summary
                ))
                .control(browse_btn),
        );

        if let Some(wim_fmt) = &iso.install_wim_formatted {
            let wim_desc = if iso.requires_wim_split_for_fat32
                && app.fs_type == FileSystemType::Fat32
            {
                format!(
                    "install.wim ({wim_fmt}) > 4 Gio — découpage automatique en .swm via wimlib embarqué"
                )
            } else {
                format!("install.wim détecté ({wim_fmt})")
            };
            sec = sec.add(settings::item("Image Windows", text::caption(wim_desc)));
        }

        sec
    } else {
        let mut sec = settings::section().title("1. Image disque").add(
            settings::item::builder("Aucune image sélectionnée")
                .description(
                    "Glissez un fichier .iso ou .img dans la fenêtre, ou cliquez sur Parcourir",
                )
                .control(browse_btn),
        );

        if let Some(err) = &app.iso_error {
            sec = sec.add(
                container(text::caption(format!("Erreur : {err}")))
                    .padding([spacing.space_xxs, spacing.space_s]),
            );
        }
        sec
    };

    main_col = main_col.push(iso_section);

    // -----------------------------------------------------------------------
    // 2. Clé USB cible
    // -----------------------------------------------------------------------
    let refresh_btn = widget::tooltip(
        button::icon(icon::from_name("view-refresh-symbolic")).on_press_maybe(
            (!app.is_flashing && !app.is_loading_drives).then_some(Message::RefreshDrives),
        ),
        text::body("Actualiser les clés USB"),
        widget::tooltip::Position::Top,
    );

    let mut drive_section = settings::section().title("2. Clé USB cible");

    if app.is_loading_drives {
        drive_section = drive_section.add(
            settings::item::builder("Recherche des périphériques amovibles…")
                .description(
                    "Les disques internes, NVMe et partitions système sont exclus par sécurité",
                )
                .control(refresh_btn),
        );
    } else if app.drives.is_empty() {
        drive_section = drive_section.add(
            settings::item::builder("Aucune clé USB détectée")
                .description("Branchez une clé USB — elle sera détectée automatiquement")
                .control(refresh_btn),
        );
    } else {
        let drive_picker = dropdown(
            &app.drive_labels,
            app.selected_drive_idx,
            Message::SelectDrive,
        );

        let control = row::with_capacity(2)
            .spacing(spacing.space_xs)
            .align_y(Alignment::Center)
            .push(drive_picker)
            .push(refresh_btn);

        let desc = if let Some(drive) = app.selected_drive() {
            format!(
                "{} · {} · Bus {} · {}",
                drive.path, drive.size_formatted, drive.transport, drive.mountpoint_display
            )
        } else {
            "Sélectionnez la clé USB à formater".to_string()
        };

        drive_section = drive_section.add(
            settings::item::builder("Périphérique")
                .description(desc)
                .control(control),
        );
    }

    main_col = main_col.push(drive_section);

    // -----------------------------------------------------------------------
    // 3. Options de création (affichage progressif selon le mode)
    // -----------------------------------------------------------------------
    let mode_idx = match app.mode {
        FlashMode::LinuxDd => 0,
        FlashMode::WindowsUefi => 1,
    };

    let mut options_section = settings::section().title("3. Options de création").add(
        settings::item::builder("Méthode de flashage")
            .description("Ajustée automatiquement selon l'image détectée")
            .control(dropdown(&MODE_LABELS, Some(mode_idx), Message::SelectMode)),
    );

    if app.mode == FlashMode::WindowsUefi {
        let scheme_idx = match app.scheme {
            PartitionScheme::Gpt => 0,
            PartitionScheme::Mbr => 1,
        };
        let fs_idx = match app.fs_type {
            FileSystemType::Fat32 => 0,
            FileSystemType::Ntfs => 1,
        };

        options_section = options_section
            .add(
                settings::item::builder("Schéma de partition").control(dropdown(
                    &SCHEME_LABELS,
                    Some(scheme_idx),
                    Message::SelectScheme,
                )),
            )
            .add(
                settings::item::builder("Système de fichiers").control(dropdown(
                    &FS_LABELS,
                    Some(fs_idx),
                    Message::SelectFs,
                )),
            )
            .add(
                settings::item::builder("Nom du volume").control(
                    widget::text_input("WIN_UEFI", &app.volume_label)
                        .on_input(Message::VolumeLabelChanged)
                        .width(Length::Fixed(220.0)),
                ),
            );
    }

    if app.is_windows_studio_available() {
        let studio_desc = if app.custom_enabled {
            format!(
                "autounattend.xml actif · {}/{} optimisations sélectionnées",
                app.enabled_features.len(),
                app.catalog.len()
            )
        } else {
            "Personnalisation Windows désactivée (installation standard)".to_string()
        };

        options_section = options_section.add(
            settings::item::builder("Debloat Studio Windows")
                .description(studio_desc)
                .control(
                    button::standard("Configurer…")
                        .on_press_maybe((!app.is_flashing).then_some(Message::OpenStudio)),
                ),
        );
    }

    main_col = main_col.push(options_section);

    let centered = container(main_col.max_width(760.0))
        .width(Length::Fill)
        .center_x(Length::Fill)
        .padding([
            spacing.space_m,
            spacing.space_l,
            spacing.space_l,
            spacing.space_l,
        ]);

    scrollable(centered)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

pub fn studio_view(app: &NoosFlasherApp) -> Element<'_, Message> {
    let spacing = theme::spacing();
    let mut main_col = column::with_capacity(8).spacing(spacing.space_m);

    // Master switch + preview button
    let header_controls = row::with_capacity(2)
        .spacing(spacing.space_s)
        .align_y(Alignment::Center)
        .push(
            button::standard("Aperçu des scripts")
                .on_press_maybe(app.custom_enabled.then_some(Message::OpenPreviewDialog)),
        )
        .push(widget::toggler(app.custom_enabled).on_toggle(Message::ToggleCustomEnabled));

    let master_section = settings::section().title("Personnalisation Windows").add(
        settings::item::builder("Injecter autounattend.xml et les scripts de debloat")
            .description(
                "Automatise l'installation Windows 10/11, le compte local et les optimisations",
            )
            .control(header_controls),
    );
    main_col = main_col.push(master_section);

    if app.custom_enabled {
        // Compte local & OOBE
        let mut oobe_section = settings::section()
            .title("Compte local & OOBE")
            .add(
                settings::item::builder("Forcer un compte local (BypassNRO)")
                    .description("Masque l'obligation de compte Microsoft et de connexion réseau")
                    .control(
                        widget::toggler(app.force_local_account)
                            .on_toggle(Message::ToggleForceLocal),
                    ),
            )
            .add(
                settings::item::builder("Créer un compte administrateur local")
                    .description("Préconfigure un utilisateur administrateur dès l'installation")
                    .control(
                        widget::toggler(app.create_local_user)
                            .on_toggle(Message::ToggleCreateLocal),
                    ),
            );

        if app.create_local_user {
            oobe_section = oobe_section
                .add(
                    settings::item::builder("Nom d'utilisateur").control(
                        widget::text_input("Utilisateur", &app.local_username)
                            .on_input(Message::UsernameChanged)
                            .width(Length::Fixed(240.0)),
                    ),
                )
                .add(
                    settings::item::builder("Mot de passe (optionnel)")
                        .description("Laisser vide pour ne pas définir de mot de passe")
                        .control(
                            widget::text_input("Sans mot de passe", &app.local_password)
                                .password()
                                .on_input(Message::PasswordChanged)
                                .width(Length::Fixed(240.0)),
                        ),
                )
                .add(
                    settings::item::builder("Connexion automatique au premier démarrage").control(
                        widget::toggler(app.auto_logon).on_toggle(Message::ToggleAutoLogon),
                    ),
                );
        }

        oobe_section = oobe_section
            .add(
                settings::item::builder("Ignorer les écrans de confidentialité et l'EULA").control(
                    widget::toggler(app.skip_oobe_privacy).on_toggle(Message::ToggleSkipPrivacy),
                ),
            )
            .add(
                settings::item::builder("Préconfigurer la langue en Français (fr-FR)")
                    .description("Clavier AZERTY et région France avec repli automatique")
                    .control(
                        widget::toggler(app.set_french_locale)
                            .on_toggle(Message::ToggleFrenchLocale),
                    ),
            );

        main_col = main_col.push(oobe_section);

        // Presets bar
        let presets_row = row::with_capacity(4)
            .spacing(spacing.space_xs)
            .push(
                button::standard("Recommandé").on_press(Message::ApplyPreset(Preset::Recommended)),
            )
            .push(button::standard("Tout").on_press(Message::ApplyPreset(Preset::All)))
            .push(button::standard("Minimal").on_press(Message::ApplyPreset(Preset::Minimal)))
            .push(button::standard("Aucun").on_press(Message::ApplyPreset(Preset::None)));

        let presets_section = settings::section().add(
            settings::item::builder(format!(
                "Profils d'optimisation ({}/{})",
                app.enabled_features.len(),
                app.catalog.len()
            ))
            .description("Appliquer rapidement une sélection prédéfinie")
            .control(presets_row),
        );
        main_col = main_col.push(presets_section);

        // Group features by category preserving catalog order
        let mut categories: Vec<&str> = Vec::new();
        for feat in &app.catalog {
            if !categories.contains(&feat.category.as_str()) {
                categories.push(feat.category.as_str());
            }
        }

        for category in categories {
            let mut cat_sec = settings::section().title(category);
            for feat in app.catalog.iter().filter(|f| f.category == category) {
                let is_on = app.enabled_features.contains(&feat.id);
                let id = feat.id.clone();
                cat_sec =
                    cat_sec.add(
                        settings::item::builder(&feat.title)
                            .description(&feat.description)
                            .control(widget::toggler(is_on).on_toggle(move |val| {
                                Message::ToggleDebloatFeature(id.clone(), val)
                            })),
                    );
            }
            main_col = main_col.push(cat_sec);
        }
    }

    let centered = container(main_col.max_width(760.0))
        .width(Length::Fill)
        .center_x(Length::Fill)
        .padding([
            spacing.space_m,
            spacing.space_l,
            spacing.space_l,
            spacing.space_l,
        ]);

    scrollable(centered)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

pub fn footer(app: &NoosFlasherApp) -> Element<'_, Message> {
    let spacing = theme::spacing();

    let bar_content: Element<'_, Message> = if app.is_flashing {
        let stats = format!(
            "{:.1} %  ·  {:.1} Mo/s  ·  {} / {}",
            app.progress_percent,
            app.progress_speed_mbps,
            format_bytes_compact(app.bytes_processed),
            format_bytes_compact(app.total_bytes),
        );

        let progress_col = column::with_capacity(2)
            .spacing(spacing.space_xxs)
            .width(Length::Fill)
            .push(
                row::with_capacity(2)
                    .align_y(Alignment::Center)
                    .push(text::body(&app.progress_stage).width(Length::Fill))
                    .push(text::caption(stats)),
            )
            .push(
                cosmic::iced::widget::progress_bar(0.0..=100.0, app.progress_percent)
                    .girth(6.0)
                    .length(Length::Fill),
            );

        row::with_capacity(2)
            .spacing(spacing.space_m)
            .align_y(Alignment::Center)
            .push(progress_col)
            .push(button::destructive("Annuler").on_press(Message::CancelFlash))
            .into()
    } else {
        let hint_text = if app.can_start_flash() {
            "Toutes les données de la clé USB sélectionnée seront définitivement effacées."
        } else if app.iso.is_none() {
            "Sélectionnez une image .iso ou .img pour commencer."
        } else {
            "Branchez et sélectionnez une clé USB cible."
        };

        row::with_capacity(2)
            .spacing(spacing.space_m)
            .align_y(Alignment::Center)
            .push(text::caption(hint_text).width(Length::Fill))
            .push(
                button::suggested("Démarrer le flashage")
                    .on_press_maybe(app.can_start_flash().then_some(Message::OpenConfirmDialog)),
            )
            .into()
    };

    container(container(bar_content).max_width(760.0).width(Length::Fill))
        .width(Length::Fill)
        .center_x(Length::Fill)
        .padding([spacing.space_s, spacing.space_l])
        .class(theme::Container::Card)
        .into()
}

pub fn logs_drawer(app: &NoosFlasherApp) -> ContextDrawer<'_, Message> {
    let spacing = theme::spacing();

    let mut log_col = column::with_capacity(app.logs.len().max(1)).spacing(spacing.space_xxs);
    if app.logs.is_empty() {
        log_col = log_col.push(text::caption("Aucune entrée dans le journal."));
    } else {
        for entry in &app.logs {
            let prefix = match entry.level {
                LogLevel::Info => "•",
                LogLevel::Success => "✓",
                LogLevel::Error => "✕",
            };
            log_col = log_col.push(text::caption(format!("{prefix} {}", entry.message)));
        }
    }

    let footer_actions = row::with_capacity(2)
        .spacing(spacing.space_xs)
        .push(
            button::standard("Copier")
                .on_press_maybe((!app.logs.is_empty()).then_some(Message::CopyLogs)),
        )
        .push(
            button::standard("Effacer")
                .on_press_maybe((!app.logs.is_empty()).then_some(Message::ClearLogs)),
        );

    cosmic::app::context_drawer::context_drawer(
        container(log_col).width(Length::Fill),
        Message::CloseContextDrawer,
    )
    .title("Journal des opérations")
    .footer(footer_actions)
}

pub fn confirm_flash_dialog(app: &NoosFlasherApp) -> Element<'_, Message> {
    let spacing = theme::spacing();
    let mut summary = settings::section();

    if let Some(drive) = app.selected_drive() {
        summary = summary.add(settings::item(
            "Clé USB cible",
            text::body(format!(
                "{} {} ({} — {})",
                drive.vendor, drive.model, drive.path, drive.size_formatted
            )),
        ));
    }

    if let Some(iso) = &app.iso {
        summary = summary.add(settings::item(
            "Image disque",
            text::body(format!("{} ({})", iso.file_name, iso.size_formatted)),
        ));
    }

    let mode_text = match app.mode {
        FlashMode::LinuxDd => "Mode DD (écriture brute par blocs)".to_string(),
        FlashMode::WindowsUefi => format!(
            "Windows UEFI · {} · {} · Label {}",
            app.scheme.as_str().to_uppercase(),
            app.fs_type.as_str().to_uppercase(),
            app.volume_label
        ),
    };
    summary = summary.add(settings::item("Méthode", text::body(mode_text)));

    if app.is_windows_studio_available() {
        let debloat_text = if app.custom_enabled {
            format!(
                "Actif ({}/{} optimisations)",
                app.enabled_features.len(),
                app.catalog.len()
            )
        } else {
            "Désactivé".to_string()
        };
        summary = summary.add(settings::item("Debloat Studio", text::body(debloat_text)));
    }

    widget::dialog()
        .title("Confirmer l'effacement et le flashage ?")
        .body("Toutes les partitions et données présentes sur la clé USB cible seront définitivement supprimées.")
        .control(container(summary).padding([spacing.space_xxs, 0]))
        .primary_action(button::destructive("Effacer et flasher").on_press(Message::ConfirmStartFlash))
        .secondary_action(button::standard("Annuler").on_press(Message::CloseDialog))
        .into()
}

pub fn script_preview_dialog(app: &NoosFlasherApp, tab: PreviewTab) -> Element<'_, Message> {
    let spacing = theme::spacing();
    let cfg = app.build_windows_custom_config();
    let content = match tab {
        PreviewTab::Unattend => debloat::generate_autounattend_xml(&cfg),
        PreviewTab::Debloat => debloat::generate_debloat_powershell_script(&cfg),
        PreviewTab::FirstLogon => debloat::generate_firstlogon_powershell_script(&cfg),
    };

    let tab_btn = |label: &'static str, target: PreviewTab| {
        if tab == target {
            button::suggested(label).on_press(Message::SelectPreviewTab(target))
        } else {
            button::standard(label).on_press(Message::SelectPreviewTab(target))
        }
    };

    let tabs = row::with_capacity(3)
        .spacing(spacing.space_xs)
        .push(tab_btn("autounattend.xml", PreviewTab::Unattend))
        .push(tab_btn("noos_debloat.ps1", PreviewTab::Debloat))
        .push(tab_btn("noos_firstlogon.ps1", PreviewTab::FirstLogon));

    let code_box = container(
        scrollable(text::monotext(content).size(12.0))
            .width(Length::Fill)
            .height(Length::Fixed(360.0)),
    )
    .padding(spacing.space_s)
    .class(theme::Container::Card);

    let body_col = column::with_capacity(2)
        .spacing(spacing.space_s)
        .push(tabs)
        .push(code_box);

    widget::dialog()
        .title("Aperçu des scripts générés")
        .control(body_col)
        .max_width(720.0)
        .primary_action(button::suggested("Copier").on_press(Message::CopyPreviewScript))
        .secondary_action(button::standard("Fermer").on_press(Message::CloseDialog))
        .into()
}
