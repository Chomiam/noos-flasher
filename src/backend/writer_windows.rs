#![cfg(target_os = "windows")]

use crate::debloat::write_unattend_and_debloat_to_usb;
use crate::drive::{disk_number_from_path, validate_target_device};
use crate::error::{AppError, AppResult};
use crate::writer::{
    FAT32_MAX_FILE_SIZE, FileSystemType, FlashJobConfig, FlashMode, FlashProgressEvent,
    PartitionScheme, ProgressCallback, sanitize_volume_label,
};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use walkdir::WalkDir;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn ps_escape(s: &str) -> String {
    s.replace('\'', "''")
}

fn run_powershell(script: &str) -> AppResult<String> {
    let output = Command::new("powershell.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let details = if !stderr.is_empty() { stderr } else { stdout };
        return Err(AppError::CommandFailed {
            cmd: "powershell.exe".to_string(),
            details,
        });
    }

    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Inspecte une image ISO via `Mount-DiskImage` natif Windows pour détecter `sources\install.wim` et UEFI.
pub fn inspect_windows_iso_native(iso_path: &str) -> (bool, Option<u64>, bool) {
    let escaped = ps_escape(iso_path);
    let script = format!(
        r#"
$ErrorActionPreference = 'Stop'
$img = $null
try {{
    $img = Mount-DiskImage -ImagePath '{escaped}' -PassThru
    $vol = $img | Get-Volume | Select-Object -First 1
    if (-not $vol -or -not $vol.DriveLetter) {{ exit 0 }}
    $root = "$($vol.DriveLetter):\"
    $wim = Join-Path $root 'sources\install.wim'
    $esd = Join-Path $root 'sources\install.esd'
    $boot = Join-Path $root 'sources\boot.wim'
    $efi1 = Join-Path $root 'efi\boot\bootx64.efi'
    $efi2 = Join-Path $root 'bootmgr.efi'
    $isWin = (Test-Path $wim) -or (Test-Path $esd) -or (Test-Path $boot)
    $hasEfi = (Test-Path $efi1) -or (Test-Path $efi2)
    $wimSize = if (Test-Path $wim) {{ (Get-Item $wim).Length }} else {{ '' }}
    Write-Output "$isWin|$wimSize|$hasEfi"
}} finally {{
    if ($img) {{ Dismount-DiskImage -ImagePath '{escaped}' -ErrorAction SilentlyContinue | Out-Null }}
}}
"#
    );

    let Ok(out) = run_powershell(&script) else {
        return (false, None, false);
    };
    let mut parts = out.trim().split('|');
    let is_win = parts
        .next()
        .map(|v| v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let wim_size = parts.next().and_then(|v| v.trim().parse::<u64>().ok());
    let has_efi = parts
        .next()
        .map(|v| v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    (is_win, wim_size, has_efi)
}

struct MountedIsoGuard {
    iso_path: String,
    drive_root: PathBuf,
}

impl MountedIsoGuard {
    fn mount(iso_path: &str) -> AppResult<Self> {
        let escaped = ps_escape(iso_path);
        let script = format!(
            r#"
$ErrorActionPreference = 'Stop'
$img = Mount-DiskImage -ImagePath '{escaped}' -PassThru
$vol = $img | Get-Volume | Select-Object -First 1
if (-not $vol -or -not $vol.DriveLetter) {{
    throw "Impossible de monter l'ISO ou d'obtenir sa lettre de lecteur."
}}
Write-Output "$($vol.DriveLetter):\"
"#
        );
        let root = run_powershell(&script)?;
        Ok(Self {
            iso_path: iso_path.to_string(),
            drive_root: PathBuf::from(root.trim()),
        })
    }
}

impl Drop for MountedIsoGuard {
    fn drop(&mut self) {
        let escaped = ps_escape(&self.iso_path);
        let _ = run_powershell(&format!(
            "Dismount-DiskImage -ImagePath '{escaped}' -ErrorAction SilentlyContinue | Out-Null"
        ));
    }
}

pub async fn execute_flash_windows(
    config: FlashJobConfig,
    cancel_flag: Arc<AtomicBool>,
    on_progress: ProgressCallback,
) -> AppResult<()> {
    tokio::task::spawn_blocking(move || run_flash_sync(config, cancel_flag, on_progress))
        .await
        .map_err(|e| {
            AppError::Other(anyhow::anyhow!(
                "Erreur interne du thread de flashage : {e}"
            ))
        })?
}

fn run_flash_sync(
    config: FlashJobConfig,
    cancel_flag: Arc<AtomicBool>,
    on_progress: ProgressCallback,
) -> AppResult<()> {
    let drive = validate_target_device(&config.device_path)?;
    let disk_num = disk_number_from_path(&drive.path)?;

    match config.mode {
        FlashMode::LinuxDd => {
            flash_dd_windows(&config, disk_num, &drive.path, cancel_flag, on_progress)
        }
        FlashMode::WindowsUefi => flash_windows_uefi(&config, disk_num, cancel_flag, on_progress),
    }
}

fn flash_dd_windows(
    config: &FlashJobConfig,
    disk_num: u32,
    device_path: &str,
    cancel_flag: Arc<AtomicBool>,
    on_progress: ProgressCallback,
) -> AppResult<()> {
    let iso_meta = fs::metadata(&config.iso_path)?;
    let total_bytes = iso_meta.len();

    on_progress(FlashProgressEvent {
        stage: "Nettoyage de la table de partitions…".to_string(),
        percent: 2.0,
        speed_mbps: 0.0,
        bytes_processed: 0,
        total_bytes,
        log: Some(format!(
            "Libération des volumes et nettoyage du disque physique {disk_num} ({device_path})…"
        )),
        completed: false,
        error: None,
    });

    run_powershell(&format!(
        r#"
$ErrorActionPreference = 'Stop'
Set-Disk -Number {disk_num} -IsOffline $false -ErrorAction SilentlyContinue
Set-Disk -Number {disk_num} -IsReadOnly $false -ErrorAction SilentlyContinue
Clear-Disk -Number {disk_num} -RemoveData -RemoveOEM -Confirm:$false -ErrorAction SilentlyContinue
"#
    ))?;

    let mut src = File::open(&config.iso_path)?;
    let mut dst = OpenOptions::new()
        .read(true)
        .write(true)
        .open(device_path)?;

    let mut buf = vec![0u8; 4 * 1024 * 1024];
    let mut written: u64 = 0;
    let started = Instant::now();
    let mut last_emit = Instant::now();

    loop {
        if cancel_flag.load(Ordering::SeqCst) {
            return Err(AppError::Cancelled);
        }

        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }

        // L'écriture brute sur \\.\PhysicalDriveN exige un alignement sur les secteurs (512 octets).
        let aligned_len = if n % 512 == 0 {
            n
        } else {
            let rem = 512 - (n % 512);
            buf[n..n + rem].fill(0);
            n + rem
        };

        dst.write_all(&buf[..aligned_len])?;
        written += n as u64;

        if last_emit.elapsed() >= Duration::from_millis(200) || written >= total_bytes {
            let elapsed = started.elapsed().as_secs_f64().max(0.001);
            let speed_mbps = (written as f64 / (1024.0 * 1024.0)) / elapsed;
            let pct = 5.0 + (written as f64 / total_bytes.max(1) as f64) * 90.0;
            on_progress(FlashProgressEvent {
                stage: "Écriture directe sur la clé USB…".to_string(),
                percent: pct.clamp(5.0, 95.0),
                speed_mbps,
                bytes_processed: written,
                total_bytes,
                log: None,
                completed: false,
                error: None,
            });
            last_emit = Instant::now();
        }
    }

    on_progress(FlashProgressEvent {
        stage: "Synchronisation matérielle…".to_string(),
        percent: 98.0,
        speed_mbps: 0.0,
        bytes_processed: total_bytes,
        total_bytes,
        log: Some("Vidage des tampons disque (sync)…".to_string()),
        completed: false,
        error: None,
    });

    dst.sync_all()?;

    on_progress(FlashProgressEvent {
        stage: "Terminé".to_string(),
        percent: 100.0,
        speed_mbps: 0.0,
        bytes_processed: total_bytes,
        total_bytes,
        log: Some("Écriture DD Windows terminée avec succès.".to_string()),
        completed: true,
        error: None,
    });

    Ok(())
}

fn flash_windows_uefi(
    config: &FlashJobConfig,
    disk_num: u32,
    cancel_flag: Arc<AtomicBool>,
    on_progress: ProgressCallback,
) -> AppResult<()> {
    let label = sanitize_volume_label(&config.volume_label, "WIN_UEFI");
    let part_style = match config.partition_scheme {
        PartitionScheme::Gpt => "GPT",
        PartitionScheme::Mbr => "MBR",
    };
    let fs_name = match config.fs_type {
        FileSystemType::Fat32 => "FAT32",
        FileSystemType::Ntfs => "NTFS",
    };
    let active_flag = if config.partition_scheme == PartitionScheme::Mbr {
        "-IsActive"
    } else {
        ""
    };

    on_progress(FlashProgressEvent {
        stage: format!("Partitionnement ({part_style}) et formatage ({fs_name})…"),
        percent: 5.0,
        speed_mbps: 0.0,
        bytes_processed: 0,
        total_bytes: 0,
        log: Some(format!(
            "Initialisation du disque {disk_num} en {part_style} + formatage {fs_name} (label: {label})…"
        )),
        completed: false,
        error: None,
    });

    let escaped_label = ps_escape(&label);
    let drive_letter = run_powershell(&format!(
        r#"
$ErrorActionPreference = 'Stop'
Set-Disk -Number {disk_num} -IsOffline $false -ErrorAction SilentlyContinue
Set-Disk -Number {disk_num} -IsReadOnly $false -ErrorAction SilentlyContinue
Clear-Disk -Number {disk_num} -RemoveData -RemoveOEM -Confirm:$false -ErrorAction SilentlyContinue
Initialize-Disk -Number {disk_num} -PartitionStyle {part_style}
$part = New-Partition -DiskNumber {disk_num} -UseMaximumSize -AssignDriveLetter {active_flag}
$vol = Format-Volume -Partition $part -FileSystem {fs_name} -NewFileSystemLabel '{escaped_label}' -Confirm:$false
Write-Output "$($vol.DriveLetter)"
"#
    ))?;

    let usb_letter = drive_letter.trim().trim_end_matches(':');
    if usb_letter.is_empty() {
        return Err(AppError::CommandFailed {
            cmd: "Format-Volume".to_string(),
            details: "Aucune lettre de lecteur attribuée à la clé USB après formatage.".to_string(),
        });
    }
    let usb_root = PathBuf::from(format!("{usb_letter}:\\"));

    on_progress(FlashProgressEvent {
        stage: "Montage de l'image ISO…".to_string(),
        percent: 12.0,
        speed_mbps: 0.0,
        bytes_processed: 0,
        total_bytes: 0,
        log: Some(format!(
            "Clé USB prête sur {}. Montage de l'ISO…",
            usb_root.display()
        )),
        completed: false,
        error: None,
    });

    let mounted = MountedIsoGuard::mount(&config.iso_path)?;
    let iso_root = &mounted.drive_root;

    let mut files_to_copy: Vec<(PathBuf, PathBuf, u64)> = Vec::new();
    let mut wim_to_split: Option<(PathBuf, u64)> = None;
    let mut total_bytes: u64 = 0;

    for entry in WalkDir::new(iso_root).into_iter().filter_map(Result::ok) {
        if entry.file_type().is_file() {
            let rel = entry
                .path()
                .strip_prefix(iso_root)
                .map_err(|e| AppError::Other(anyhow::anyhow!(e)))?;
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let rel_lower = rel
                .to_string_lossy()
                .replace('\\', "/")
                .to_ascii_lowercase();

            if config.fs_type == FileSystemType::Fat32
                && rel_lower == "sources/install.wim"
                && size > FAT32_MAX_FILE_SIZE
            {
                wim_to_split = Some((entry.path().to_path_buf(), size));
                total_bytes += size;
                continue;
            }

            total_bytes += size;
            files_to_copy.push((entry.path().to_path_buf(), usb_root.join(rel), size));
        }
    }

    let mut copied_bytes: u64 = 0;
    let started = Instant::now();
    let mut last_emit = Instant::now();
    let mut buf = vec![0u8; 4 * 1024 * 1024];

    for (src_path, dst_path, _) in files_to_copy {
        if cancel_flag.load(Ordering::SeqCst) {
            return Err(AppError::Cancelled);
        }
        if let Some(parent) = dst_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut src = File::open(&src_path)?;
        let mut dst = File::create(&dst_path)?;
        loop {
            if cancel_flag.load(Ordering::SeqCst) {
                return Err(AppError::Cancelled);
            }
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            dst.write_all(&buf[..n])?;
            copied_bytes += n as u64;

            if last_emit.elapsed() >= Duration::from_millis(200) {
                let elapsed = started.elapsed().as_secs_f64().max(0.001);
                let speed_mbps = (copied_bytes as f64 / (1024.0 * 1024.0)) / elapsed;
                let pct = 15.0 + (copied_bytes as f64 / total_bytes.max(1) as f64) * 70.0;
                on_progress(FlashProgressEvent {
                    stage: "Copie des fichiers Windows…".to_string(),
                    percent: pct.clamp(15.0, 85.0),
                    speed_mbps,
                    bytes_processed: copied_bytes,
                    total_bytes,
                    log: None,
                    completed: false,
                    error: None,
                });
                last_emit = Instant::now();
            }
        }
    }

    // Découpage natif de install.wim via DISM si > 4 Gio sur FAT32
    if let Some((wim_src, wim_size)) = wim_to_split {
        if cancel_flag.load(Ordering::SeqCst) {
            return Err(AppError::Cancelled);
        }
        let swm_dst = usb_root.join("sources").join("install.swm");
        if let Some(parent) = swm_dst.parent() {
            fs::create_dir_all(parent)?;
        }

        on_progress(FlashProgressEvent {
            stage: "Découpage de install.wim en volumes .swm (DISM)…".to_string(),
            percent: 86.0,
            speed_mbps: 0.0,
            bytes_processed: copied_bytes,
            total_bytes,
            log: Some("Exécution de dism.exe /Split-Image (volumes de 3800 Mio)…".to_string()),
            completed: false,
            error: None,
        });

        let status = Command::new("dism.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args([
                "/Split-Image",
                &format!("/ImageFile:{}", wim_src.display()),
                &format!("/SWMFile:{}", swm_dst.display()),
                "/FileSize:3800",
            ])
            .output()?;

        if !status.status.success() {
            let details = String::from_utf8_lossy(&status.stderr).to_string()
                + &String::from_utf8_lossy(&status.stdout);
            return Err(AppError::CommandFailed {
                cmd: "dism.exe /Split-Image".to_string(),
                details: details.trim().to_string(),
            });
        }
        copied_bytes += wim_size;
    }

    // Injection autounattend.xml + scripts Debloat Studio
    if let Some(ref win_custom) = config.windows_custom
        && win_custom.enabled
    {
        on_progress(FlashProgressEvent {
            stage: "Injection d'autounattend.xml et des scripts Debloat…".to_string(),
            percent: 94.0,
            speed_mbps: 0.0,
            bytes_processed: copied_bytes,
            total_bytes,
            log: Some(format!(
                "Écriture de autounattend.xml ({} optimisations Debloat Studio)…",
                win_custom.enabled_features.len()
            )),
            completed: false,
            error: None,
        });
        write_unattend_and_debloat_to_usb(&usb_root, win_custom)?;
    }

    on_progress(FlashProgressEvent {
        stage: "Synchronisation du volume…".to_string(),
        percent: 98.0,
        speed_mbps: 0.0,
        bytes_processed: total_bytes,
        total_bytes,
        log: Some("Vidage du cache Windows (Write-VolumeCache)…".to_string()),
        completed: false,
        error: None,
    });

    let _ = run_powershell(&format!("Write-VolumeCache -DriveLetter '{usb_letter}'"));

    on_progress(FlashProgressEvent {
        stage: "Terminé".to_string(),
        percent: 100.0,
        speed_mbps: 0.0,
        bytes_processed: total_bytes,
        total_bytes,
        log: Some("Clé USB Windows UEFI créée avec succès.".to_string()),
        completed: true,
        error: None,
    });

    Ok(())
}
