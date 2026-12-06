#![cfg(target_os = "windows")]

use crate::drive::{DrivePartition, RemovableDrive, format_size};
use crate::error::{AppError, AppResult};
use serde::Deserialize;
use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PsPartition {
    partition_number: Option<u32>,
    drive_letter: Option<String>,
    size: Option<u64>,
    file_system: Option<String>,
    file_system_label: Option<String>,
    is_system: Option<bool>,
    is_boot: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PsDisk {
    number: u32,
    friendly_name: Option<String>,
    manufacturer: Option<String>,
    size: Option<u64>,
    bus_type: Option<String>,
    is_read_only: Option<bool>,
    is_system: Option<bool>,
    is_boot: Option<bool>,
    is_offline: Option<bool>,
    #[serde(default)]
    partitions: Vec<PsPartition>,
}

fn run_powershell(script: &str) -> AppResult<String> {
    let output = Command::new("powershell.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(AppError::CommandFailed {
            cmd: "powershell.exe".to_string(),
            details: stderr,
        });
    }

    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub fn list_removable_drives() -> AppResult<Vec<RemovableDrive>> {
    let ps_script = r#"
$ErrorActionPreference = 'SilentlyContinue'
$disks = @(Get-Disk | Where-Object {
    ($_.BusType -eq 'USB' -or $_.BusType -eq 'SD' -or $_.BusType -eq 'MMC') -and
    (-not $_.IsSystem) -and
    (-not $_.IsBoot) -and
    (-not $_.IsOffline) -and
    ($_.Size -ge 67108864)
} | ForEach-Object {
    $d = $_
    $parts = @(Get-Partition -DiskNumber $d.Number | ForEach-Object {
        $vol = $_ | Get-Volume
        [PSCustomObject]@{
            PartitionNumber = $_.PartitionNumber
            DriveLetter     = if ($_.DriveLetter) { [string]$_.DriveLetter } else { $null }
            Size            = [uint64]$_.Size
            FileSystem      = if ($vol) { $vol.FileSystem } else { $null }
            FileSystemLabel = if ($vol) { $vol.FileSystemLabel } else { $null }
            IsSystem        = [bool]$_.IsSystem
            IsBoot          = [bool]$_.IsBoot
        }
    })
    [PSCustomObject]@{
        Number       = [uint32]$d.Number
        FriendlyName = $d.FriendlyName
        Manufacturer = $d.Manufacturer
        Size         = [uint64]$d.Size
        BusType      = [string]$d.BusType
        IsReadOnly   = [bool]$d.IsReadOnly
        IsSystem     = [bool]$d.IsSystem
        IsBoot       = [bool]$d.IsBoot
        IsOffline    = [bool]$d.IsOffline
        Partitions   = $parts
    }
})
if ($disks.Count -eq 0) { '[]' } else { ConvertTo-Json -InputObject $disks -Depth 4 -Compress }
"#;

    let stdout = run_powershell(ps_script)?;
    if stdout.is_empty() || stdout == "[]" {
        return Ok(Vec::new());
    }

    let parsed: Vec<PsDisk> = if stdout.starts_with('[') {
        serde_json::from_str(&stdout)?
    } else {
        vec![serde_json::from_str(&stdout)?]
    };

    let mut drives = Vec::new();
    for disk in parsed {
        if disk.is_system.unwrap_or(false)
            || disk.is_boot.unwrap_or(false)
            || disk.is_offline.unwrap_or(false)
        {
            continue;
        }

        // Sécurité supplémentaire : exclure tout disque contenant le volume système C: ou une partition système/boot.
        let has_critical_part = disk.partitions.iter().any(|p| {
            p.is_system.unwrap_or(false)
                || p.is_boot.unwrap_or(false)
                || p.drive_letter
                    .as_deref()
                    .map(|l| l.eq_ignore_ascii_case("C"))
                    .unwrap_or(false)
        });
        if has_critical_part {
            continue;
        }

        let size_bytes = disk.size.unwrap_or(0);
        if size_bytes < 64 * 1024 * 1024 {
            continue;
        }

        let vendor = disk
            .manufacturer
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("USB")
            .to_string();
        let model = disk
            .friendly_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Périphérique USB")
            .to_string();
        let transport = disk
            .bus_type
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("USB")
            .to_uppercase();

        let mut mountpoints = Vec::new();
        let mut partitions = Vec::new();
        let mut first_fstype = None;
        let mut first_label = None;

        for p in &disk.partitions {
            let p_num = p.partition_number.unwrap_or(0);
            let p_size = p.size.unwrap_or(0);
            let mp = p
                .drive_letter
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|l| format!("{l}:\\"));
            if let Some(ref m) = mp {
                mountpoints.push(m.clone());
            }
            if first_fstype.is_none() {
                first_fstype = p.file_system.clone();
            }
            if first_label.is_none() {
                first_label = p.file_system_label.clone();
            }
            partitions.push(DrivePartition {
                name: format!("Partition {p_num}"),
                path: mp
                    .clone()
                    .unwrap_or_else(|| format!("Disk{}Part{}", disk.number, p_num)),
                size_bytes: p_size,
                size_formatted: format_size(p_size),
                fstype: p.file_system.clone(),
                label: p.file_system_label.clone(),
                mountpoint: mp,
            });
        }

        let mountpoint_display = if mountpoints.is_empty() {
            "Non monté".to_string()
        } else {
            mountpoints.join(", ")
        };

        drives.push(RemovableDrive {
            name: format!("PhysicalDrive{}", disk.number),
            path: format!(r"\\.\PhysicalDrive{}", disk.number),
            model,
            vendor,
            size_bytes,
            size_formatted: format_size(size_bytes),
            transport,
            removable: true,
            hotplug: true,
            read_only: disk.is_read_only.unwrap_or(false),
            mountpoints,
            mountpoint_display,
            fstype: first_fstype,
            label: first_label,
            partitions,
        });
    }

    Ok(drives)
}

pub fn validate_target_device(device_path: &str) -> AppResult<RemovableDrive> {
    let trimmed = device_path.trim();
    if !trimmed.starts_with(r"\\.\PhysicalDrive") || trimmed.contains(' ') {
        return Err(AppError::UnsafeDevice(format!(
            "Chemin de périphérique Windows invalide : '{trimmed}'"
        )));
    }

    let drives = list_removable_drives()?;
    let matched = drives
        .into_iter()
        .find(|d| d.path.eq_ignore_ascii_case(trimmed))
        .ok_or_else(|| {
            AppError::UnsafeDevice(format!(
                "Refus de sécurité : '{trimmed}' n'est pas un périphérique USB amovible autorisé."
            ))
        })?;

    if matched.read_only {
        return Err(AppError::UnsafeDevice(format!(
            "Le périphérique '{}' ({}) est verrouillé en lecture seule.",
            matched.path, matched.model
        )));
    }

    Ok(matched)
}

pub fn disk_number_from_path(device_path: &str) -> AppResult<u32> {
    device_path
        .trim()
        .strip_prefix(r"\\.\PhysicalDrive")
        .and_then(|s| s.parse::<u32>().ok())
        .ok_or_else(|| {
            AppError::UnsafeDevice(format!(
                "Impossible d'extraire le numéro de disque depuis '{device_path}'"
            ))
        })
}
