// BootForge Native 64-bit C# Edition — Core Data Models & OS Catalog
using System;
using System.Collections.Generic;
using System.Windows.Media;

namespace BootForge
{
    public sealed class OsIconEntry
    {
        public string Id { get; set; }
        public string Name { get; set; }
        public string Family { get; set; }
        public string DefaultLabel { get; set; }
        public string DownloadUrl { get; set; }
        public ImageSource Preview { get; set; }

        public override string ToString() { return string.Format("{0} ({1})", Name, Family); }
    }

    public sealed class StorageDevice
    {
        public int Index { get; set; }
        public string DeviceId { get; set; }
        public string Model { get; set; }
        public string InterfaceType { get; set; }
        public string MediaType { get; set; }
        public string MediaKind { get; set; }
        public string Serial { get; set; }
        public long Size { get; set; }
        public List<string> DriveLetters { get; set; }
        public string PrimaryLetter { get; set; }
        public string Label { get; set; }
        public string FileSystem { get; set; }
        public bool IsRemovable { get; set; }
        public bool IsUsbHdd { get; set; }
        public bool IsSystem { get; set; }
        // SMART Health
        public string HealthStatus { get; set; }
        public int? Temperature { get; set; }
        public int? Wear { get; set; }
        public long? PowerOnHours { get; set; }

        public StorageDevice() { DriveLetters = new List<string>(); }

        public string DisplayName
        {
            get
            {
                string lt = DriveLetters.Count > 0 ? string.Join(", ", DriveLetters.ToArray()) : "Unmounted";
                return string.Format("Disk {0}: {1} [{2}] ({3}{4})",
                    Index, Model, lt, NativeWin32.FormatBytes(Size), IsUsbHdd ? " • USB HDD" : "");
            }
        }

        public string DoctorDisplayName
        {
            get
            {
                string lt = DriveLetters.Count > 0 ? string.Join(", ", DriveLetters.ToArray()) : "Unmounted";
                return string.Format("Disk {0}: {1} [{2}] ({3} • {4})",
                    Index, Model, lt, NativeWin32.FormatBytes(Size), string.IsNullOrEmpty(MediaKind) ? InterfaceType : MediaKind);
            }
        }

        public override string ToString() { return DisplayName; }
    }

    public sealed class OpticalDrive
    {
        public string Id { get; set; }
        public string Name { get; set; }
        public List<string> Paths { get; set; }
        public bool HasMedia { get; set; }
        public string MediaType { get; set; }
        public bool IsBlank { get; set; }
        public bool IsRewritable { get; set; }
        public long FreeBytes { get; set; }
        public long TotalBytes { get; set; }
        public List<int> SupportedSpeeds { get; set; }

        public OpticalDrive() { Paths = new List<string>(); SupportedSpeeds = new List<int>(); }

        public string PrimaryPath { get { return Paths.Count > 0 ? Paths[0].TrimEnd('\\') : ""; } }

        public override string ToString()
        {
            string p = Paths.Count > 0 ? string.Join(", ", Paths.ToArray()) : "No letter";
            return string.Format("{0} [{1}] — {2}", Name, p, MediaType);
        }
    }

    public sealed class ExtractedIconResult
    {
        public bool Found { get; set; }
        public string IcoPath { get; set; }
        public string SourceLabel { get; set; }
        public string OriginFile { get; set; }
        public ImageSource Preview { get; set; }
    }

    public sealed class ImageInfo
    {
        public string Path { get; set; }
        public string Name { get; set; }
        public long Size { get; set; }
        public bool IsCompressed { get; set; }
        public bool IsIso9660 { get; set; }
        public bool IsDmg { get; set; }
        public bool HasMbr { get; set; }
        public bool HasGpt { get; set; }
        public bool IsHybrid { get; set; }
        public bool HasElTorito { get; set; }
        public bool BootBios { get; set; }
        public bool BootUefi { get; set; }
        public bool IsBootable { get; set; }
        public bool HasLargeWim { get; set; }
        public bool HasAutorunInf { get; set; }
        public string VolumeId { get; set; }
        public string OsId { get; set; }
        public string OsName { get; set; }
        public string RecommendedLabel { get; set; }
        public string RecommendedScheme { get; set; }
        public string RecommendedTarget { get; set; }
        public string RecommendedFs { get; set; }
        public string RecommendedWriteMode { get; set; }
        public bool SupportsWue { get; set; }
        public bool SupportsPersistence { get; set; }
        public ExtractedIconResult EmbeddedIcon { get; set; }
        public List<string> Warnings { get; set; }
        public string DetectedBiosBootFile { get; set; }
        public string DetectedUefiBootFile { get; set; }

        public ImageInfo() { Warnings = new List<string>(); EmbeddedIcon = new ExtractedIconResult(); }
    }

    public sealed class PartitionEntryInfo
    {
        public int Index { get; set; }
        public string Scheme { get; set; }
        public bool Active { get; set; }
        public string Name { get; set; }
        public string TypeLabel { get; set; }
        public string TypeGuid { get; set; }
        public ulong StartLba { get; set; }
        public ulong EndLba { get; set; }
        public long SizeBytes { get; set; }
        public bool Aligned4K { get; set; }
        public string SizeText { get { return NativeWin32.FormatBytes(SizeBytes); } }
        public string RangeText { get { return string.Format("{0} – {1}", StartLba, EndLba); } }
        public string AlignText { get { return Aligned4K ? "✓ 4K" : "Misaligned"; } }
    }

    public sealed class PartitionIssue
    {
        public string Severity { get; set; } // ok | warn | error
        public string Code { get; set; }
        public string Message { get; set; }
    }

    public sealed class PartitionReport
    {
        public string Scheme { get; set; }
        public long TotalBytes { get; set; }
        public int SectorSize { get; set; }
        public long TotalLbas { get; set; }
        public bool MbrSigOk { get; set; }
        public string MbrDiskSig { get; set; }
        public bool HasProtectiveMbr { get; set; }
        public bool PrimaryGptPresent { get; set; }
        public bool PrimaryGptHdrOk { get; set; }
        public bool PrimaryGptEntOk { get; set; }
        public string DiskGuid { get; set; }
        public bool BackupGptPresent { get; set; }
        public bool BackupGptHdrOk { get; set; }
        public bool BackupGptEntOk { get; set; }
        public List<PartitionEntryInfo> Partitions { get; set; }
        public List<PartitionIssue> Issues { get; set; }
        public List<string> RepairActions { get; set; }

        public PartitionReport()
        {
            Partitions = new List<PartitionEntryInfo>();
            Issues = new List<PartitionIssue>();
            RepairActions = new List<string>();
        }
    }

    public sealed class LostPartitionHit
    {
        public long Offset { get; set; }
        public long Lba { get; set; }
        public string FileSystem { get; set; }
        public long EstimatedBytes { get; set; }
        public string Label { get; set; }
    }

    public sealed class WueOptions
    {
        public bool BypassHw = true;
        public bool BypassNro = false;
        public bool CreateLocal = false;
        public string LocalUsername = Environment.UserName;
        public bool MatchRegional = false;
        public bool DisableTelemetry = false;
        public bool DisableBitLocker = false;
        public bool SkipEula = false;
        public bool ReplaceExistingUnattend = false;
        public bool AnyEnabled
        {
            get { return BypassHw || BypassNro || CreateLocal || MatchRegional || DisableTelemetry || DisableBitLocker || SkipEula; }
        }
    }

    public sealed class ProgressInfo
    {
        public double Percent;
        public string Stage;
        public string SpeedText;
        public string ElapsedText;
        public string EtaText;
        public long DoneBytes;
        public long TotalBytes;
    }

    public static class OsCatalog
    {
        public static readonly OsIconEntry[] All = new OsIconEntry[]
        {
            new OsIconEntry { Id="windows11", Name="Windows 11", Family="Windows", DefaultLabel="WIN11_BOOT", DownloadUrl="https://www.microsoft.com/software-download/windows11" },
            new OsIconEntry { Id="windows10", Name="Windows 10", Family="Windows", DefaultLabel="WIN10_BOOT", DownloadUrl="https://www.microsoft.com/software-download/windows10" },
            new OsIconEntry { Id="windows8", Name="Windows 8 / 8.1", Family="Windows", DefaultLabel="WIN81_BOOT", DownloadUrl="https://www.microsoft.com/software-download/" },
            new OsIconEntry { Id="windows7", Name="Windows 7", Family="Windows", DefaultLabel="WIN7_BOOT", DownloadUrl="https://www.microsoft.com/software-download/" },
            new OsIconEntry { Id="windows_server", Name="Windows Server", Family="Windows", DefaultLabel="WIN_SERVER", DownloadUrl="https://www.microsoft.com/evalcenter/" },
            new OsIconEntry { Id="windows_pe", Name="Windows PE / Recovery", Family="Windows", DefaultLabel="WINPE_REC", DownloadUrl="https://learn.microsoft.com/windows-hardware/manufacture/desktop/winpe-intro" },
            new OsIconEntry { Id="ubuntu", Name="Ubuntu Linux", Family="Linux", DefaultLabel="UBUNTU", DownloadUrl="https://ubuntu.com/download/desktop" },
            new OsIconEntry { Id="fedora", Name="Fedora Linux", Family="Linux", DefaultLabel="FEDORA", DownloadUrl="https://fedoraproject.org/workstation/download" },
            new OsIconEntry { Id="debian", Name="Debian GNU/Linux", Family="Linux", DefaultLabel="DEBIAN", DownloadUrl="https://www.debian.org/distrib/" },
            new OsIconEntry { Id="linuxmint", Name="Linux Mint", Family="Linux", DefaultLabel="LINUX_MINT", DownloadUrl="https://linuxmint.com/download.php" },
            new OsIconEntry { Id="arch", Name="Arch Linux", Family="Linux", DefaultLabel="ARCH_LINUX", DownloadUrl="https://archlinux.org/download/" },
            new OsIconEntry { Id="kali", Name="Kali Linux", Family="Linux", DefaultLabel="KALI_LINUX", DownloadUrl="https://www.kali.org/get-kali/" },
            new OsIconEntry { Id="manjaro", Name="Manjaro Linux", Family="Linux", DefaultLabel="MANJARO", DownloadUrl="https://manjaro.org/download/" },
            new OsIconEntry { Id="opensuse", Name="openSUSE", Family="Linux", DefaultLabel="OPENSUSE", DownloadUrl="https://get.opensuse.org/" },
            new OsIconEntry { Id="popos", Name="Pop!_OS", Family="Linux", DefaultLabel="POP_OS", DownloadUrl="https://pop.system76.com/" },
            new OsIconEntry { Id="rocky", Name="Rocky / CentOS / RHEL", Family="Linux", DefaultLabel="ROCKY_LINUX", DownloadUrl="https://rockylinux.org/download" },
            new OsIconEntry { Id="linux", Name="Linux (Generic)", Family="Linux", DefaultLabel="LINUX_LIVE", DownloadUrl="https://www.kernel.org/" },
            new OsIconEntry { Id="macos", Name="macOS", Family="macOS", DefaultLabel="MACOS_INST", DownloadUrl="https://support.apple.com/102662" },
            new OsIconEntry { Id="macos_sequoia", Name="macOS Recovery", Family="macOS", DefaultLabel="MAC_RECOV", DownloadUrl="https://support.apple.com/102662" },
            new OsIconEntry { Id="chromeos", Name="ChromeOS Flex", Family="Other", DefaultLabel="CHROMEOS", DownloadUrl="https://chromeenterprise.google/os/chromeosflex/" },
            new OsIconEntry { Id="freebsd", Name="FreeBSD / pfSense", Family="Other", DefaultLabel="FREEBSD", DownloadUrl="https://www.freebsd.org/where/" },
            new OsIconEntry { Id="proxmox", Name="Proxmox VE", Family="Other", DefaultLabel="PROXMOX_VE", DownloadUrl="https://www.proxmox.com/en/downloads" },
            new OsIconEntry { Id="freedos", Name="FreeDOS / MS-DOS", Family="Utility", DefaultLabel="FREEDOS", DownloadUrl="https://www.freedos.org/download/" },
            new OsIconEntry { Id="rescue", Name="Rescue / GParted", Family="Utility", DefaultLabel="RESCUE_DISK", DownloadUrl="https://gparted.org/download.php" },
            new OsIconEntry { Id="android", Name="Android-x86", Family="Other", DefaultLabel="ANDROID_X86", DownloadUrl="https://www.android-x86.org/" },
            new OsIconEntry { Id="steamos", Name="SteamOS", Family="Other", DefaultLabel="STEAMOS", DownloadUrl="https://store.steampowered.com/steamos" },
            new OsIconEntry { Id="bootforge", Name="BootForge Default", Family="Utility", DefaultLabel="BOOTFORGE", DownloadUrl="" }
        };
    }
}
