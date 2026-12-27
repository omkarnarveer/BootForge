// BootForge Native 64-bit C# Edition — Unified Bidirectional Job Orchestrator
using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using System.Threading;

namespace BootForge
{
    internal static class Orchestrator
    {
        public static void CreateBootableUsb(
            StorageDevice target, string bootSel, string imagePath, string writeMode,
            string scheme, string targetSys, string fs, string label, int cluster,
            bool quickFmt, bool dualEfi, bool createIcon, bool regIcon,
            bool verifyDd, bool checkBad, int badPasses, int persistMb,
            bool wtg, int wimIdx, WueOptions wue,
            string osId, string customIconPath,
            Action<double, string, long, long> onProgress, Action<string> onLog, CancellationToken ct)
        {
            HardwareEngine.VerifyDiskSafe(target.Index, target.IsUsbHdd);
            if (!NativeWin32.IsAdmin()) throw new UnauthorizedAccessException("Administrator rights required. Click 'Admin' in top bar.");

            if (checkBad)
            {
                onLog("Running " + badPasses + "-pass bad-block scan...");
                int bad = HardwareEngine.ScanBadBlocks(target, badPasses, false, (p, s, d, t) => onProgress(p * 0.12, s, d, t), ct);
                if (bad > 0) throw new InvalidOperationException("USB failed bad-block check (" + bad + " errors). Aborting.");
            }

            if (bootSel == "iso" && writeMode == "DD")
            {
                string tmp = Path.Combine(Path.GetTempPath(), "bf_dd_" + Guid.NewGuid().ToString("N"));
                try
                {
                    string srcImg = HardwareEngine.DecompressIfNeeded(imagePath, tmp, onLog, ct);
                    HardwareEngine.DdWrite(srcImg, target, verifyDd, onProgress, onLog, ct);
                    onProgress(100, "DD raw write complete!", 100, 100);
                }
                finally { try { if (Directory.Exists(tmp)) Directory.Delete(tmp, true); } catch { } }
                return;
            }

            double bp = checkBad ? 12 : 0;
            onProgress(bp + 3, "Partitioning & formatting Disk " + target.Index + " (" + scheme + " / " + fs + ")...", 0, 100);
            HardwareEngine.FormatAndPartition(target.Index, scheme, fs, label, cluster, quickFmt, targetSys, dualEfi, bootSel == "iso" ? persistMb : 0, onLog, ct);

            // Re-read mounted drive letters for formatted disk
            var refreshed = HardwareEngine.ListStorageDevices(true, true).Find(x => x.Index == target.Index);
            if (refreshed == null || refreshed.DriveLetters.Count == 0)
                throw new InvalidOperationException("Formatted Disk " + target.Index + " but Windows did not mount a drive letter.");
            string mainRoot = refreshed.DriveLetters[0].TrimEnd('\\') + "\\";
            string efiRoot = refreshed.DriveLetters.Count > 1 ? refreshed.DriveLetters[1].TrimEnd('\\') + "\\" : "";
            onLog("Mounted USB at " + mainRoot + (efiRoot.Length > 0 ? " (Secondary: " + efiRoot + ")" : ""));

            string tmpWork = Path.Combine(Path.GetTempPath(), "bf_usb_" + Guid.NewGuid().ToString("N"));
            try
            {
                if (bootSel == "iso")
                {
                    string srcImg = HardwareEngine.DecompressIfNeeded(imagePath, Path.Combine(tmpWork, "unp"), onLog, ct);
                    string mounted = HardwareEngine.MountIso(srcImg);
                    string srcRoot = mounted;
                    try
                    {
                        if (string.IsNullOrEmpty(srcRoot))
                        {
                            onLog("Mount-DiskImage unavailable; extracting with bsdtar...");
                            srcRoot = Path.Combine(tmpWork, "ext");
                            Directory.CreateDirectory(srcRoot);
                            HardwareEngine.RunTool("tar.exe", string.Format("-xf \"{0}\" -C \"{1}\"", srcImg, srcRoot), onLog, ct);
                        }
                        if (wtg)
                        {
                            string wim = Path.Combine(srcRoot, "sources\\install.wim");
                            if (!File.Exists(wim)) wim = Path.Combine(srcRoot, "sources\\install.esd");
                            if (!File.Exists(wim)) throw new FileNotFoundException("sources\\install.wim or install.esd not found.");
                            onProgress(bp + 20, "Applying Windows To Go via DISM...", 0, 100);
                            int rc = HardwareEngine.RunTool("dism.exe", string.Format("/Apply-Image /ImageFile:\"{0}\" /Index:{1} /ApplyDir:\"{2}\"", wim, wimIdx, mainRoot), onLog, ct);
                            if (rc != 0) throw new InvalidOperationException("DISM /Apply-Image failed (code " + rc + ").");
                            string bTarget = efiRoot.Length > 0 ? efiRoot.TrimEnd('\\') : mainRoot.TrimEnd('\\');
                            string fw = targetSys == "UEFI" ? "UEFI" : (targetSys == "BIOS" ? "BIOS" : "ALL");
                            HardwareEngine.RunTool("bcdboot.exe", string.Format("\"{0}Windows\" /s {1} /f {2}", mainRoot, bTarget, fw), onLog, ct);
                        }
                        else
                        {
                            var skip = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
                            string splitWim = null;
                            if (fs == "FAT32")
                            {
                                foreach (string c in new string[] { "sources\\install.wim", "sources\\install.esd" })
                                {
                                    string cp = Path.Combine(srcRoot, c);
                                    if (File.Exists(cp) && new FileInfo(cp).Length >= (4L * 1024 * 1024 * 1024 - 1024))
                                    { skip.Add(c); splitWim = cp; break; }
                                }
                            }
                            HardwareEngine.FastCopyTree(srcRoot, mainRoot, skip, bp + 12, 82, onProgress, ct);
                            if (splitWim != null)
                            {
                                string sDir = Path.Combine(mainRoot, "sources"); Directory.CreateDirectory(sDir);
                                if (splitWim.EndsWith(".esd", StringComparison.OrdinalIgnoreCase))
                                {
                                    onLog("WARNING: install.esd exceeds 4 GB FAT32 limit! Converting to temporary WIM then splitting into install.swm chunks...");
                                    string tmpWim = Path.Combine(tmpWork, "install_conv.wim");
                                    int erc = HardwareEngine.RunTool("dism.exe", string.Format("/Export-Image /SourceImageFile:\"{0}\" /All /DestinationImageFile:\"{1}\" /Compress:fast", splitWim, tmpWim), onLog, ct);
                                    if (erc != 0) throw new InvalidOperationException("Cannot convert >4 GB install.esd for FAT32. Please format USB as NTFS (+ Dual UEFI:NTFS) instead.");
                                    HardwareEngine.RunTool("dism.exe", string.Format("/Split-Image /ImageFile:\"{0}\" /SWMFile:\"{1}\\install.swm\" /FileSize:3800", tmpWim, sDir), onLog, ct);
                                }
                                else
                                {
                                    onProgress(83, "Splitting >4 GB install.wim for FAT32 UEFI...", 0, 100);
                                    HardwareEngine.RunTool("dism.exe", string.Format("/Split-Image /ImageFile:\"{0}\" /SWMFile:\"{1}\\install.swm\" /FileSize:3800", splitWim, sDir), onLog, ct);
                                }
                            }
                            if (dualEfi && efiRoot.Length > 0)
                            {
                                onLog("Populating FAT32 EFI_BOOT partition at " + efiRoot + " for universal UEFI boot...");
                                if (Directory.Exists(Path.Combine(srcRoot, "efi"))) HardwareEngine.FastCopyTree(Path.Combine(srcRoot, "efi"), Path.Combine(efiRoot, "efi"), null, 85, 87, onProgress, ct);
                                if (Directory.Exists(Path.Combine(srcRoot, "boot"))) HardwareEngine.FastCopyTree(Path.Combine(srcRoot, "boot"), Path.Combine(efiRoot, "boot"), null, 87, 88, onProgress, ct);
                                if (File.Exists(Path.Combine(srcRoot, "bootmgr.efi"))) File.Copy(Path.Combine(srcRoot, "bootmgr.efi"), Path.Combine(efiRoot, "bootmgr.efi"), true);
                                // Copy boot.wim onto FAT32 EFI_BOOT when it fits (< 900 MB) so strict FAT32-only UEFI boots straight into Setup!
                                string srcBootWim = Path.Combine(srcRoot, "sources\\boot.wim");
                                if (File.Exists(srcBootWim) && new FileInfo(srcBootWim).Length < 900L * 1024 * 1024)
                                {
                                    Directory.CreateDirectory(Path.Combine(efiRoot, "sources"));
                                    File.Copy(srcBootWim, Path.Combine(efiRoot, "sources\\boot.wim"), true);
                                    onLog("Copied boot.wim to FAT32 EFI_BOOT partition (strict UEFI firmware compatible).");
                                }
                            }
                        }
                        if (wue != null && wue.AnyEnabled)
                        {
                            string existingUnattend = Path.Combine(mainRoot, "autounattend.xml");
                            if (File.Exists(existingUnattend) && !wue.ReplaceExistingUnattend)
                            {
                                onLog("Preserved ISO's existing autounattend.xml (check 'Replace existing' in Windows User Experience to override).");
                            }
                            else
                            {
                                if (File.Exists(existingUnattend))
                                {
                                    try { File.Copy(existingUnattend, Path.Combine(mainRoot, "autounattend.iso.bak"), true); } catch { }
                                }
                                string xml = HardwareEngine.GenerateAutounattendXml(wue);
                                File.WriteAllText(existingUnattend, xml, Encoding.UTF8);
                                string pDir = Path.Combine(mainRoot, "sources\\$OEM$\\$$\\Panther");
                                try { Directory.CreateDirectory(pDir); File.WriteAllText(Path.Combine(pDir, "unattend.xml"), xml, Encoding.UTF8); } catch { }
                                onLog("Applied Windows User Experience autounattend.xml.");
                            }
                        }
                        if (persistMb >= 64)
                        {
                            string pTarget = efiRoot.Length > 0 && !dualEfi ? efiRoot : mainRoot;
                            int actualMb = (!dualEfi && efiRoot.Length == 0 && fs == "FAT32") ? Math.Min(persistMb, 3900) : persistMb;
                            string pName = (osId == "debian" || osId == "kali") ? "persistence" : "casper-rw";
                            onProgress(91, "Creating " + actualMb + " MB ext2 persistence (" + pName + ")...", 0, 100);
                            HardwareEngine.CreateExt2Image(Path.Combine(pTarget, pName), actualMb, pName, true, ct);
                        }
                    }
                    finally { if (!string.IsNullOrEmpty(mounted)) HardwareEngine.DismountIso(srcImg); }
                }
                else if (bootSel == "freedos")
                {
                    File.WriteAllText(Path.Combine(mainRoot, "AUTOEXEC.BAT"), "@echo off\r\necho BootForge FreeDOS Ready\r\n", Encoding.ASCII);
                    File.WriteAllText(Path.Combine(mainRoot, "CONFIG.SYS"), "DOS=HIGH,UMB\r\nFILES=40\r\n", Encoding.ASCII);
                }

                if (scheme == "MBR" && targetSys != "UEFI")
                {
                    onProgress(95, "Installing BIOS MBR bootsector...", 0, 100);
                    HardwareEngine.RunTool("bootsect.exe", "/nt60 " + mainRoot.TrimEnd('\\') + " /force /mbr", onLog, ct);
                }

                if (createIcon)
                {
                    onProgress(97, "Applying official OS icon & autorun.inf...", 0, 100);
                    IconEngine.ApplyIconToDirectory(mainRoot, osId, label, customIconPath, true);
                    onLog("Wrote bootforge_os.ico & autorun.inf to " + mainRoot);
                    if (regIcon) { string rm; IconEngine.ApplyRegistryDriveIcon(mainRoot, Path.Combine(mainRoot, "bootforge_os.ico"), label, out rm); onLog(rm); }
                }
                NativeWin32.SetVolumeLabelW(mainRoot, NativeWin32.SanitizeLabel(label, fs));
                onProgress(100, "Bootable USB ready at " + mainRoot + "!", 100, 100);
            }
            finally { try { if (Directory.Exists(tmpWork)) Directory.Delete(tmpWork, true); } catch { } }
        }

        public static long FolderToBootableIso(string srcFolder, string outIso, string label, string fsMode, string bootBios, string bootUefi, bool injectIcon, string osId, string customIconPath, Action<double, string, long, long> onProgress, Action<string> onLog, CancellationToken ct)
        {
            var finfo = IsoInspector.InspectFolder(srcFolder);
            string effBios = File.Exists(bootBios) ? bootBios : finfo.DetectedBiosBootFile;
            string effUefi = File.Exists(bootUefi) ? bootUefi : finfo.DetectedUefiBootFile;
            string tmp = Path.Combine(Path.GetTempPath(), "bf_iso_" + Guid.NewGuid().ToString("N"));
            try
            {
                string stage = srcFolder;
                if (injectIcon)
                {
                    if (onLog != null) onLog("Staging folder into temp directory to inject official OS icon safely...");
                    stage = Path.Combine(tmp, "stage");
                    HardwareEngine.FastCopyTree(srcFolder, stage, null, 2, 32, onProgress, ct);
                    if (!string.IsNullOrEmpty(effBios) && effBios.StartsWith(srcFolder, StringComparison.OrdinalIgnoreCase))
                        effBios = Path.Combine(stage, effBios.Substring(srcFolder.Length).TrimStart('\\'));
                    if (!string.IsNullOrEmpty(effUefi) && effUefi.StartsWith(srcFolder, StringComparison.OrdinalIgnoreCase))
                        effUefi = Path.Combine(stage, effUefi.Substring(srcFolder.Length).TrimStart('\\'));
                    IconEngine.ApplyIconToDirectory(stage, osId, label, customIconPath, false);
                }
                long bytes = OpticalEngine.CreateIso(stage, outIso, label, fsMode, effBios, effUefi, onProgress, onLog);
                if (onProgress != null) onProgress(100, "Bootable ISO created (" + NativeWin32.FormatBytes(bytes) + ")!", bytes, bytes);
                return bytes;
            }
            finally { try { if (Directory.Exists(tmp)) Directory.Delete(tmp, true); } catch { } }
        }
    }
}
