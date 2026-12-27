// BootForge Native 64-bit C# Edition — ISO 9660 / Joliet / El Torito / Hybrid / DMG / OS Inspector
using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using System.Text.RegularExpressions;

namespace BootForge
{
    internal static class IsoInspector
    {
        private const int SectorSize = 2048;

        public static ImageInfo InspectFile(string path, bool extractEmbeddedIcon)
        {
            if (string.IsNullOrEmpty(path) || !File.Exists(path))
                throw new FileNotFoundException("Image file not found: " + path);

            var fi = new FileInfo(path);
            string ext = fi.Extension.ToLowerInvariant();
            bool isCompressed = ext == ".gz" || ext == ".bz2" || ext == ".xz" || ext == ".zip";

            var info = new ImageInfo
            {
                Path = fi.FullName,
                Name = fi.Name,
                Size = fi.Length,
                IsCompressed = isCompressed,
                OsId = "bootforge",
                OsName = "Custom Bootable Media",
                RecommendedLabel = "BOOTFORGE",
                RecommendedScheme = "GPT",
                RecommendedTarget = "UEFI",
                RecommendedFs = "NTFS",
                RecommendedWriteMode = "ISO"
            };

            var files = new List<string>();
            var sizes = new Dictionary<string, long>(StringComparer.OrdinalIgnoreCase);

            if (!isCompressed)
            {
                using (FileStream fs = new FileStream(fi.FullName, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                {
                    long len = fs.Length;
                    // Check MBR / GPT / Apple DMG trailer
                    if (len >= 512)
                    {
                        byte[] mbr = new byte[512];
                        fs.Seek(0, SeekOrigin.Begin);
                        fs.Read(mbr, 0, 512);
                        if (mbr[510] == 0x55 && mbr[511] == 0xAA)
                        {
                            for (int i = 0; i < 510; i++) { if (mbr[i] != 0) { info.HasMbr = true; break; } }
                        }
                    }
                    if (len >= 1024)
                    {
                        byte[] gpt = new byte[8];
                        fs.Seek(512, SeekOrigin.Begin);
                        fs.Read(gpt, 0, 8);
                        if (Encoding.ASCII.GetString(gpt) == "EFI PART") info.HasGpt = true;
                    }
                    if (len >= 512)
                    {
                        byte[] tail = new byte[4];
                        fs.Seek(len - 512, SeekOrigin.Begin);
                        fs.Read(tail, 0, 4);
                        if (Encoding.ASCII.GetString(tail) == "koly") info.IsDmg = true;
                    }

                    // Scan ISO 9660 volume descriptors
                    uint rootLba = 0, rootSize = 0;
                    for (int sec = 16; sec < 64 && (long)(sec + 1) * SectorSize <= len; sec++)
                    {
                        byte[] vd = new byte[SectorSize];
                        fs.Seek((long)sec * SectorSize, SeekOrigin.Begin);
                        if (fs.Read(vd, 0, SectorSize) < SectorSize) break;
                        string ident = Encoding.ASCII.GetString(vd, 1, 5);
                        if (ident != "CD001") break;
                        byte vtype = vd[0];
                        if (vtype == 255) break;
                        if (vtype == 1)
                        {
                            info.IsIso9660 = true;
                            info.VolumeId = Encoding.ASCII.GetString(vd, 40, 32).Trim();
                            rootLba = BitConverter.ToUInt32(vd, 156 + 2);
                            rootSize = BitConverter.ToUInt32(vd, 156 + 10);
                        }
                        else if (vtype == 0)
                        {
                            string bsys = Encoding.ASCII.GetString(vd, 7, 32).Trim('\0', ' ');
                            if (bsys.ToUpperInvariant().Contains("EL TORITO"))
                            {
                                info.HasElTorito = true;
                                uint catLba = BitConverter.ToUInt32(vd, 71);
                                ParseElTorito(fs, catLba, len, info);
                            }
                        }
                    }

                    if (info.IsIso9660 && rootLba > 0 && rootSize > 0)
                        WalkIsoDir(fs, rootLba, rootSize, "", 0, len, files, sizes);
                }

                // Real Windows 10/11 ISOs created by oscdimg/NTLite are UDF 1.02 with an empty/stub ISO9660 bridge!
                // When ISO9660 yields < 3 files, mount read-only via Windows Mount-DiskImage to inspect the real UDF tree.
                string udfMounted = null;
                try
                {
                    if (files.Count < 3 && (ext == ".iso" || info.IsIso9660))
                    {
                        udfMounted = HardwareEngine.MountIso(fi.FullName);
                        if (!string.IsNullOrEmpty(udfMounted) && Directory.Exists(udfMounted))
                        {
                            // Prefer real UDF VolumeLabel (e.g. "Tiny11 26H2 Beta 1" -> clean Rufus-style label!)
                            string uLabel = GetVolumeLabelSafe(udfMounted);
                            if (!string.IsNullOrEmpty(uLabel)) info.VolumeId = uLabel;
                            else if (string.IsNullOrEmpty(info.VolumeId)) info.VolumeId = Path.GetFileNameWithoutExtension(fi.Name);
                            files.Clear();
                            sizes.Clear();
                            foreach (string full in Directory.EnumerateFiles(udfMounted, "*", SearchOption.AllDirectories))
                            {
                                string rel = full.Substring(udfMounted.Length).TrimStart('\\', '/').Replace('\\', '/').ToLowerInvariant();
                                if (files.Count < 1500) files.Add(rel);
                                if (rel == "sources/install.wim" || rel == "sources/install.esd" || rel == "sources/boot.wim" || rel == "autorun.inf")
                                {
                                    try { sizes[rel] = new FileInfo(full).Length; } catch { }
                                }
                            }
                            if (extractEmbeddedIcon && !info.IsDmg)
                            {
                                try { info.EmbeddedIcon = IconEngine.ExtractFromFolder(udfMounted); } catch { }
                            }
                        }
                    }
                }
                catch { }
                finally
                {
                    if (!string.IsNullOrEmpty(udfMounted)) HardwareEngine.DismountIso(fi.FullName);
                }

                info.IsHybrid = info.IsIso9660 && (info.HasMbr || info.HasGpt);
                foreach (string f in files)
                {
                    if (f.StartsWith("efi/boot/") && f.EndsWith(".efi")) info.BootUefi = true;
                    if (f == "boot/etfsboot.com" || f == "isolinux/isolinux.bin" || f == "boot/isolinux/isolinux.bin") info.BootBios = true;
                    if (f == "autorun.inf") info.HasAutorunInf = true;
                }
                long wimSz;
                if (sizes.TryGetValue("sources/install.wim", out wimSz) && wimSz >= (4L * 1024 * 1024 * 1024 - 1024))
                    info.HasLargeWim = true;
                if (sizes.TryGetValue("sources/install.esd", out wimSz) && wimSz >= (4L * 1024 * 1024 * 1024 - 1024))
                    info.HasLargeWim = true;
            }
            else
            {
                info.Warnings.Add("Compressed image — BootForge will decompress automatically.");
            }

            string osId, osName, recLabel;
            DetectOs(info.VolumeId, fi.Name, files, info.IsDmg, out osId, out osName, out recLabel);
            info.OsId = osId;
            info.OsName = osName;
            info.RecommendedLabel = recLabel;
            info.IsBootable = info.HasElTorito || info.BootBios || info.BootUefi || info.HasMbr || info.HasGpt || info.IsDmg;

            if (osId.StartsWith("windows"))
            {
                info.SupportsWue = true;
                info.RecommendedScheme = "GPT";
                info.RecommendedTarget = "UEFI";
                info.RecommendedFs = "NTFS";
                info.RecommendedWriteMode = "ISO";
                if (info.HasLargeWim) info.Warnings.Add("install.wim/esd > 4 GB — use NTFS+Dual UEFI or auto WIM-split for FAT32.");
            }
            else if (osId == "ubuntu" || osId == "debian" || osId == "linuxmint" || osId == "kali" || osId == "popos")
            {
                info.SupportsPersistence = true;
                info.RecommendedScheme = (info.BootBios && !info.BootUefi) ? "MBR" : "GPT";
                info.RecommendedTarget = "BIOS_UEFI";
                info.RecommendedFs = "FAT32";
                info.RecommendedWriteMode = "ISO";
            }
            else if (osId.StartsWith("macos") || info.IsDmg || ext == ".img" || ext == ".dd" || ext == ".raw" || ext == ".dmg")
            {
                info.RecommendedScheme = "GPT";
                info.RecommendedTarget = "UEFI";
                info.RecommendedFs = "FAT32";
                info.RecommendedWriteMode = "DD";
            }
            else if (osId == "freedos")
            {
                info.RecommendedScheme = "MBR";
                info.RecommendedTarget = "BIOS";
                info.RecommendedFs = "FAT32";
                info.RecommendedWriteMode = "ISO";
            }
            else
            {
                info.RecommendedScheme = "GPT";
                info.RecommendedTarget = "BIOS_UEFI";
                info.RecommendedFs = info.Size < 4L * 1024 * 1024 * 1024 ? "FAT32" : "NTFS";
                info.RecommendedWriteMode = info.IsIso9660 ? "ISO" : "DD";
            }

            if (extractEmbeddedIcon && !isCompressed && !info.IsDmg && (info.EmbeddedIcon == null || !info.EmbeddedIcon.Found))
            {
                try { info.EmbeddedIcon = IconEngine.ExtractFromIso(fi.FullName); }
                catch { }
            }
            return info;
        }

        public static ImageInfo InspectFolder(string folderPath)
        {
            var di = new DirectoryInfo(folderPath);
            if (!di.Exists) throw new DirectoryNotFoundException("Folder not found: " + folderPath);
            var files = new List<string>();
            string bios = "", uefi = "";
            long total = 0;

            foreach (string full in Directory.EnumerateFiles(di.FullName, "*", SearchOption.AllDirectories))
            {
                try { total += new FileInfo(full).Length; } catch { }
                string rel = full.Substring(di.FullName.Length).TrimStart('\\', '/').Replace('\\', '/');
                string rl = rel.ToLowerInvariant();
                if (files.Count < 800) files.Add(rl);
                if (rl == "boot/etfsboot.com" || rl == "isolinux/isolinux.bin" || rl == "boot/isolinux/isolinux.bin") bios = full;
                if (rl == "efi/microsoft/boot/efisys.bin" || rl == "efi/microsoft/boot/efisys_noprompt.bin" || rl == "boot/grub/efi.img" || rl == "efi/boot/efiboot.img") uefi = full;
            }
            string osId, osName, recLabel;
            DetectOs(di.Name, di.Name, files, false, out osId, out osName, out recLabel);
            var info = new ImageInfo
            {
                Path = di.FullName,
                Name = di.Name,
                Size = total,
                OsId = osId,
                OsName = osName,
                RecommendedLabel = recLabel,
                DetectedBiosBootFile = bios,
                DetectedUefiBootFile = uefi,
                IsBootable = bios.Length > 0 || uefi.Length > 0
            };
            try { info.EmbeddedIcon = IconEngine.ExtractFromFolder(di.FullName); } catch { }
            return info;
        }

        private static string GetVolumeLabelSafe(string rootPath)
        {
            try { var di = new DriveInfo(rootPath); return di.IsReady ? di.VolumeLabel : ""; }
            catch { return ""; }
        }

        private static void ParseElTorito(FileStream fs, uint catLba, long len, ImageInfo info)
        {
            long off = (long)catLba * SectorSize;
            if (off + 64 > len) return;
            byte[] cat = new byte[SectorSize];
            fs.Seek(off, SeekOrigin.Begin);
            if (fs.Read(cat, 0, SectorSize) < 64) return;
            if (cat[0] != 0x01 || cat[30] != 0x55 || cat[31] != 0xAA) return;
            byte plat = cat[1];
            if (cat[32] == 0x88) { if (plat == 0xEF) info.BootUefi = true; else info.BootBios = true; }
            for (int pos = 64; pos + 32 <= cat.Length; pos += 32)
            {
                byte h = cat[pos];
                if (h == 0x90 || h == 0x91) plat = cat[pos + 1];
                else if (h == 0x88) { if (plat == 0xEF) info.BootUefi = true; else info.BootBios = true; }
                else if (h == 0x00) break;
            }
        }

        private static void WalkIsoDir(FileStream fs, uint lba, uint size, string prefix, int depth, long len, List<string> files, Dictionary<string, long> sizes)
        {
            if (depth > 4 || files.Count >= 600) return;
            long off = (long)lba * SectorSize;
            if (off >= len) return;
            int readLen = (int)Math.Min((long)Math.Min(size, 256 * 1024), len - off);
            byte[] data = new byte[readLen];
            fs.Seek(off, SeekOrigin.Begin);
            fs.Read(data, 0, readLen);
            int pos = 0;
            while (pos < data.Length && files.Count < 600)
            {
                int recLen = data[pos];
                if (recLen == 0)
                {
                    int nextSec = ((pos / SectorSize) + 1) * SectorSize;
                    if (nextSec <= pos) break;
                    pos = nextSec; continue;
                }
                if (pos + recLen > data.Length || recLen < 34) break;
                uint eLba = BitConverter.ToUInt32(data, pos + 2);
                uint eSize = BitConverter.ToUInt32(data, pos + 10);
                byte flags = data[pos + 25];
                int nLen = data[pos + 32];
                if (pos + 33 + nLen > data.Length) break;
                byte[] nb = new byte[nLen];
                Buffer.BlockCopy(data, pos + 33, nb, 0, nLen);
                pos += recLen;
                if (nLen == 1 && (nb[0] == 0 || nb[0] == 1)) continue;
                string name = Encoding.ASCII.GetString(nb).Split(';')[0].TrimEnd('.');
                string rel = (prefix.Length == 0 ? name : prefix + "/" + name).ToLowerInvariant();
                if ((flags & 0x02) != 0) WalkIsoDir(fs, eLba, eSize, rel, depth + 1, len, files, sizes);
                else { files.Add(rel); sizes[rel] = eSize; }
            }
        }

        private static void DetectOs(string volId, string filename, List<string> files, bool isDmg, out string osId, out string osName, out string recLabel)
        {
            string hay = ((volId ?? "") + " " + (filename ?? "")).ToLowerInvariant();
            var fset = new HashSet<string>(files, StringComparer.OrdinalIgnoreCase);
            string fjoin = string.Join("\n", files.ToArray());

            if (isDmg || hay.Contains("macos") || hay.Contains("osx") || hay.Contains("sequoia") || hay.Contains("sonoma") || hay.Contains("ventura") || fjoin.Contains("basesystem.dmg") || fjoin.Contains("systemversion.plist"))
            {
                if (hay.Contains("recov") || fjoin.Contains("basesystem")) { osId = "macos_sequoia"; osName = "macOS Recovery"; recLabel = "MAC_RECOV"; return; }
                osId = "macos"; osName = "macOS Installer"; recLabel = "MACOS_INST"; return;
            }
            bool isWin = fset.Contains("sources/install.wim") || fset.Contains("sources/install.esd") || fset.Contains("sources/install.swm") || fset.Contains("sources/boot.wim")
                || (fset.Contains("bootmgr") && fset.Contains("efi/microsoft/boot/efisys.bin"))
                || hay.Contains("win11") || hay.Contains("win10") || hay.Contains("windows") || hay.Contains("winpe") || hay.Contains("cccoma");
            if (isWin)
            {
                string prettyLabel = !string.IsNullOrWhiteSpace(volId) ? volId.Replace('_', ' ').Trim() : "WINDOWS 11";
                if (prettyLabel.Length > 32) prettyLabel = prettyLabel.Substring(0, 32).Trim();
                if (hay.Contains("win11") || hay.Contains("tiny11") || hay.Contains("windows11") || hay.Contains("26h2") || hay.Contains("25h2") || hay.Contains("24h2") || hay.Contains("22000") || hay.Contains("22621") || hay.Contains("22631") || hay.Contains("26100") || hay.Contains("26200"))
                { osId = "windows11"; osName = "Windows 11"; recLabel = prettyLabel.Length >= 4 ? prettyLabel : "Windows 11"; return; }
                if (hay.Contains("server") || hay.Contains("srv")) { osId = "windows_server"; osName = "Windows Server"; recLabel = prettyLabel; return; }
                if (hay.Contains("winpe") || (fset.Contains("sources/boot.wim") && !fset.Contains("sources/install.wim") && !fset.Contains("sources/install.esd")))
                { osId = "windows_pe"; osName = "Windows PE / Recovery"; recLabel = prettyLabel; return; }
                if (hay.Contains("win7") || hay.Contains("grmc")) { osId = "windows7"; osName = "Windows 7"; recLabel = prettyLabel; return; }
                if (hay.Contains("win8")) { osId = "windows8"; osName = "Windows 8 / 8.1"; recLabel = prettyLabel; return; }
                osId = "windows10"; osName = "Windows 10 / 11"; recLabel = prettyLabel; return;
            }
            if (hay.Contains("ubuntu") || fjoin.Contains("casper/vmlinuz"))
            {
                if (hay.Contains("pop")) { osId = "popos"; osName = "Pop!_OS"; recLabel = "POP_OS"; return; }
                if (hay.Contains("mint")) { osId = "linuxmint"; osName = "Linux Mint"; recLabel = "LINUX_MINT"; return; }
                osId = "ubuntu"; osName = "Ubuntu Linux"; recLabel = "UBUNTU"; return;
            }
            if (hay.Contains("linuxmint") || hay.Contains("mint")) { osId = "linuxmint"; osName = "Linux Mint"; recLabel = "LINUX_MINT"; return; }
            if (hay.Contains("pop-os") || hay.Contains("popos")) { osId = "popos"; osName = "Pop!_OS"; recLabel = "POP_OS"; return; }
            if (hay.Contains("kali")) { osId = "kali"; osName = "Kali Linux"; recLabel = "KALI_LINUX"; return; }
            if (hay.Contains("fedora") || fjoin.Contains("fedora")) { osId = "fedora"; osName = "Fedora Linux"; recLabel = "FEDORA"; return; }
            if (hay.Contains("arch") || fjoin.Contains("archiso")) { osId = "arch"; osName = "Arch Linux"; recLabel = "ARCH_LINUX"; return; }
            if (hay.Contains("manjaro")) { osId = "manjaro"; osName = "Manjaro Linux"; recLabel = "MANJARO"; return; }
            if (hay.Contains("opensuse") || hay.Contains("suse")) { osId = "opensuse"; osName = "openSUSE"; recLabel = "OPENSUSE"; return; }
            if (hay.Contains("rocky") || hay.Contains("centos") || hay.Contains("almalinux")) { osId = "rocky"; osName = "Rocky / Enterprise Linux"; recLabel = "ROCKY_LINUX"; return; }
            if (hay.Contains("debian") || fset.Contains("live/filesystem.squashfs") || fset.Contains(".disk/info")) { osId = "debian"; osName = "Debian GNU/Linux"; recLabel = "DEBIAN"; return; }
            if (hay.Contains("proxmox")) { osId = "proxmox"; osName = "Proxmox VE"; recLabel = "PROXMOX_VE"; return; }
            if (hay.Contains("chromeos")) { osId = "chromeos"; osName = "ChromeOS Flex"; recLabel = "CHROMEOS"; return; }
            if (hay.Contains("freebsd") || hay.Contains("pfsense") || hay.Contains("opnsense")) { osId = "freebsd"; osName = "FreeBSD / pfSense"; recLabel = "FREEBSD"; return; }
            if (hay.Contains("freedos") || fset.Contains("kernel.sys")) { osId = "freedos"; osName = "FreeDOS"; recLabel = "FREEDOS"; return; }
            if (hay.Contains("gparted") || hay.Contains("clonezilla") || hay.Contains("rescue") || hay.Contains("hiren")) { osId = "rescue"; osName = "Rescue / Utility Disk"; recLabel = "RESCUE_DISK"; return; }
            if (hay.Contains("android") || hay.Contains("bliss")) { osId = "android"; osName = "Android-x86"; recLabel = "ANDROID_X86"; return; }
            if (hay.Contains("steamos")) { osId = "steamos"; osName = "SteamOS"; recLabel = "STEAMOS"; return; }
            if (fjoin.Contains("isolinux") || fjoin.Contains("vmlinuz") || fjoin.Contains("squashfs")) { osId = "linux"; osName = "Linux Live OS"; recLabel = "LINUX_LIVE"; return; }

            osId = "bootforge";
            osName = "Custom Bootable Media";
            string rawLbl = !string.IsNullOrEmpty(volId) ? volId : Path.GetFileNameWithoutExtension(filename ?? "BOOTFORGE");
            rawLbl = Regex.Replace(rawLbl.ToUpperInvariant(), @"[^A-Z0-9_-]", "_").Trim('_');
            if (rawLbl.Length > 16) rawLbl = rawLbl.Substring(0, 16);
            recLabel = rawLbl.Length > 0 ? rawLbl : "BOOTFORGE";
        }
    }
}
