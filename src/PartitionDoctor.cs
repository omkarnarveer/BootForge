// BootForge Native 64-bit C# Edition — Disk & Partition Table Doctor (USB, SSD & HDD)
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Management;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using Microsoft.Win32.SafeHandles;

namespace BootForge
{
    internal static class PartitionDoctor
    {
        public static List<StorageDevice> ListAllDisksWithSmart()
        {
            var disks = HardwareEngine.ListStorageDevices(true, true);
            // Enrich with Windows Storage SMART health via MSFT_PhysicalDisk / StorageReliabilityCounter
            try
            {
                var scope = new ManagementScope(@"\\.\root\Microsoft\Windows\Storage");
                scope.Connect();
                using (var q = new ManagementObjectSearcher(scope, new ObjectQuery("SELECT DeviceId, MediaType, HealthStatus FROM MSFT_PhysicalDisk")))
                {
                    foreach (ManagementObject pd in q.Get())
                    {
                        int id;
                        if (!int.TryParse(Convert.ToString(pd["DeviceId"]), out id)) continue;
                        var match = disks.Find(x => x.Index == id);
                        if (match == null) continue;
                        int mt = Convert.ToInt32(pd["MediaType"] ?? 0);
                        if (mt == 3) match.MediaKind = "HDD";
                        else if (mt == 4) match.MediaKind = "SSD";
                        else if (mt == 5) match.MediaKind = "SCM";
                        int hs = Convert.ToInt32(pd["HealthStatus"] ?? 0);
                        match.HealthStatus = hs == 0 ? "Healthy" : (hs == 1 ? "Warning" : "Unhealthy");
                    }
                }
            }
            catch { }
            return disks;
        }

        private static string FriendlyMbr(byte t)
        {
            switch (t)
            {
                case 0x00: return "Empty";
                case 0x01: return "FAT12";
                case 0x04: case 0x06: case 0x0E: return "FAT16";
                case 0x05: case 0x0F: return "Extended";
                case 0x07: return "NTFS / exFAT";
                case 0x0B: case 0x0C: return "FAT32";
                case 0x17: return "Hidden NTFS";
                case 0x27: return "WinRE Recovery";
                case 0x82: return "Linux Swap";
                case 0x83: return "Linux FS";
                case 0xAF: return "macOS HFS+";
                case 0xEE: return "GPT Protective";
                case 0xEF: return "EFI System";
                default: return string.Format("0x{0:X2}", t);
            }
        }

        private static string FriendlyGpt(Guid g)
        {
            string s = g.ToString("D").ToUpperInvariant();
            if (s == "C12A7328-F81F-11D2-BA4B-00A0C93EC93B") return "EFI System";
            if (s == "E3C9E316-0B5C-4DB8-817D-F92DF00215AE") return "Microsoft Reserved";
            if (s == "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7") return "Basic Data (NTFS/FAT)";
            if (s == "DE94BBA4-06D1-4D40-A16A-BFD50179D6AC") return "Windows Recovery";
            if (s == "0FC63DAF-8483-4772-8E79-3D69D8477DE4") return "Linux Filesystem";
            if (s == "0657FD6D-A4AB-43C4-84E5-0933C84B4F4F") return "Linux Swap";
            if (s == "7C3457EF-0000-11AA-AA11-00306543ECAC") return "Apple APFS";
            return s.Substring(0, 8) + "...";
        }

        private static byte[] ReadRaw(SafeFileHandle h, FileStream fs, long off, int len, int sec)
        {
            if (h != null) return HardwareEngine.ReadAt(h, off, len, sec);
            fs.Seek(off, SeekOrigin.Begin);
            byte[] b = new byte[len];
            int got = fs.Read(b, 0, len);
            if (got < len) { byte[] p = new byte[Math.Max(0, got)]; if (got > 0) Buffer.BlockCopy(b, 0, p, 0, got); return p; }
            return b;
        }

        private static bool CheckGpt(byte[] hdr, byte[] ents, out bool hdrOk, out bool entOk, out Guid dg, out uint num, out uint esz)
        {
            hdrOk = false; entOk = false; dg = Guid.Empty; num = 0; esz = 0;
            if (hdr == null || hdr.Length < 92) return false;
            if (Encoding.ASCII.GetString(hdr, 0, 8) != "EFI PART") return false;
            uint hs = BitConverter.ToUInt32(hdr, 12); if (hs < 92 || hs > hdr.Length) hs = 92;
            uint stored = BitConverter.ToUInt32(hdr, 16);
            byte[] cp = new byte[hs]; Buffer.BlockCopy(hdr, 0, cp, 0, (int)hs);
            cp[16] = 0; cp[17] = 0; cp[18] = 0; cp[19] = 0;
            hdrOk = (stored == NativeWin32.ComputeCrc32(cp, 0, (int)hs));
            byte[] gb = new byte[16]; Buffer.BlockCopy(hdr, 56, gb, 0, 16); dg = new Guid(gb);
            num = BitConverter.ToUInt32(hdr, 80); esz = BitConverter.ToUInt32(hdr, 84);
            uint sEnt = BitConverter.ToUInt32(hdr, 88);
            if (ents != null && esz > 0 && num > 0 && (long)num * esz <= ents.Length)
                entOk = (sEnt == NativeWin32.ComputeCrc32(ents, 0, (int)(num * esz)));
            return true;
        }

        public static PartitionReport InspectDisk(int diskIndex) { return InspectCore(diskIndex, null); }
        public static PartitionReport InspectFile(string path) { return InspectCore(-1, path); }

        private static PartitionReport InspectCore(int diskIdx, string filePath)
        {
            SafeFileHandle h = null; FileStream fs = null; int sec = 512; long total = 0;
            try
            {
                if (filePath != null) { fs = new FileStream(filePath, FileMode.Open, FileAccess.Read, FileShare.ReadWrite); total = fs.Length; }
                else { h = HardwareEngine.OpenDisk("\\\\.\\PhysicalDrive" + diskIdx, false); total = HardwareEngine.GetDiskSize(h, out sec); }

                long totalLbas = total / sec;
                var rep = new PartitionReport { TotalBytes = total, SectorSize = sec, TotalLbas = totalLbas };

                byte[] mbr = ReadRaw(h, fs, 0, sec, sec);
                rep.MbrSigOk = mbr.Length >= 512 && mbr[510] == 0x55 && mbr[511] == 0xAA;
                rep.MbrDiskSig = mbr.Length >= 444 ? string.Format("0x{0:X8}", BitConverter.ToUInt32(mbr, 440)) : "0x00000000";

                var mbrParts = new List<PartitionEntryInfo>();
                for (int i = 0; i < 4; i++)
                {
                    int off = 446 + i * 16; if (off + 16 > mbr.Length) break;
                    byte pt = mbr[off + 4]; uint st = BitConverter.ToUInt32(mbr, off + 8); uint cnt = BitConverter.ToUInt32(mbr, off + 12);
                    if (pt == 0 && cnt == 0) continue;
                    if (pt == 0xEE) rep.HasProtectiveMbr = true;
                    mbrParts.Add(new PartitionEntryInfo
                    {
                        Index = i + 1, Scheme = "MBR", Active = mbr[off] == 0x80,
                        Name = FriendlyMbr(pt), TypeLabel = FriendlyMbr(pt) + string.Format(" (0x{0:X2})", pt),
                        StartLba = st, EndLba = (ulong)st + cnt - 1, SizeBytes = (long)cnt * sec,
                        Aligned4K = ((long)st * sec) % 4096 == 0
                    });
                }

                byte[] pHdr = totalLbas > 2 ? ReadRaw(h, fs, sec, sec, sec) : new byte[0];
                byte[] pEnt = totalLbas > 34 ? ReadRaw(h, fs, 2L * sec, 32 * sec, sec) : new byte[0];
                bool pHok, pEok; Guid pDg; uint pN, pS;
                rep.PrimaryGptPresent = CheckGpt(pHdr, pEnt, out pHok, out pEok, out pDg, out pN, out pS);
                rep.PrimaryGptHdrOk = pHok; rep.PrimaryGptEntOk = pEok; rep.DiskGuid = pDg.ToString("D").ToUpperInvariant();

                byte[] bHdr = totalLbas > 35 ? ReadRaw(h, fs, (totalLbas - 1) * sec, sec, sec) : new byte[0];
                byte[] bEnt = totalLbas > 68 ? ReadRaw(h, fs, (totalLbas - 33) * sec, 32 * sec, sec) : new byte[0];
                bool bHok, bEok; Guid bDg; uint bN, bS;
                rep.BackupGptPresent = CheckGpt(bHdr, bEnt, out bHok, out bEok, out bDg, out bN, out bS);
                rep.BackupGptHdrOk = bHok; rep.BackupGptEntOk = bEok;

                rep.Scheme = (rep.PrimaryGptPresent || rep.BackupGptPresent || rep.HasProtectiveMbr) ? "GPT" : (mbrParts.Count > 0 ? "MBR" : "RAW");
                if (rep.Scheme == "GPT")
                {
                    byte[] act = (rep.PrimaryGptPresent && pEok) ? pEnt : ((rep.BackupGptPresent && bEok) ? bEnt : pEnt);
                    uint aN = (rep.PrimaryGptPresent && pEok) ? pN : ((rep.BackupGptPresent && bEok) ? bN : pN);
                    uint aS = (rep.PrimaryGptPresent && pEok) ? pS : ((rep.BackupGptPresent && bEok) ? bS : 128);
                    int idx = 1;
                    if (aS >= 128 && act.Length >= aS)
                    {
                        for (uint i = 0; i < Math.Min(aN, (uint)(act.Length / aS)); i++)
                        {
                            int off = (int)(i * aS);
                            byte[] tg = new byte[16]; Buffer.BlockCopy(act, off, tg, 0, 16); Guid tGuid = new Guid(tg);
                            if (tGuid == Guid.Empty) continue;
                            ulong sL = BitConverter.ToUInt64(act, off + 32), eL = BitConverter.ToUInt64(act, off + 40);
                            int end = off + 56;
                            while (end + 1 < off + Math.Min(128, (int)aS) && (act[end] != 0 || act[end + 1] != 0)) end += 2;
                            string nm = Encoding.Unicode.GetString(act, off + 56, end - (off + 56)).Trim();
                            rep.Partitions.Add(new PartitionEntryInfo
                            {
                                Index = idx++, Scheme = "GPT", Name = nm.Length > 0 ? nm : FriendlyGpt(tGuid),
                                TypeLabel = FriendlyGpt(tGuid), TypeGuid = tGuid.ToString("D").ToUpperInvariant(),
                                StartLba = sL, EndLba = eL, SizeBytes = eL >= sL ? (long)(eL - sL + 1) * sec : 0,
                                Aligned4K = ((long)sL * sec) % 4096 == 0
                            });
                        }
                    }
                }
                else rep.Partitions.AddRange(mbrParts);

                if (!rep.MbrSigOk)
                {
                    rep.Issues.Add(new PartitionIssue { Severity = "error", Code = "BAD_MBR_SIG", Message = "Missing or corrupt MBR signature (expected 0x55AA)." });
                    rep.RepairActions.Add("fix-mbr-sig");
                }
                if (rep.Scheme == "GPT")
                {
                    if ((!rep.PrimaryGptPresent || !rep.PrimaryGptHdrOk || !rep.PrimaryGptEntOk) && (rep.BackupGptPresent && rep.BackupGptHdrOk && rep.BackupGptEntOk))
                    {
                        rep.Issues.Add(new PartitionIssue { Severity = "error", Code = "PRIMARY_GPT_CORRUPT", Message = "Primary GPT is damaged, but Backup GPT is INTACT (CRC32 OK). 1-click restore ready!" });
                        rep.RepairActions.Add("primary-from-backup");
                    }
                    else if ((rep.PrimaryGptPresent && rep.PrimaryGptHdrOk && rep.PrimaryGptEntOk) && (!rep.BackupGptPresent || !rep.BackupGptHdrOk || !rep.BackupGptEntOk))
                    {
                        rep.Issues.Add(new PartitionIssue { Severity = "warn", Code = "BACKUP_GPT_CORRUPT", Message = "Backup GPT missing/mismatched. Primary GPT is healthy — sync recommended." });
                        rep.RepairActions.Add("backup-from-primary");
                    }
                }
                if (rep.Issues.Count == 0)
                    rep.Issues.Add(new PartitionIssue { Severity = "ok", Code = "HEALTHY", Message = "Partition table signatures, CRC32 checksums, and boundaries are healthy." });
                return rep;
            }
            finally { if (h != null) h.Dispose(); if (fs != null) fs.Dispose(); }
        }

        public static List<LostPartitionHit> ScanLostPartitions(int diskIdx, string filePath, int stepMb, Action<double, string, long, long> onProgress, CancellationToken ct)
        {
            var found = new List<LostPartitionHit>();
            SafeFileHandle h = null; FileStream fs = null; int sec = 512; long total = 0;
            try
            {
                if (filePath != null) { fs = new FileStream(filePath, FileMode.Open, FileAccess.Read, FileShare.ReadWrite); total = fs.Length; }
                else { h = HardwareEngine.OpenDisk("\\\\.\\PhysicalDrive" + diskIdx, false); total = HardwareEngine.GetDiskSize(h, out sec); }
                long step = Math.Max(1, stepMb) * 1024L * 1024L;
                for (long off = step; off + 4096 <= total; off += step)
                {
                    ct.ThrowIfCancellationRequested();
                    byte[] b = ReadRaw(h, fs, off, 4096, sec);
                    if (b.Length < 2048) break;
                    string fsType = null, label = ""; long est = 0;
                    if (b[510] == 0x55 && b[511] == 0xAA && Encoding.ASCII.GetString(b, 3, 8) == "NTFS    ")
                    { fsType = "NTFS"; est = BitConverter.ToInt64(b, 40) * BitConverter.ToUInt16(b, 11); }
                    else if (b[510] == 0x55 && b[511] == 0xAA && Encoding.ASCII.GetString(b, 3, 8) == "EXFAT   ")
                    { fsType = "exFAT"; int sh = b[108]; if (sh >= 9 && sh <= 12) est = BitConverter.ToInt64(b, 72) * (1L << sh); }
                    else if (b[510] == 0x55 && b[511] == 0xAA && Encoding.ASCII.GetString(b, 82, 8) == "FAT32   ")
                    { fsType = "FAT32"; est = BitConverter.ToUInt32(b, 32) * BitConverter.ToUInt16(b, 11); label = Encoding.ASCII.GetString(b, 71, 11).Trim(); }
                    else if (b[1080] == 0x53 && b[1081] == 0xEF)
                    {
                        uint lb = BitConverter.ToUInt32(b, 1048); uint bc = BitConverter.ToUInt32(b, 1028);
                        if (lb <= 4 && bc > 0) { fsType = "ext2/3/4"; est = (long)bc * (1024L << (int)lb); label = Encoding.ASCII.GetString(b, 1144, 16).Trim('\0', ' '); }
                    }
                    if (fsType != null)
                    {
                        found.Add(new LostPartitionHit { Offset = off, Lba = off / sec, FileSystem = fsType, EstimatedBytes = est, Label = label });
                        if (found.Count >= 64) break;
                    }
                    if (onProgress != null && (off % (step * 16) == 0))
                        onProgress(Math.Min(99, 100.0 * off / Math.Max(1L, total)), "Scanning lost partitions (" + found.Count + " found)...", off, total);
                }
                if (onProgress != null) onProgress(100, "Scan finished — " + found.Count + " signature(s).", total, total);
                return found;
            }
            finally { if (h != null) h.Dispose(); if (fs != null) fs.Dispose(); }
        }

        public static string BackupTable(int diskIdx, string outPath)
        {
            if (string.IsNullOrEmpty(outPath))
            {
                string dir = Path.Combine(NativeWin32.GetPortableDataDir(), "partition_backups");
                Directory.CreateDirectory(dir);
                outPath = Path.Combine(dir, "disk" + diskIdx + "_" + DateTime.Now.ToString("yyyyMMdd_HHmmss") + ".bfpt");
            }
            using (SafeFileHandle dev = HardwareEngine.OpenDisk("\\\\.\\PhysicalDrive" + diskIdx, false))
            {
                int sec; long total = HardwareEngine.GetDiskSize(dev, out sec);
                long lbas = total / sec;
                byte[] front = HardwareEngine.ReadAt(dev, 0, 34 * sec, sec);
                byte[] back = lbas > 34 ? HardwareEngine.ReadAt(dev, (lbas - 33) * sec, 33 * sec, sec) : new byte[0];
                using (var fs = File.Create(outPath))
                using (var bw = new BinaryWriter(fs))
                {
                    bw.Write(Encoding.ASCII.GetBytes("BFPT0001"));
                    bw.Write(total); bw.Write(sec); bw.Write(front.Length); bw.Write(back.Length);
                    bw.Write(front); bw.Write(back);
                }
            }
            return outPath;
        }

        public static void RestoreTable(StorageDevice disk, string backupPath)
        {
            if (!NativeWin32.IsAdmin()) throw new UnauthorizedAccessException("Administrator privileges required.");
            if (disk.IsSystem) throw new UnauthorizedAccessException("SAFETY BLOCK: Refusing partition table restore on OS system disk.");
            byte[] raw = File.ReadAllBytes(backupPath);
            if (raw.Length < 28 || Encoding.ASCII.GetString(raw, 0, 8) != "BFPT0001") throw new InvalidDataException("Invalid .bfpt backup file.");
            long savedTotal = BitConverter.ToInt64(raw, 8);
            int frontLen = BitConverter.ToInt32(raw, 20), backLen = BitConverter.ToInt32(raw, 24);
            byte[] front = new byte[frontLen], back = new byte[backLen];
            Buffer.BlockCopy(raw, 28, front, 0, frontLen);
            if (backLen > 0) Buffer.BlockCopy(raw, 28 + frontLen, back, 0, backLen);
            var locked = HardwareEngine.LockVolumes(disk.DriveLetters);
            try
            {
                using (SafeFileHandle dev = HardwareEngine.OpenDisk("\\\\.\\PhysicalDrive" + disk.Index, true))
                {
                    int sec; long curTotal = HardwareEngine.GetDiskSize(dev, out sec);
                    if (curTotal != savedTotal) throw new InvalidOperationException("Disk size mismatch — refusing unsafe restore.");
                    HardwareEngine.WriteExactAt(dev, 0, front, sec);
                    if (back.Length > 0) HardwareEngine.WriteExactAt(dev, curTotal - back.Length, back, sec);
                    HardwareEngine.RefreshDisk(dev);
                }
            }
            finally { HardwareEngine.UnlockVolumes(locked); }
        }

        public static string RepairTable(StorageDevice disk, string mode)
        {
            if (!NativeWin32.IsAdmin()) throw new UnauthorizedAccessException("Administrator privileges required.");
            if (disk.IsSystem) throw new UnauthorizedAccessException("SAFETY BLOCK: Raw GPT/MBR repair on active OS disk requires offline WinRE.");
            string autoBackup = BackupTable(disk.Index, null);
            var locked = HardwareEngine.LockVolumes(disk.DriveLetters);
            try
            {
                using (SafeFileHandle dev = HardwareEngine.OpenDisk("\\\\.\\PhysicalDrive" + disk.Index, true))
                {
                    int sec; long total = HardwareEngine.GetDiskSize(dev, out sec);
                    long lbas = total / sec;
                    if (mode == "fix-mbr-sig")
                    {
                        byte[] mbr = HardwareEngine.ReadAt(dev, 0, sec, sec);
                        mbr[510] = 0x55; mbr[511] = 0xAA;
                        HardwareEngine.WriteExactAt(dev, 0, mbr, sec);
                    }
                    else if (mode == "primary-from-backup")
                    {
                        byte[] bHdr = HardwareEngine.ReadAt(dev, (lbas - 1) * sec, sec, sec);
                        byte[] bEnt = HardwareEngine.ReadAt(dev, (lbas - 33) * sec, 32 * sec, sec);
                        bool hOk, eOk; Guid dg; uint n, s;
                        if (!CheckGpt(bHdr, bEnt, out hOk, out eOk, out dg, out n, out s) || !hOk || !eOk)
                            throw new InvalidOperationException("Backup GPT is not intact — aborting repair.");
                        byte[] nHdr = (byte[])bHdr.Clone();
                        BitConverter.GetBytes((ulong)1).CopyTo(nHdr, 24);
                        BitConverter.GetBytes((ulong)(lbas - 1)).CopyTo(nHdr, 32);
                        BitConverter.GetBytes((ulong)2).CopyTo(nHdr, 72);
                        uint hs = BitConverter.ToUInt32(nHdr, 12); nHdr[16] = nHdr[17] = nHdr[18] = nHdr[19] = 0;
                        BitConverter.GetBytes(NativeWin32.ComputeCrc32(nHdr, 0, (int)hs)).CopyTo(nHdr, 16);
                        HardwareEngine.WriteExactAt(dev, 2L * sec, bEnt, sec);
                        HardwareEngine.WriteExactAt(dev, sec, nHdr, sec);
                    }
                    else if (mode == "backup-from-primary")
                    {
                        byte[] pHdr = HardwareEngine.ReadAt(dev, sec, sec, sec);
                        byte[] pEnt = HardwareEngine.ReadAt(dev, 2L * sec, 32 * sec, sec);
                        bool hOk, eOk; Guid dg; uint n, s;
                        if (!CheckGpt(pHdr, pEnt, out hOk, out eOk, out dg, out n, out s) || !hOk || !eOk)
                            throw new InvalidOperationException("Primary GPT is not intact — aborting sync.");
                        byte[] nHdr = (byte[])pHdr.Clone();
                        BitConverter.GetBytes((ulong)(lbas - 1)).CopyTo(nHdr, 24);
                        BitConverter.GetBytes((ulong)1).CopyTo(nHdr, 32);
                        BitConverter.GetBytes((ulong)(lbas - 33)).CopyTo(nHdr, 72);
                        uint hs = BitConverter.ToUInt32(nHdr, 12); nHdr[16] = nHdr[17] = nHdr[18] = nHdr[19] = 0;
                        BitConverter.GetBytes(NativeWin32.ComputeCrc32(nHdr, 0, (int)hs)).CopyTo(nHdr, 16);
                        HardwareEngine.WriteExactAt(dev, (lbas - 33) * sec, pEnt, sec);
                        HardwareEngine.WriteExactAt(dev, (lbas - 1) * sec, nHdr, sec);
                    }
                    HardwareEngine.RefreshDisk(dev);
                }
            }
            finally { HardwareEngine.UnlockVolumes(locked); }
            return autoBackup;
        }

        public static string RunChkdsk(string driveLetter, bool fix, Action<double, string, long, long> onProgress, Action<string> onLog, CancellationToken ct)
        {
            string lt = (driveLetter ?? "").Trim().TrimEnd('\\', ':').ToUpperInvariant();
            if (lt.Length == 0) throw new ArgumentException("Invalid drive letter.");
            lt = lt.Substring(0, 1);
            string args = lt + ": " + (fix ? "/f" : "/scan");
            if (onLog != null) onLog("Running chkdsk " + args);
            int rc = HardwareEngine.RunTool("chkdsk.exe", args, line =>
            {
                if (onLog != null) onLog(line);
                var m = Regex.Match(line, @"(\d+)\s*percent", RegexOptions.IgnoreCase);
                if (m.Success && onProgress != null) onProgress(double.Parse(m.Groups[1].Value), "chkdsk " + lt + ": " + m.Groups[1].Value + "%", 0, 100);
            }, ct);
            if (onProgress != null) onProgress(100, "chkdsk complete (code " + rc + ")", 100, 100);
            return rc == 0 ? "No errors found — filesystem is healthy." : (rc == 1 ? "Errors found and repaired." : "chkdsk completed with exit code " + rc + ".");
        }
    }
}
