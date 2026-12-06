use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cosmic::app::{ContextDrawer, Core, Task};
use cosmic::iced::{Event, Subscription, clipboard, event, stream, time, window};
use cosmic::widget::{self, about::About, segmented_button, toaster};
use cosmic::{Action, Application, ApplicationExt, Element};

use crate::backend::debloat::{self, DebloatFeatureDescriptor, WindowsCustomConfig};
use crate::backend::drive::{self, RemovableDrive};
use crate::backend::updater::{self, UpdateInfo};
use crate::backend::writer::{
    self, FileSystemType, FlashJobConfig, FlashMode, FlashProgressEvent, IsoInspection,
    PartitionScheme,
};

use super::APP_ID;
use super::views;

const APP_ICON_SVG: &[u8] = include_bytes!("../../assets/icons/noos-flasher.svg");

pub struct Flags {
    pub initial_iso: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Flash,
    Studio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextPage {
    About,
    Logs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    Recommended,
    All,
    Minimal,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewTab {
    Unattend,
    Debloat,
    FirstLogon,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogKind {
    ConfirmFlash,
    ScriptPreview(PreviewTab),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub level: LogLevel,
    pub message: String,
}

#[derive(Debug, Clone)]
pub enum Message {
    // Navigation & drawers
    SelectPage(segmented_button::Entity),
    OpenStudio,
    ToggleContextPage(ContextPage),
    CloseContextDrawer,
    OpenUrl(String),

    // Drives
    RefreshDrives,
    PollDrives,
    DrivesLoaded {
        result: Result<Vec<RemovableDrive>, String>,
        silent: bool,
    },
    SelectDrive(usize),

    // ISO / IMG
    BrowseIso,
    IsoFilePicked(Option<PathBuf>),
    FileDropped(PathBuf),
    IsoInspected(Result<IsoInspection, String>),

    // Options
    SelectMode(usize),
    SelectScheme(usize),
    SelectFs(usize),
    VolumeLabelChanged(String),

    // Windows Debloat Studio
    ToggleCustomEnabled(bool),
    ToggleForceLocal(bool),
    ToggleCreateLocal(bool),
    UsernameChanged(String),
    PasswordChanged(String),
    ToggleAutoLogon(bool),
    ToggleSkipPrivacy(bool),
    ToggleFrenchLocale(bool),
    ToggleDebloatFeature(String, bool),
    ApplyPreset(Preset),

    // Dialogs
    OpenConfirmDialog,
    OpenPreviewDialog,
    SelectPreviewTab(PreviewTab),
    CloseDialog,
    CopyPreviewScript,

    // Flashing
    ConfirmStartFlash,
    FlashProgress(FlashProgressEvent),
    FlashFinished(Result<(), String>),
    CancelFlash,

    // Logs & Toasts
    CopyLogs,
    ClearLogs,
    CloseToast(toaster::ToastId),

    // Updates
    CheckUpdates,
    UpdateChecked {
        result: Result<Option<UpdateInfo>, String>,
        silent: bool,
    },
    DismissUpdateBanner,
}

pub struct NoosFlasherApp {
    pub core: Core,
    pub about: About,
    pub page_model: segmented_button::SingleSelectModel,
    pub current_page: Page,
    pub context_page: ContextPage,
    pub active_dialog: Option<DialogKind>,
    pub toasts: toaster::Toasts<Message>,

    // Drives
    pub drives: Vec<RemovableDrive>,
    pub drive_labels: Vec<String>,
    pub selected_drive_idx: Option<usize>,
    pub is_loading_drives: bool,

    // ISO
    pub iso: Option<IsoInspection>,
    pub iso_error: Option<String>,
    pub is_inspecting_iso: bool,

    // Formatting options
    pub mode: FlashMode,
    pub scheme: PartitionScheme,
    pub fs_type: FileSystemType,
    pub volume_label: String,

    // Windows Debloat Studio
    pub catalog: Vec<DebloatFeatureDescriptor>,
    pub custom_enabled: bool,
    pub force_local_account: bool,
    pub create_local_user: bool,
    pub local_username: String,
    pub local_password: String,
    pub auto_logon: bool,
    pub skip_oobe_privacy: bool,
    pub set_french_locale: bool,
    pub enabled_features: HashSet<String>,

    // Flashing state
    pub is_flashing: bool,
    pub progress_stage: String,
    pub progress_percent: f32,
    pub progress_speed_mbps: f64,
    pub bytes_processed: u64,
    pub total_bytes: u64,
    pub cancel_flag: Arc<AtomicBool>,

    // Logs
    pub logs: Vec<LogEntry>,

    // Updates
    pub available_update: Option<UpdateInfo>,
    pub update_banner_dismissed: bool,
    pub is_checking_update: bool,
}

impl NoosFlasherApp {
    pub fn selected_drive(&self) -> Option<&RemovableDrive> {
        self.selected_drive_idx.and_then(|i| self.drives.get(i))
    }

    pub fn is_windows_studio_available(&self) -> bool {
        self.mode == FlashMode::WindowsUefi
            && self.iso.as_ref().map(|i| i.is_windows_iso).unwrap_or(false)
    }

    pub fn can_start_flash(&self) -> bool {
        !self.is_flashing
            && !self.is_inspecting_iso
            && self.selected_drive().is_some()
            && self.iso.is_some()
    }

    pub fn build_windows_custom_config(&self) -> WindowsCustomConfig {
        let mut enabled_features: Vec<String> = self.enabled_features.iter().cloned().collect();
        enabled_features.sort();

        WindowsCustomConfig {
            enabled: self.custom_enabled,
            force_local_account: self.force_local_account,
            create_local_user: self.create_local_user,
            local_username: debloat::sanitize_windows_username(&self.local_username),
            local_password: self.local_password.clone(),
            auto_logon: self.auto_logon && self.create_local_user,
            skip_oobe_privacy: self.skip_oobe_privacy,
            set_french_locale: self.set_french_locale,
            enabled_features,
        }
    }

    fn build_flash_job(&self) -> Option<FlashJobConfig> {
        let drive = self.selected_drive()?;
        let iso = self.iso.as_ref()?;
        let default_label = if self.mode == FlashMode::WindowsUefi {
            "WIN_UEFI"
        } else {
            "NOOS_USB"
        };
        let label = writer::sanitize_volume_label(&self.volume_label, default_label);
        let windows_custom = if self.is_windows_studio_available() {
            Some(self.build_windows_custom_config())
        } else {
            None
        };

        Some(FlashJobConfig {
            device_path: drive.path.clone(),
            iso_path: iso.path.clone(),
            mode: self.mode,
            partition_scheme: self.scheme,
            fs_type: self.fs_type,
            volume_label: label,
            windows_custom,
        })
    }

    fn push_log(&mut self, level: LogLevel, msg: impl Into<String>) {
        self.logs.push(LogEntry {
            level,
            message: msg.into(),
        });
        if self.logs.len() > 500 {
            let excess = self.logs.len() - 500;
            self.logs.drain(0..excess);
        }
    }

    fn push_toast(&mut self, message: impl Into<String>) -> Task<Message> {
        self.toasts
            .push(toaster::Toast::new(message))
            .map(Action::App)
    }

    fn sync_page_model_labels(&mut self) {
        let studio_label = format!(
            "Debloat Studio ({}/{})",
            self.enabled_features.len(),
            self.catalog.len()
        );
        let entities: Vec<_> = self.page_model.iter().collect();
        if let Some(&studio_entity) = entities.get(1) {
            self.page_model.text_set(studio_entity, studio_label);
        }
    }

    fn inspect_iso_task(&mut self, path: String) -> Task<Message> {
        self.is_inspecting_iso = true;
        self.iso_error = None;
        self.push_log(LogLevel::Info, format!("Analyse de l'image : {path}"));

        cosmic::task::future(async move {
            let res = tokio::task::spawn_blocking(move || writer::inspect_iso_file(&path))
                .await
                .map_err(|e| format!("Erreur interne d'analyse : {e}"))
                .and_then(|r| r.map_err(|e| e.to_string()));
            Action::App(Message::IsoInspected(res))
        })
    }

    fn check_updates_task(&mut self, silent: bool) -> Task<Message> {
        self.is_checking_update = true;
        cosmic::task::future(async move {
            let result = updater::check_for_update().await;
            Action::App(Message::UpdateChecked { result, silent })
        })
    }

    fn refresh_drives_task(&mut self, silent: bool) -> Task<Message> {
        if !silent {
            self.is_loading_drives = true;
        }
        cosmic::task::future(async move {
            let res = tokio::task::spawn_blocking(drive::list_removable_drives)
                .await
                .map_err(|e| format!("Erreur d'énumération : {e}"))
                .and_then(|r| r.map_err(|e| e.to_string()));
            Action::App(Message::DrivesLoaded {
                result: res,
                silent,
            })
        })
    }
}

impl Application for NoosFlasherApp {
    type Executor = cosmic::executor::Default;
    type Flags = Flags;
    type Message = Message;

    const APP_ID: &'static str = APP_ID;

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, flags: Self::Flags) -> (Self, Task<Self::Message>) {
        let catalog = debloat::get_debloat_catalog();
        let enabled_features: HashSet<String> = catalog
            .iter()
            .filter(|f| f.default_enabled)
            .map(|f| f.id.clone())
            .collect();

        let mut page_model = segmented_button::Model::builder()
            .insert(|b| b.text("Flashage").data(Page::Flash).activate())
            .insert(|b| {
                b.text(format!(
                    "Debloat Studio ({}/{})",
                    enabled_features.len(),
                    catalog.len()
                ))
                .data(Page::Studio)
            })
            .build();
        page_model.activate_position(0);

        let about = About::default()
            .name("Noos Flasher")
            .icon(widget::icon::from_svg_bytes(APP_ICON_SVG))
            .version(env!("CARGO_PKG_VERSION"))
            .author("Axel Valens (Chomiam)")
            .comments(
                "Créateur de clés USB bootables Linux (DD) et Windows 10/11 UEFI avec Debloat Studio, développé en Rust avec Iced et libcosmic.",
            )
            .copyright("© 2024–2026 Axel Valens")
            .license("MIT")
            .links([
                ("Dépôt GitHub", "https://github.com/Chomiam/noos-flasher"),
                (
                    "Signaler un bug",
                    "https://github.com/Chomiam/noos-flasher/issues",
                ),
            ]);

        let mut app = Self {
            core,
            about,
            page_model,
            current_page: Page::Flash,
            context_page: ContextPage::About,
            active_dialog: None,
            toasts: toaster::Toasts::new(Message::CloseToast),
            drives: Vec::new(),
            drive_labels: Vec::new(),
            selected_drive_idx: None,
            is_loading_drives: false,
            iso: None,
            iso_error: None,
            is_inspecting_iso: false,
            mode: FlashMode::LinuxDd,
            scheme: PartitionScheme::Gpt,
            fs_type: FileSystemType::Fat32,
            volume_label: "NOOS_USB".to_string(),
            catalog,
            custom_enabled: true,
            force_local_account: true,
            create_local_user: true,
            local_username: "Utilisateur".to_string(),
            local_password: String::new(),
            auto_logon: true,
            skip_oobe_privacy: true,
            set_french_locale: true,
            enabled_features,
            is_flashing: false,
            progress_stage: "Prêt".to_string(),
            progress_percent: 0.0,
            progress_speed_mbps: 0.0,
            bytes_processed: 0,
            total_bytes: 0,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            logs: Vec::new(),
            available_update: None,
            update_banner_dismissed: false,
            is_checking_update: false,
        };

        if !super::is_cosmic_desktop() {
            app.core.window.show_close = false;
            app.core.window.show_maximize = false;
            app.core.window.show_minimize = false;
        }

        app.set_header_title("Noos Flasher".to_string());
        app.push_log(
            LogLevel::Info,
            "Noos Flasher prêt. Sélectionnez une image disque et une clé USB.",
        );

        let mut tasks = vec![app.refresh_drives_task(false), app.check_updates_task(true)];
        if let Some(id) = app.core.main_window_id() {
            tasks.push(app.set_window_title("Noos Flasher".to_string(), id));
        }

        if let Some(path) = flags.initial_iso {
            tasks.push(app.inspect_iso_task(path));
        }

        (app, Task::batch(tasks))
    }

    fn header_center(&self) -> Vec<Element<'_, Self::Message>> {
        if self.is_windows_studio_available() {
            vec![
                widget::segmented_button::horizontal(&self.page_model)
                    .on_activate(Message::SelectPage)
                    .into(),
            ]
        } else {
            Vec::new()
        }
    }

    fn header_end(&self) -> Vec<Element<'_, Self::Message>> {
        let logs_btn = widget::tooltip(
            widget::button::icon(widget::icon::from_name("utilities-terminal-symbolic"))
                .on_press(Message::ToggleContextPage(ContextPage::Logs)),
            widget::text::body("Journal des opérations"),
            widget::tooltip::Position::Bottom,
        );

        let about_btn = widget::tooltip(
            widget::button::icon(widget::icon::from_name("help-about-symbolic"))
                .on_press(Message::ToggleContextPage(ContextPage::About)),
            widget::text::body("À propos"),
            widget::tooltip::Position::Bottom,
        );

        vec![logs_btn.into(), about_btn.into()]
    }

    fn context_drawer(&self) -> Option<ContextDrawer<'_, Self::Message>> {
        if !self.core.window.show_context {
            return None;
        }

        Some(match self.context_page {
            ContextPage::About => {
                let update_btn = widget::button::standard(if self.is_checking_update {
                    "Vérification…"
                } else {
                    "Vérifier les mises à jour"
                })
                .on_press_maybe((!self.is_checking_update).then_some(Message::CheckUpdates));

                cosmic::app::context_drawer::about(
                    &self.about,
                    |url| Message::OpenUrl(url.to_string()),
                    Message::CloseContextDrawer,
                )
                .title("À propos")
                .footer(update_btn)
            }
            ContextPage::Logs => views::logs_drawer(self),
        })
    }

    fn dialog(&self) -> Option<Element<'_, Self::Message>> {
        match self.active_dialog {
            Some(DialogKind::ConfirmFlash) => Some(views::confirm_flash_dialog(self)),
            Some(DialogKind::ScriptPreview(tab)) => Some(views::script_preview_dialog(self, tab)),
            None => None,
        }
    }

    fn footer(&self) -> Option<Element<'_, Self::Message>> {
        Some(views::footer(self))
    }

    fn subscription(&self) -> Subscription<Self::Message> {
        let file_drop = event::listen_with(|evt, _status, _id| match evt {
            Event::Window(window::Event::FileDropped(paths)) => {
                paths.into_iter().next().map(Message::FileDropped)
            }
            _ => None,
        });

        if self.is_flashing {
            file_drop
        } else {
            let usb_poll = time::every(Duration::from_secs(2)).map(|_| Message::PollDrives);
            Subscription::batch([file_drop, usb_poll])
        }
    }

    fn on_escape(&mut self) -> Task<Self::Message> {
        if self.active_dialog.is_some() {
            self.active_dialog = None;
        } else if self.core.window.show_context {
            self.set_show_context(false);
        }
        Task::none()
    }

    fn update(&mut self, message: Self::Message) -> Task<Self::Message> {
        match message {
            Message::SelectPage(entity) => {
                self.page_model.activate(entity);
                if let Some(&page) = self.page_model.data::<Page>(entity) {
                    self.current_page = page;
                }
                Task::none()
            }

            Message::OpenStudio => {
                if self.is_windows_studio_available() {
                    self.page_model.activate_position(1);
                    self.current_page = Page::Studio;
                }
                Task::none()
            }

            Message::ToggleContextPage(page) => {
                if self.core.window.show_context && self.context_page == page {
                    self.set_show_context(false);
                } else {
                    self.context_page = page;
                    self.set_show_context(true);
                }
                Task::none()
            }

            Message::CloseContextDrawer => {
                self.set_show_context(false);
                Task::none()
            }

            Message::OpenUrl(url) => {
                #[cfg(target_os = "linux")]
                let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
                #[cfg(target_os = "windows")]
                let _ = std::process::Command::new("cmd")
                    .args(["/C", "start", "", &url])
                    .spawn();
                Task::none()
            }

            Message::RefreshDrives => {
                if self.is_flashing {
                    return Task::none();
                }
                self.refresh_drives_task(false)
            }

            Message::PollDrives => {
                if self.is_flashing || self.is_loading_drives {
                    return Task::none();
                }
                self.refresh_drives_task(true)
            }

            Message::DrivesLoaded { result, silent } => {
                if !silent {
                    self.is_loading_drives = false;
                }
                match result {
                    Ok(drives) => {
                        let same_list = drives.len() == self.drives.len()
                            && drives.iter().zip(self.drives.iter()).all(|(a, b)| {
                                a.path == b.path
                                    && a.size_bytes == b.size_bytes
                                    && a.mountpoint_display == b.mountpoint_display
                            });
                        if silent && same_list {
                            return Task::none();
                        }

                        let prev_paths: HashSet<String> =
                            self.drives.iter().map(|d| d.path.clone()).collect();
                        let newly_plugged: Option<String> = drives
                            .iter()
                            .find(|d| !prev_paths.contains(&d.path))
                            .map(|d| format!("{} {} ({})", d.vendor, d.model, d.size_formatted));

                        let prev_path = self.selected_drive().map(|d| d.path.clone());
                        self.drive_labels = drives
                            .iter()
                            .map(|d| {
                                format!(
                                    "{} {} — {} ({})",
                                    d.vendor, d.model, d.size_formatted, d.path
                                )
                            })
                            .collect();
                        self.selected_drive_idx = prev_path
                            .and_then(|p| drives.iter().position(|d| d.path == p))
                            .or_else(|| (!drives.is_empty()).then_some(0));
                        let count = drives.len();
                        self.drives = drives;

                        if silent {
                            if let Some(desc) = newly_plugged {
                                let msg = format!("Clé USB détectée : {desc}");
                                self.push_log(LogLevel::Info, msg.clone());
                                return self.push_toast(msg);
                            }
                            self.push_log(
                                LogLevel::Info,
                                if count == 0 {
                                    "Clé USB débranchée.".to_string()
                                } else {
                                    format!("Liste USB mise à jour ({count} périphérique(s)).")
                                },
                            );
                            Task::none()
                        } else {
                            self.push_log(
                                LogLevel::Info,
                                if count == 0 {
                                    "Aucune clé USB amovible détectée.".to_string()
                                } else {
                                    format!("{count} périphérique(s) USB amovible(s) détecté(s).")
                                },
                            );
                            Task::none()
                        }
                    }
                    Err(err) => {
                        if silent {
                            return Task::none();
                        }
                        self.drives.clear();
                        self.drive_labels.clear();
                        self.selected_drive_idx = None;
                        self.push_log(LogLevel::Error, format!("Détection USB échouée : {err}"));
                        self.push_toast(format!("Erreur USB : {err}"))
                    }
                }
            }

            Message::SelectDrive(idx) => {
                if !self.is_flashing && idx < self.drives.len() {
                    self.selected_drive_idx = Some(idx);
                }
                Task::none()
            }

            Message::BrowseIso => {
                if self.is_flashing {
                    return Task::none();
                }
                cosmic::task::future(async {
                    let picked = rfd::AsyncFileDialog::new()
                        .set_title("Sélectionner une image disque (.iso / .img)")
                        .add_filter(
                            "Images disque (*.iso, *.img)",
                            &["iso", "img", "ISO", "IMG"],
                        )
                        .pick_file()
                        .await
                        .map(|handle| handle.path().to_path_buf());
                    Action::App(Message::IsoFilePicked(picked))
                })
            }

            Message::IsoFilePicked(Some(path)) | Message::FileDropped(path) => {
                if self.is_flashing {
                    return Task::none();
                }
                let path_str = path.to_string_lossy().to_string();
                self.inspect_iso_task(path_str)
            }

            Message::IsoFilePicked(None) => Task::none(),

            Message::IsoInspected(result) => {
                self.is_inspecting_iso = false;
                match result {
                    Ok(info) => {
                        self.mode = info.recommended_mode;
                        self.scheme = info.recommended_scheme;
                        self.fs_type = info.recommended_fs;
                        let default_label = if info.is_windows_iso {
                            "WIN_UEFI"
                        } else {
                            "NOOS_USB"
                        };
                        self.volume_label =
                            writer::sanitize_volume_label(&info.volume_label, default_label);
                        self.total_bytes = info.size_bytes;

                        let msg = format!(
                            "Image détectée : {} ({}, {})",
                            info.file_name, info.kind_label, info.size_formatted
                        );
                        self.iso = Some(info);
                        self.iso_error = None;

                        if !self.is_windows_studio_available() && self.current_page == Page::Studio
                        {
                            self.page_model.activate_position(0);
                            self.current_page = Page::Flash;
                        }

                        self.push_log(LogLevel::Success, msg.clone());
                        self.push_toast(msg)
                    }
                    Err(err) => {
                        self.iso = None;
                        self.iso_error = Some(err.clone());
                        self.push_log(LogLevel::Error, format!("Image invalide : {err}"));
                        self.push_toast(format!("Image invalide : {err}"))
                    }
                }
            }

            Message::SelectMode(idx) => {
                if self.is_flashing {
                    return Task::none();
                }
                self.mode = if idx == 1 {
                    FlashMode::WindowsUefi
                } else {
                    FlashMode::LinuxDd
                };
                if !self.is_windows_studio_available() && self.current_page == Page::Studio {
                    self.page_model.activate_position(0);
                    self.current_page = Page::Flash;
                }
                Task::none()
            }

            Message::SelectScheme(idx) => {
                if !self.is_flashing {
                    self.scheme = if idx == 1 {
                        PartitionScheme::Mbr
                    } else {
                        PartitionScheme::Gpt
                    };
                }
                Task::none()
            }

            Message::SelectFs(idx) => {
                if !self.is_flashing {
                    self.fs_type = if idx == 1 {
                        FileSystemType::Ntfs
                    } else {
                        FileSystemType::Fat32
                    };
                }
                Task::none()
            }

            Message::VolumeLabelChanged(val) => {
                if !self.is_flashing {
                    self.volume_label = val;
                }
                Task::none()
            }

            Message::ToggleCustomEnabled(v) => {
                self.custom_enabled = v;
                Task::none()
            }
            Message::ToggleForceLocal(v) => {
                self.force_local_account = v;
                Task::none()
            }
            Message::ToggleCreateLocal(v) => {
                self.create_local_user = v;
                Task::none()
            }
            Message::UsernameChanged(v) => {
                self.local_username = v;
                Task::none()
            }
            Message::PasswordChanged(v) => {
                self.local_password = v;
                Task::none()
            }
            Message::ToggleAutoLogon(v) => {
                self.auto_logon = v;
                Task::none()
            }
            Message::ToggleSkipPrivacy(v) => {
                self.skip_oobe_privacy = v;
                Task::none()
            }
            Message::ToggleFrenchLocale(v) => {
                self.set_french_locale = v;
                Task::none()
            }

            Message::ToggleDebloatFeature(id, enabled) => {
                if enabled {
                    self.enabled_features.insert(id);
                } else {
                    self.enabled_features.remove(&id);
                }
                self.sync_page_model_labels();
                Task::none()
            }

            Message::ApplyPreset(preset) => {
                self.enabled_features.clear();
                match preset {
                    Preset::Recommended => {
                        for f in &self.catalog {
                            if f.default_enabled {
                                self.enabled_features.insert(f.id.clone());
                            }
                        }
                    }
                    Preset::All => {
                        for f in &self.catalog {
                            self.enabled_features.insert(f.id.clone());
                        }
                    }
                    Preset::Minimal => {
                        for id in [
                            "bypass_win11_hw",
                            "bypass_ram_storage",
                            "disable_bitlocker_auto",
                            "remove_copilot",
                            "disable_windows_recall",
                        ] {
                            self.enabled_features.insert(id.to_string());
                        }
                    }
                    Preset::None => {}
                }
                self.sync_page_model_labels();
                Task::none()
            }

            Message::OpenConfirmDialog => {
                if self.can_start_flash() {
                    self.active_dialog = Some(DialogKind::ConfirmFlash);
                }
                Task::none()
            }

            Message::OpenPreviewDialog => {
                self.active_dialog = Some(DialogKind::ScriptPreview(PreviewTab::Unattend));
                Task::none()
            }

            Message::SelectPreviewTab(tab) => {
                self.active_dialog = Some(DialogKind::ScriptPreview(tab));
                Task::none()
            }

            Message::CloseDialog => {
                self.active_dialog = None;
                Task::none()
            }

            Message::CopyPreviewScript => {
                let tab = match self.active_dialog {
                    Some(DialogKind::ScriptPreview(t)) => t,
                    _ => PreviewTab::Unattend,
                };
                let cfg = self.build_windows_custom_config();
                let content = match tab {
                    PreviewTab::Unattend => debloat::generate_autounattend_xml(&cfg),
                    PreviewTab::Debloat => debloat::generate_debloat_powershell_script(&cfg),
                    PreviewTab::FirstLogon => debloat::generate_firstlogon_powershell_script(&cfg),
                };
                Task::batch([
                    clipboard::write(content),
                    self.push_toast("Script copié dans le presse-papiers."),
                ])
            }

            Message::ConfirmStartFlash => {
                self.active_dialog = None;
                let Some(job) = self.build_flash_job() else {
                    return Task::none();
                };

                self.is_flashing = true;
                self.page_model.activate_position(0);
                self.current_page = Page::Flash;
                #[cfg(target_os = "linux")]
                {
                    self.progress_stage = "Demande d'élévation de privilèges (Polkit)…".to_string();
                }
                #[cfg(target_os = "windows")]
                {
                    self.progress_stage = "Préparation de l'écriture sur la clé USB…".to_string();
                }
                self.progress_percent = 0.0;
                self.progress_speed_mbps = 0.0;
                self.bytes_processed = 0;
                self.total_bytes = self.iso.as_ref().map(|i| i.size_bytes).unwrap_or(0);
                self.cancel_flag = Arc::new(AtomicBool::new(false));

                self.push_log(
                    LogLevel::Info,
                    format!(
                        "Démarrage du flashage ({}) : {} → {}",
                        job.mode.as_str(),
                        job.iso_path,
                        job.device_path
                    ),
                );

                let cancel_flag = self.cancel_flag.clone();
                let flash_stream = stream::channel(
                    64,
                    move |mut output: cosmic::iced::futures::channel::mpsc::Sender<Message>| async move {
                        let (tx, mut rx) =
                            tokio::sync::mpsc::unbounded_channel::<FlashProgressEvent>();

                        let progress_cb: writer::ProgressCallback = Arc::new(move |evt| {
                            let _ = tx.send(evt);
                        });

                        let worker_handle = tokio::spawn(async move {
                            writer::execute_flash_job(job, cancel_flag, progress_cb)
                                .await
                                .map_err(|e| e.to_string())
                        });

                        while let Some(evt) = rx.recv().await {
                            let _ = output.try_send(Message::FlashProgress(evt));
                        }

                        let final_res = match worker_handle.await {
                            Ok(res) => res,
                            Err(e) => Err(format!("Erreur interne du worker : {e}")),
                        };
                        let _ = output.try_send(Message::FlashFinished(final_res));
                    },
                );

                cosmic::task::stream(flash_stream).map(Action::App)
            }

            Message::FlashProgress(evt) => {
                if !evt.stage.is_empty() {
                    self.progress_stage = evt.stage;
                }
                self.progress_percent = (evt.percent as f32).clamp(0.0, 100.0);
                self.progress_speed_mbps = evt.speed_mbps;
                self.bytes_processed = evt.bytes_processed;
                if evt.total_bytes > 0 {
                    self.total_bytes = evt.total_bytes;
                }
                if let Some(log) = evt.log {
                    let level = if evt.error.is_some() {
                        LogLevel::Error
                    } else if evt.completed {
                        LogLevel::Success
                    } else {
                        LogLevel::Info
                    };
                    self.push_log(level, log);
                }
                Task::none()
            }

            Message::FlashFinished(result) => {
                self.is_flashing = false;
                let toast_task = match result {
                    Ok(()) => {
                        self.progress_percent = 100.0;
                        self.progress_stage = "Clé USB prête !".to_string();
                        self.push_log(
                            LogLevel::Success,
                            "Flashage terminé avec succès. Vous pouvez retirer la clé USB en toute sécurité.",
                        );
                        self.push_toast("Clé USB créée avec succès !")
                    }
                    Err(err) => {
                        self.progress_stage = "Opération interrompue".to_string();
                        self.push_log(LogLevel::Error, format!("Échec : {err}"));
                        self.push_toast(format!("Échec : {err}"))
                    }
                };
                Task::batch([toast_task, self.refresh_drives_task(false)])
            }

            Message::CancelFlash => {
                if self.is_flashing {
                    self.cancel_flag.store(true, Ordering::SeqCst);
                    self.progress_stage = "Annulation en cours…".to_string();
                    self.push_log(LogLevel::Info, "Demande d'annulation envoyée au worker…");
                }
                Task::none()
            }

            Message::CopyLogs => {
                let text: String = self
                    .logs
                    .iter()
                    .map(|e| {
                        let tag = match e.level {
                            LogLevel::Info => "[INFO]",
                            LogLevel::Success => "[OK]",
                            LogLevel::Error => "[ERREUR]",
                        };
                        format!("{tag} {}", e.message)
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                Task::batch([
                    clipboard::write(text),
                    self.push_toast("Journal copié dans le presse-papiers."),
                ])
            }

            Message::ClearLogs => {
                self.logs.clear();
                Task::none()
            }

            Message::CloseToast(id) => {
                self.toasts.remove(id);
                Task::none()
            }

            Message::CheckUpdates => {
                if self.is_checking_update {
                    return Task::none();
                }
                self.check_updates_task(false)
            }

            Message::UpdateChecked { result, silent } => {
                self.is_checking_update = false;
                match result {
                    Ok(Some(info)) => {
                        let ver = info.version.clone();
                        self.available_update = Some(info);
                        self.update_banner_dismissed = false;
                        self.push_log(LogLevel::Info, format!("Mise à jour disponible : {ver}."));
                        self.push_toast(format!("Nouvelle version disponible : {ver}"))
                    }
                    Ok(None) => {
                        if silent {
                            Task::none()
                        } else {
                            self.push_toast(format!(
                                "Noos Flasher v{} est déjà à jour.",
                                env!("CARGO_PKG_VERSION")
                            ))
                        }
                    }
                    Err(err) => {
                        if silent {
                            Task::none()
                        } else {
                            self.push_log(
                                LogLevel::Error,
                                format!("Vérification de mise à jour échouée : {err}"),
                            );
                            self.push_toast(format!(
                                "Impossible de vérifier les mises à jour : {err}"
                            ))
                        }
                    }
                }
            }

            Message::DismissUpdateBanner => {
                self.update_banner_dismissed = true;
                Task::none()
            }
        }
    }

    fn view(&self) -> Element<'_, Self::Message> {
        let content = match self.current_page {
            Page::Flash => views::flash_view(self),
            Page::Studio => views::studio_view(self),
        };

        toaster::toaster(&self.toasts, content)
    }
}
