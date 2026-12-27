// models.rs — Core strongly-typed data structures & 27-OS catalog (mirrors embedded PE resources 201..227)
#![allow(dead_code)]

#[derive(Clone, Debug)]
pub struct OsEntry {
    pub res_id: u16,
    pub id: &'static str,
    pub name: &'static str,
    pub family: &'static str,
    pub default_label: &'static str,
    pub download_url: &'static str,
}

pub const OS_CATALOG: &[OsEntry] = &[
    OsEntry { res_id: 201, id: "windows11", name: "Windows 11", family: "Windows", default_label: "WIN11_BOOT", download_url: "https://www.microsoft.com/software-download/windows11" },
    OsEntry { res_id: 202, id: "windows10", name: "Windows 10", family: "Windows", default_label: "WIN10_BOOT", download_url: "https://www.microsoft.com/software-download/windows10" },
    OsEntry { res_id: 203, id: "windows8", name: "Windows 8 / 8.1", family: "Windows", default_label: "WIN81_BOOT", download_url: "https://www.microsoft.com/software-download/" },
    OsEntry { res_id: 204, id: "windows7", name: "Windows 7", family: "Windows", default_label: "WIN7_BOOT", download_url: "https://www.microsoft.com/software-download/" },
    OsEntry { res_id: 205, id: "windows_server", name: "Windows Server", family: "Windows", default_label: "WIN_SERVER", download_url: "https://www.microsoft.com/evalcenter/" },
    OsEntry { res_id: 206, id: "windows_pe", name: "Windows PE / Recovery", family: "Windows", default_label: "WINPE_REC", download_url: "https://learn.microsoft.com/windows-hardware/manufacture/desktop/winpe-intro" },
    OsEntry { res_id: 207, id: "ubuntu", name: "Ubuntu Linux", family: "Linux", default_label: "UBUNTU", download_url: "https://ubuntu.com/download/desktop" },
    OsEntry { res_id: 208, id: "fedora", name: "Fedora Linux", family: "Linux", default_label: "FEDORA", download_url: "https://fedoraproject.org/workstation/download" },
    OsEntry { res_id: 209, id: "debian", name: "Debian GNU/Linux", family: "Linux", default_label: "DEBIAN", download_url: "https://www.debian.org/distrib/" },
    OsEntry { res_id: 210, id: "linuxmint", name: "Linux Mint", family: "Linux", default_label: "LINUX_MINT", download_url: "https://linuxmint.com/download.php" },
    OsEntry { res_id: 211, id: "arch", name: "Arch Linux", family: "Linux", default_label: "ARCH_LINUX", download_url: "https://archlinux.org/download/" },
    OsEntry { res_id: 212, id: "kali", name: "Kali Linux", family: "Linux", default_label: "KALI_LINUX", download_url: "https://www.kali.org/get-kali/" },
    OsEntry { res_id: 213, id: "manjaro", name: "Manjaro Linux", family: "Linux", default_label: "MANJARO", download_url: "https://manjaro.org/download/" },
    OsEntry { res_id: 214, id: "opensuse", name: "openSUSE", family: "Linux", default_label: "OPENSUSE", download_url: "https://get.opensuse.org/" },
    OsEntry { res_id: 215, id: "popos", name: "Pop!_OS", family: "Linux", default_label: "POP_OS", download_url: "https://pop.system76.com/" },
    OsEntry { res_id: 216, id: "rocky", name: "Rocky / Enterprise Linux", family: "Linux", default_label: "ROCKY_LINUX", download_url: "https://rockylinux.org/download" },
    OsEntry { res_id: 217, id: "linux", name: "Linux (Generic)", family: "Linux", default_label: "LINUX_LIVE", download_url: "https://www.kernel.org/" },
    OsEntry { res_id: 218, id: "macos", name: "macOS", family: "macOS", default_label: "MACOS_INST", download_url: "https://support.apple.com/102662" },
    OsEntry { res_id: 219, id: "macos_sequoia", name: "macOS Recovery", family: "macOS", default_label: "MAC_RECOV", download_url: "https://support.apple.com/102662" },
    OsEntry { res_id: 220, id: "chromeos", name: "ChromeOS Flex", family: "Other", default_label: "CHROMEOS", download_url: "https://chromeenterprise.google/os/chromeosflex/" },
    OsEntry { res_id: 221, id: "freebsd", name: "FreeBSD / pfSense", family: "Other", default_label: "FREEBSD", download_url: "https://www.freebsd.org/where/" },
    OsEntry { res_id: 222, id: "proxmox", name: "Proxmox VE", family: "Other", default_label: "PROXMOX_VE", download_url: "https://www.proxmox.com/en/downloads" },
    OsEntry { res_id: 223, id: "freedos", name: "FreeDOS / MS-DOS", family: "Utility", default_label: "FREEDOS", download_url: "https://www.freedos.org/download/" },
    OsEntry { res_id: 224, id: "rescue", name: "Rescue / GParted", family: "Utility", default_label: "RESCUE_DISK", download_url: "https://gparted.org/download.php" },
    OsEntry { res_id: 225, id: "android", name: "Android-x86", family: "Other", default_label: "ANDROID_X86", download_url: "https://www.android-x86.org/" },
    OsEntry { res_id: 226, id: "steamos", name: "SteamOS", family: "Other", default_label: "STEAMOS", download_url: "https://store.steampowered.com/steamos" },
    OsEntry { res_id: 227, id: "bootforge", name: "BootForge Default", family: "Utility", default_label: "BOOTFORGE", download_url: "" },
];

pub fn find_os(id: &str) -> &'static OsEntry {
    OS_CATALOG.iter().find(|o| o.id.eq_ignore_ascii_case(id)).unwrap_or(&OS_CATALOG[26])
}

#[derive(Clone, Debug, Default)]
pub struct StorageDevice {
    pub index: i32,
    pub model: String,
    pub interface_type: String,
    pub media_type: String,
    pub media_kind: String,
    pub size: u64,
    pub drive_letters: Vec<String>,
    pub label: String,
    pub filesystem: String,
    pub is_removable: bool,
    pub is_usb_hdd: bool,
    pub is_system: bool,
    pub health: String,
}

impl StorageDevice {
    pub fn primary_letter(&self) -> String {
        self.drive_letters.first().cloned().unwrap_or_default()
    }
    pub fn display_name(&self) -> String {
        let lt = if self.drive_letters.is_empty() { "Unmounted".to_string() } else { self.drive_letters.join(", ") };
        let lbl = if self.label.is_empty() { self.model.clone() } else { self.label.clone() };
        format!("{} ({}) [{}]{}", lbl, lt, crate::win32::format_bytes(self.size), if self.is_usb_hdd { " [USB HDD]" } else { "" })
    }
    pub fn doctor_name(&self) -> String {
        let lt = if self.drive_letters.is_empty() { "Unmounted".to_string() } else { self.drive_letters.join(", ") };
        format!("Disk {}: {} [{}] ({} • {} • {})", self.index, self.model, lt, crate::win32::format_bytes(self.size), self.media_kind, self.health)
    }
}

#[derive(Clone, Debug, Default)]
pub struct OpticalDrive {
    pub id: String,
    pub name: String,
    pub path: String,
    pub has_media: bool,
    pub media_type: i32,
    pub is_blank: bool,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Clone, Debug, Default)]
pub struct ExtractedIcon {
    pub found: bool,
    pub ico_path: String,
    pub source_label: String,
}

#[derive(Clone, Debug, Default)]
pub struct ImageInfo {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub is_compressed: bool,
    pub is_iso9660: bool,
    pub is_dmg: bool,
    pub has_mbr: bool,
    pub has_gpt: bool,
    pub has_el_torito: bool,
    pub boot_bios: bool,
    pub boot_uefi: bool,
    pub is_bootable: bool,
    pub has_large_wim_or_esd: bool,
    pub has_existing_autounattend: bool,
    pub volume_id: String,
    pub os_id: String,
    pub os_name: String,
    pub recommended_label: String,
    pub recommended_scheme: String,
    pub recommended_target: String,
    pub recommended_fs: String,
    pub recommended_write_mode: String,
    pub supports_wue: bool,
    pub supports_persistence: bool,
    pub detected_bios_boot: String,
    pub detected_uefi_boot: String,
    pub efi_sig: crate::boot_compat::EfiSigInfo,
    pub embedded_icon: ExtractedIcon,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct WueOptions {
    pub bypass_hw: bool,
    pub bypass_nro: bool,
    pub create_local: bool,
    pub local_username: String,
    pub match_regional: bool,
    pub disable_telemetry: bool,
    pub disable_bitlocker: bool,
    pub skip_eula: bool,
    pub replace_existing_unattend: bool,
}

impl WueOptions {
    pub fn default_rufus(username: String) -> Self {
        Self {
            bypass_hw: true,
            bypass_nro: false,
            create_local: false,
            local_username: username,
            match_regional: false,
            disable_telemetry: false,
            disable_bitlocker: false,
            skip_eula: false,
            replace_existing_unattend: false,
        }
    }
    pub fn any_enabled(&self) -> bool {
        self.bypass_hw || self.bypass_nro || self.create_local || self.match_regional
            || self.disable_telemetry || self.disable_bitlocker || self.skip_eula
    }
}

#[derive(Clone, Debug, Default)]
pub struct PartitionEntryInfo {
    pub index: u32,
    pub scheme: String,
    pub active: bool,
    pub name: String,
    pub type_label: String,
    pub start_lba: u64,
    pub end_lba: u64,
    pub size_bytes: u64,
    pub aligned_4k: bool,
}

#[derive(Clone, Debug, Default)]
pub struct PartitionReport {
    pub scheme: String,
    pub total_bytes: u64,
    pub sector_size: u32,
    pub total_lbas: u64,
    pub mbr_sig_ok: bool,
    pub primary_gpt_present: bool,
    pub primary_gpt_ok: bool,
    pub backup_gpt_present: bool,
    pub backup_gpt_ok: bool,
    pub partitions: Vec<PartitionEntryInfo>,
    pub issues: Vec<(String, String, String)>, // (severity, code, message)
    pub repair_actions: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct LostPartitionHit {
    pub offset: u64,
    pub lba: u64,
    pub filesystem: String,
    pub estimated_bytes: u64,
    pub label: String,
}
