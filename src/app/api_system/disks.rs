//! Batocera's `ApiSystem` for the disks: backup (`batocera-sync`),
//! installation on a new disk (`batocera-install`), ejecting an extra disk
//! (`batocera-storage-manager`) and formatting (`batocera-format`).

use super::{execute_enumeration_script, execute_logged_script, execute_script, shell_quote};

/// `getAvailableBackupDevices()`: `batocera-sync list` (`INTERNAL`, `DEV
/// <uuid> <label> - <size>`).
pub fn get_available_backup_devices() -> Vec<String> {
    execute_enumeration_script("batocera-sync list")
}

/// `backupSystem(ui, device)`: `batocera-sync sync <device>`, its lines to
/// `func` (the busy text) and to `batocera-sync.log`.
pub fn backup_system(device: &str, func: &dyn Fn(&str)) -> (String, i32) {
    log::debug!("ApiSystem::backupSystem");
    execute_logged_script(
        &format!("batocera-sync sync {}", shell_quote(device)),
        "batocera-sync.log",
        false,
        func,
    )
}

/// `getAvailableInstallDevices()`: `batocera-install listDisks` (`<disk>
/// <model> (<size>)`).
pub fn get_available_install_devices() -> Vec<String> {
    execute_enumeration_script("batocera-install listDisks")
}

/// `getAvailableInstallArchitectures()`: `batocera-install listArchs`.
pub fn get_available_install_architectures() -> Vec<String> {
    execute_enumeration_script("batocera-install listArchs")
}

/// `getRunningBoard()`: Batocera's board name.
pub fn get_running_board() -> String {
    execute_enumeration_script("cat /boot/boot/batocera.board")
        .into_iter()
        .next()
        .unwrap_or_default()
}

/// `installSystem(ui, device, architecture)`: `batocera-install install
/// <disk> <arch>`, its lines to `func` and to `batocera-install.log`.
pub fn install_system(device: &str, architecture: &str, func: &dyn Fn(&str)) -> (String, i32) {
    log::debug!("ApiSystem::installSystem");
    execute_logged_script(
        &format!(
            "batocera-install install {} {}",
            shell_quote(device),
            shell_quote(architecture)
        ),
        "batocera-install.log",
        true,
        func,
    )
}

/// `getEjectableDrives()`: `batocera-storage-manager list_ejectable`
/// (`<name>:<mount point>`).
pub fn get_ejectable_drives() -> Vec<String> {
    execute_enumeration_script("batocera-storage-manager list_ejectable")
}

/// `ejectDrive(mountPath)`.
pub fn eject_drive(mount_path: &str) -> bool {
    execute_script(&format!(
        "batocera-storage-manager eject {}",
        shell_quote(mount_path)
    ))
}

/// `getFormatDiskList()`: `batocera-format listDisks` (`<disk> <name>`).
pub fn get_format_disk_list() -> Vec<String> {
    execute_enumeration_script("batocera-format listDisks")
}

/// `formatDisk(disk, format, func)`: `batocera-format format <disk>
/// <fstype>`, its lines to `func`; the exit code (69: a reboot is needed).
pub fn format_disk(disk: &str, format: &str, func: &dyn Fn(&str)) -> i32 {
    super::execute_script_with(
        &format!(
            "batocera-format format {} {}",
            shell_quote(disk),
            shell_quote(format)
        ),
        Some(func),
    )
    .1
}
