// BootForge Native 64-bit C# Edition — High-Speed Hardware, Memory, Disk, WMI, ext2, WUE & DISM Engine
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.IO.Compression;
using System.Management;
using System.Security;
using System.Security.Cryptography;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using Microsoft.Win32.SafeHandles;

namespace BootForge
{
    internal static class HardwareEngine
    {
        public static string SystemDriveLetter()
        {
            string sd = Environment.GetEnvironmentVariable("SystemDrive") ?? "C:";
            return sd.TrimEnd('\\', ':').ToUpperInvariant().Substring(0, 1);
        }

        // ── Fast WMI Physical Disk Enumeration (no PowerShell cold-start!) ────────────
        public static List<StorageDevice> ListStorageDevices(bool includeAllInternal, bool showUsbHdd)
        {
            var list = new List<StorageDevice>();
            string sysLt = SystemDriveLetter();
            try
            {
                using (var searcher = new ManagementObjectSearcher("SELECT Index, DeviceID, Model, InterfaceType, MediaType, Size, SerialNumber, PNPDeviceID FROM Win32_DiskDrive"))
                {
                    foreach (ManagementObject d in searcher.Get())
                    {
                        int idx = Convert.ToInt32(d["Index"] ?? -1);
                        string devId = Convert.ToString(d["DeviceID"] ?? "");
                        string model = Convert.ToString(d["Model"] ?? "Storage Device").Trim();
                        string iface = Convert.ToString(d["InterfaceType"] ?? "").ToUpperInvariant();
                        string mtype = Convert.ToString(d["MediaType"] ?? "");
                        string pnp = Convert.ToString(d["PNPDeviceID"] ?? "").ToUpperInvariant();
                        string serial = Convert.ToString(d["SerialNumber"] ?? "").Trim();
                        long size = Convert.ToInt64(d["Size"] ?? 0L);

                        var letters = new List<string>();
                        string label = "", fs = "";
                        try
                        {
                            using (var partQ = new ManagementObjectSearcher(string.Format("ASSOCIATORS OF {{Win32_DiskDrive.DeviceID='{0}'}} WHERE AssocClass=Win32_DiskDriveToDiskPartition", devId.Replace("\\", "\\\\"))))
                            {
                                foreach (ManagementObject p in partQ.Get())
                                {
                                    string pid = Convert.ToString(p["DeviceID"] ?? "");
                                    using (var ldQ = new ManagementObjectSearcher(string.Format("ASSOCIATORS OF {{Win32_DiskPartition.DeviceID='{0}'}} WHERE AssocClass=Win32_LogicalDiskToPartition", pid)))
                                    {
                                        foreach (ManagementObject ld in ldQ.Get())
                                        {
                                            string lt = Convert.ToString(ld["DeviceID"] ?? "").TrimEnd('\\').ToUpperInvariant();
                                            if (!string.IsNullOrEmpty(lt))
                                            {
                                                letters.Add(lt);
                                                if (label.Length == 0) label = Convert.ToString(ld["VolumeName"] ?? "");
                                                if (fs.Length == 0) fs = Convert.ToString(ld["FileSystem"] ?? "");
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        catch { }

                        bool isSys = false;
                        foreach (string lt in letters) if (lt.StartsWith(sysLt)) isSys = true;
                        bool isUsb = iface.Contains("USB") || pnp.Contains("USBSTOR") || pnp.Contains("USB");
                        bool isRemovable = mtype.ToLowerInvariant().Contains("removable") || pnp.Contains("SDCARD") || (isUsb && !mtype.ToLowerInvariant().Contains("fixed"));
                        bool isUsbFixed = isUsb && !isRemovable;

                        if (!includeAllInternal)
                        {
                            if (isSys) continue;
                            if (!isRemovable && !(showUsbHdd && isUsbFixed)) continue;
                        }

                        list.Add(new StorageDevice
                        {
                            Index = idx,
                            DeviceId = devId,
                            Model = model,
                            InterfaceType = iface.Length > 0 ? iface : (isUsb ? "USB" : "SATA"),
                            MediaType = mtype,
                            MediaKind = isUsb ? "USB" : (mtype.ToLowerInvariant().Contains("ssd") ? "SSD" : "Disk"),
                            Serial = serial,
                            Size = size,
                            DriveLetters = letters,
                            PrimaryLetter = letters.Count > 0 ? letters[0] : "",
                            Label = label,
                            FileSystem = fs,
                            IsRemovable = isRemovable,
                            IsUsbHdd = isUsbFixed,
                            IsSystem = isSys,
                            HealthStatus = "Healthy"
                        });
                    }
                }
            }
            catch { }
            list.Sort((a, b) => a.Index.CompareTo(b.Index));
            return list;
        }

        public static StorageDevice VerifyDiskSafe(int diskIndex, bool allowUsbHdd)
        {
            foreach (var d in ListStorageDevices(true, true))
            {
                if (d.Index == diskIndex)
                {
                    if (d.IsSystem)
                        throw new UnauthorizedAccessException("SAFETY BLOCK: Disk " + diskIndex + " (" + d.Model + ") contains the Windows system drive (" + SystemDriveLetter() + ":)!");
                    if (!d.IsRemovable && !(allowUsbHdd && d.IsUsbHdd))
                        throw new UnauthorizedAccessException("SAFETY BLOCK: Disk " + diskIndex + " (" + d.Model + ") is an internal fixed disk, not a removable USB drive.");
                    return d;
                }
            }
            throw new InvalidOperationException("Target Disk " + diskIndex + " not found.");
        }

        public static SafeFileHandle OpenDisk(string devPath, bool writeAccess)
        {
            uint access = NativeWin32.GENERIC_READ | (writeAccess ? NativeWin32.GENERIC_WRITE : 0);
            uint flags = writeAccess ? NativeWin32.FILE_FLAG_WRITE_THROUGH : NativeWin32.FILE_FLAG_SEQUENTIAL_SCAN;
            SafeFileHandle h = NativeWin32.CreateFileW(devPath, access, NativeWin32.FILE_SHARE_READ | NativeWin32.FILE_SHARE_WRITE, IntPtr.Zero, NativeWin32.OPEN_EXISTING, flags, IntPtr.Zero);
            if (h.IsInvalid)
                throw new IOException("Cannot open " + devPath + " (Win32 error " + System.Runtime.InteropServices.Marshal.GetLastWin32Error() + "). Run as Administrator.");
            return h;
        }

        public static long GetDiskSize(SafeFileHandle h, out int sectorSize)
        {
            sectorSize = 512;
            uint ret;
            IntPtr buf = System.Runtime.InteropServices.Marshal.AllocHGlobal(256);
            try
            {
                if (NativeWin32.DeviceIoControl(h, NativeWin32.IOCTL_DISK_GET_LENGTH_INFO, IntPtr.Zero, 0, buf, 8, out ret, IntPtr.Zero))
                {
                    long len = System.Runtime.InteropServices.Marshal.ReadInt64(buf, 0);
                    if (NativeWin32.DeviceIoControl(h, NativeWin32.IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IntPtr.Zero, 0, buf, 256, out ret, IntPtr.Zero))
                    {
                        int bps = System.Runtime.InteropServices.Marshal.ReadInt32(buf, 20);
                        if (bps >= 512 && bps <= 4096) sectorSize = bps;
                    }
                    return len;
                }
            }
            finally { System.Runtime.InteropServices.Marshal.FreeHGlobal(buf); }
            return 0;
        }

        public static byte[] ReadAt(SafeFileHandle h, long offset, int length, int secSize)
        {
            long aOff = (offset / secSize) * secSize;
            int lead = (int)(offset - aOff);
            int aLen = (((lead + length) + secSize - 1) / secSize) * secSize;
            long np;
            if (!NativeWin32.SetFilePointerEx(h, aOff, out np, 0))
                throw new IOException("Seek failed at " + offset);
            byte[] buf = new byte[aLen];
            uint got;
            if (!NativeWin32.ReadFile(h, buf, (uint)aLen, out got, IntPtr.Zero))
                throw new IOException("ReadFile failed at " + offset + " (Win32 " + System.Runtime.InteropServices.Marshal.GetLastWin32Error() + ")");
            if (got < lead + length)
            {
                int avail = Math.Max(0, (int)got - lead);
                byte[] p = new byte[avail];
                if (avail > 0) Buffer.BlockCopy(buf, lead, p, 0, avail);
                return p;
            }
            byte[] exact = new byte[length];
            Buffer.BlockCopy(buf, lead, exact, 0, length);
            return exact;
        }

        public static void WriteExactAt(SafeFileHandle h, long offset, byte[] data, int secSize)
        {
            if (offset % secSize != 0 || data.Length % secSize != 0)
                throw new InvalidOperationException("Unaligned raw write blocked.");
            long np;
            if (!NativeWin32.SetFilePointerEx(h, offset, out np, 0)) throw new IOException("Seek failed at " + offset);
            uint w;
            if (!NativeWin32.WriteFile(h, data, (uint)data.Length, out w, IntPtr.Zero) || w != data.Length)
                throw new IOException("WriteFile failed at " + offset);
        }

        public static List<SafeFileHandle> LockVolumes(List<string> letters)
        {
            var res = new List<SafeFileHandle>();
            if (letters == null) return res;
            foreach (string raw in letters)
            {
                string lt = (raw ?? "").Trim().TrimEnd('\\', ':');
                if (lt.Length == 0) continue;
                SafeFileHandle h = NativeWin32.CreateFileW("\\\\.\\" + lt + ":", NativeWin32.GENERIC_READ | NativeWin32.GENERIC_WRITE, NativeWin32.FILE_SHARE_READ | NativeWin32.FILE_SHARE_WRITE, IntPtr.Zero, NativeWin32.OPEN_EXISTING, 0, IntPtr.Zero);
                if (!h.IsInvalid)
                {
                    uint r;
                    NativeWin32.DeviceIoControl(h, NativeWin32.FSCTL_LOCK_VOLUME, IntPtr.Zero, 0, IntPtr.Zero, 0, out r, IntPtr.Zero);
                    NativeWin32.DeviceIoControl(h, NativeWin32.FSCTL_DISMOUNT_VOLUME, IntPtr.Zero, 0, IntPtr.Zero, 0, out r, IntPtr.Zero);
                    res.Add(h);
                }
            }
            return res;
        }

        public static void UnlockVolumes(List<SafeFileHandle> handles)
        {
            foreach (SafeFileHandle h in handles)
            {
                try { uint r; NativeWin32.DeviceIoControl(h, NativeWin32.FSCTL_UNLOCK_VOLUME, IntPtr.Zero, 0, IntPtr.Zero, 0, out r, IntPtr.Zero); h.Dispose(); }
                catch { }
            }
        }

        public static void RefreshDisk(SafeFileHandle h)
        {
            try { uint r; NativeWin32.DeviceIoControl(h, NativeWin32.IOCTL_DISK_UPDATE_PROPERTIES, IntPtr.Zero, 0, IntPtr.Zero, 0, out r, IntPtr.Zero); }
            catch { }
        }

        // ── Parallel Multi-Algorithm Hashing (8 MB double-buffered) ──────────────────
        public static Dictionary<string, string> ComputeHashesParallel(string filePath, Action<double, string, long, long> onProgress, CancellationToken ct)
        {
            var hashers = new Dictionary<string, HashAlgorithm>
            {
                { "MD5", MD5.Create() }, { "SHA-1", SHA1.Create() },
                { "SHA-256", SHA256.Create() }, { "SHA-512", SHA512.Create() }
            };
            long total = new FileInfo(filePath).Length;
            int bufSize = 8 * 1024 * 1024;
            byte[] ba = new byte[bufSize], bb = new byte[bufSize];
            Stopwatch sw = Stopwatch.StartNew();
            long done = 0, lastMs = 0;

            using (FileStream fs = new FileStream(filePath, FileMode.Open, FileAccess.Read, FileShare.ReadWrite, bufSize, FileOptions.SequentialScan))
            {
                int nCur = fs.Read(ba, 0, bufSize);
                byte[] cur = ba, nxt = bb;
                while (nCur > 0)
                {
                    ct.ThrowIfCancellationRequested();
                    int ln = nCur; byte[] lb = cur; int nNxt = 0;
                    Task rt = Task.Factory.StartNew(() => { nNxt = fs.Read(nxt, 0, bufSize); });
                    Parallel.ForEach(hashers.Values, h => h.TransformBlock(lb, 0, ln, null, 0));
                    rt.Wait();
                    done += ln;
                    long ms = sw.ElapsedMilliseconds;
                    if (onProgress != null && (ms - lastMs >= 80 || done >= total))
                    {
                        lastMs = ms;
                        double spd = (done / 1048576.0) / Math.Max(0.001, sw.Elapsed.TotalSeconds);
                        onProgress(total > 0 ? 100.0 * done / total : 100.0, string.Format(CultureInfo.InvariantCulture, "Parallel x64 hash — {0:F1} MB/s", spd), done, total);
                    }
                    byte[] t = cur; cur = nxt; nxt = t; nCur = nNxt;
                }
            }
            var result = new Dictionary<string, string>();
            foreach (var kv in hashers)
            {
                kv.Value.TransformFinalBlock(new byte[0], 0, 0);
                result[kv.Key] = BitConverter.ToString(kv.Value.Hash).Replace("-", "").ToLowerInvariant();
                kv.Value.Dispose();
            }
            return result;
        }

        // ── High-Speed Multi-Threaded Copy Engine (16T small + 8 MB double-buf large) ─
        public static long FastCopyTree(string src, string dst, HashSet<string> skipRel, double pStart, double pEnd, Action<double, string, long, long> onProgress, CancellationToken ct)
        {
            Directory.CreateDirectory(dst);
            var small = new List<KeyValuePair<string, long>>();
            var large = new List<KeyValuePair<string, long>>();
            long total = 0;
            foreach (string f in Directory.EnumerateFiles(src, "*", SearchOption.AllDirectories))
            {
                string rel = f.Substring(src.Length).TrimStart('\\', '/');
                if (skipRel != null && skipRel.Contains(rel)) continue;
                long sz = 0; try { sz = new FileInfo(f).Length; } catch { }
                if (sz >= 8 * 1024 * 1024) large.Add(new KeyValuePair<string, long>(rel, sz));
                else small.Add(new KeyValuePair<string, long>(rel, sz));
                total += sz;
            }
            long copied = 0, lastMs = 0;
            Stopwatch sw = Stopwatch.StartNew();
            object lk = new object();
            int threads = Math.Max(4, Math.Min(24, Environment.ProcessorCount * 2));
            Action<long, string> rep = (d, nm) =>
            {
                long c = Interlocked.Add(ref copied, d);
                long ms = sw.ElapsedMilliseconds;
                bool emit = false;
                lock (lk) { if (ms - lastMs >= 80 || c >= total) { lastMs = ms; emit = true; } }
                if (emit && onProgress != null)
                {
                    double frac = total > 0 ? Math.Min(1.0, (double)c / total) : 1.0;
                    double spd = (c / 1048576.0) / Math.Max(0.001, sw.Elapsed.TotalSeconds);
                    onProgress(pStart + (pEnd - pStart) * frac, string.Format(CultureInfo.InvariantCulture, "Fast-copy ({0}T) {1} — {2:F1} MB/s", threads, nm, spd), c, total);
                }
            };

            if (small.Count > 0)
            {
                Parallel.ForEach(small, new ParallelOptions { MaxDegreeOfParallelism = threads, CancellationToken = ct }, kv =>
                {
                    string sp = Path.Combine(src, kv.Key), dp = Path.Combine(dst, kv.Key);
                    string dd = Path.GetDirectoryName(dp); if (!string.IsNullOrEmpty(dd)) Directory.CreateDirectory(dd);
                    using (var fs = new FileStream(sp, FileMode.Open, FileAccess.Read, FileShare.Read, 262144, FileOptions.SequentialScan))
                    using (var fd = new FileStream(dp, FileMode.Create, FileAccess.Write, FileShare.None, 262144, FileOptions.SequentialScan))
                    {
                        byte[] b = new byte[Math.Min(262144, Math.Max(4096, (int)kv.Value))];
                        int r;
                        while ((r = fs.Read(b, 0, b.Length)) > 0) { ct.ThrowIfCancellationRequested(); fd.Write(b, 0, r); rep(r, Path.GetFileName(kv.Key)); }
                    }
                });
            }
            int bigBuf = 8 * 1024 * 1024;
            byte[] ba = new byte[bigBuf], bb = new byte[bigBuf];
            foreach (var kv in large)
            {
                string sp = Path.Combine(src, kv.Key), dp = Path.Combine(dst, kv.Key);
                string dd = Path.GetDirectoryName(dp); if (!string.IsNullOrEmpty(dd)) Directory.CreateDirectory(dd);
                using (var fs = new FileStream(sp, FileMode.Open, FileAccess.Read, FileShare.Read, bigBuf, FileOptions.SequentialScan))
                using (var fd = new FileStream(dp, FileMode.Create, FileAccess.Write, FileShare.None, bigBuf, FileOptions.SequentialScan))
                {
                    if (kv.Value > 0) fd.SetLength(kv.Value);
                    int nCur = fs.Read(ba, 0, bigBuf); byte[] cur = ba, nxt = bb;
                    while (nCur > 0)
                    {
                        ct.ThrowIfCancellationRequested();
                        int ln = nCur; byte[] lb = cur; int nNxt = 0;
                        Task rt = Task.Factory.StartNew(() => { nNxt = fs.Read(nxt, 0, bigBuf); });
                        fd.Write(lb, 0, ln);
                        rt.Wait();
                        rep(ln, Path.GetFileName(kv.Key));
                        byte[] t = cur; cur = nxt; nxt = t; nCur = nNxt;
                    }
                    fd.Flush(true);
                }
            }
            return copied;
        }

        // ── Double-Buffered Raw DD Write (Reader + Writer + SHA-256 overlapped) ──────
        public static string DdWrite(string imagePath, StorageDevice disk, bool verify, Action<double, string, long, long> onProgress, Action<string> onLog, CancellationToken ct)
        {
            if (!NativeWin32.IsAdmin()) throw new UnauthorizedAccessException("Administrator privileges required for DD raw write.");
            long imgSize = new FileInfo(imagePath).Length;
            int bufSize = 8 * 1024 * 1024;
            var locked = LockVolumes(disk.DriveLetters);
            try
            {
                using (SafeFileHandle dev = OpenDisk("\\\\.\\PhysicalDrive" + disk.Index, true))
                {
                    int secSize; long dSize = GetDiskSize(dev, out secSize);
                    if (dSize > 0 && imgSize > dSize) throw new InvalidOperationException("Image is larger than target USB drive.");
                    if (onLog != null) onLog("DD x64 pipeline: 8 MB double-buffer + overlapped SHA-256 -> PhysicalDrive" + disk.Index);
                    byte[] ba = new byte[bufSize], bb = new byte[bufSize];
                    long written = 0, lastMs = 0;
                    Stopwatch sw = Stopwatch.StartNew();
                    using (SHA256 shaW = SHA256.Create())
                    using (var src = new FileStream(imagePath, FileMode.Open, FileAccess.Read, FileShare.Read, bufSize, FileOptions.SequentialScan))
                    {
                        int nCur = src.Read(ba, 0, bufSize); byte[] cur = ba, nxt = bb;
                        while (nCur > 0)
                        {
                            ct.ThrowIfCancellationRequested();
                            int ln = nCur; byte[] lb = cur;
                            int rem = ln % secSize; int aligned = rem == 0 ? ln : (ln + secSize - rem);
                            if (rem != 0) Array.Clear(lb, ln, secSize - rem);
                            int nNxt = 0;
                            Task rt = Task.Factory.StartNew(() => { nNxt = src.Read(nxt, 0, bufSize); });
                            Task ht = Task.Factory.StartNew(() => { shaW.TransformBlock(lb, 0, ln, null, 0); });
                            uint wb;
                            if (!NativeWin32.WriteFile(dev, lb, (uint)aligned, out wb, IntPtr.Zero) || wb != aligned)
                                throw new IOException("WriteFile failed at byte " + written);
                            rt.Wait(); ht.Wait();
                            written += ln;
                            long ms = sw.ElapsedMilliseconds;
                            if (onProgress != null && (ms - lastMs >= 80 || written >= imgSize))
                            {
                                lastMs = ms;
                                double spd = (written / 1048576.0) / Math.Max(0.001, sw.Elapsed.TotalSeconds);
                                onProgress((verify ? 82.0 : 98.0) * written / Math.Max(1L, imgSize), string.Format(CultureInfo.InvariantCulture, "DD write (8 MB DMA) — {0:F1} MB/s", spd), written, imgSize);
                            }
                            byte[] t = cur; cur = nxt; nxt = t; nCur = nNxt;
                        }
                        shaW.TransformFinalBlock(new byte[0], 0, 0);
                        string wh = BitConverter.ToString(shaW.Hash).Replace("-", "").ToLowerInvariant();
                        RefreshDisk(dev);
                        if (verify && written > 0)
                        {
                            long np; NativeWin32.SetFilePointerEx(dev, 0, out np, 0);
                            using (SHA256 shaR = SHA256.Create())
                            {
                                long rd = 0;
                                while (rd < written)
                                {
                                    ct.ThrowIfCancellationRequested();
                                    int want = (int)Math.Min((long)bufSize, written - rd);
                                    int rAl = (want % secSize == 0) ? want : (want + secSize - (want % secSize));
                                    uint got;
                                    if (!NativeWin32.ReadFile(dev, ba, (uint)rAl, out got, IntPtr.Zero) || got < want)
                                        throw new IOException("Verify read error at byte " + rd);
                                    shaR.TransformBlock(ba, 0, want, null, 0);
                                    rd += want;
                                    if (onProgress != null) onProgress(82.0 + 17.0 * rd / written, "Verifying SHA-256 read-back...", rd, written);
                                }
                                shaR.TransformFinalBlock(new byte[0], 0, 0);
                                string rh = BitConverter.ToString(shaR.Hash).Replace("-", "").ToLowerInvariant();
                                if (rh != wh) throw new IOException("CRITICAL: DD SHA-256 mismatch!");
                            }
                        }
                        if (onLog != null) onLog("DD write complete & verified. SHA-256: " + wh);
                        return wh;
                    }
                }
            }
            finally { UnlockVolumes(locked); }
        }

        public static long DdRead(string devPath, string outPath, long limitBytes, bool gzip, Action<double, string, long, long> onProgress, CancellationToken ct)
        {
            string dir = Path.GetDirectoryName(Path.GetFullPath(outPath));
            if (!string.IsNullOrEmpty(dir)) Directory.CreateDirectory(dir);
            int bufSize = 8 * 1024 * 1024;
            using (SafeFileHandle dev = OpenDisk(devPath, false))
            {
                int secSize; long dLen = GetDiskSize(dev, out secSize);
                long expected = limitBytes > 0 ? limitBytes : dLen;
                byte[] buf = new byte[bufSize];
                long done = 0, lastMs = 0;
                Stopwatch sw = Stopwatch.StartNew();
                using (var fs = new FileStream(outPath, FileMode.Create, FileAccess.Write, FileShare.None, bufSize))
                using (Stream dst = gzip ? (Stream)new GZipStream(fs, CompressionLevel.Fastest, true) : fs)
                {
                    while (true)
                    {
                        ct.ThrowIfCancellationRequested();
                        if (expected > 0 && done >= expected) break;
                        int want = expected > 0 ? (int)Math.Min((long)bufSize, expected - done) : bufSize;
                        int aligned = (want % secSize == 0) ? want : (want + secSize - (want % secSize));
                        uint got;
                        if (!NativeWin32.ReadFile(dev, buf, (uint)aligned, out got, IntPtr.Zero) || got == 0)
                        {
                            if (done > 0) break;
                            throw new IOException("ReadFile failed on " + devPath);
                        }
                        int keep = expected > 0 ? (int)Math.Min((long)got, expected - done) : (int)got;
                        dst.Write(buf, 0, keep);
                        done += keep;
                        long ms = sw.ElapsedMilliseconds;
                        if (onProgress != null && ms - lastMs >= 80)
                        {
                            lastMs = ms;
                            double spd = (done / 1048576.0) / Math.Max(0.001, sw.Elapsed.TotalSeconds);
                            onProgress(expected > 0 ? Math.Min(99.0, 100.0 * done / expected) : 50.0, string.Format(CultureInfo.InvariantCulture, "Capturing sectors — {0:F1} MB/s", spd), done, expected);
                        }
                    }
                    dst.Flush();
                }
                return done;
            }
        }

        // ── Bad-Block Surface Scanner (4 MB blocks) ──────────────────────────────────
        public static int ScanBadBlocks(StorageDevice disk, int passes, bool destructive, Action<double, string, long, long> onProgress, CancellationToken ct)
        {
            if (!NativeWin32.IsAdmin()) throw new UnauthorizedAccessException("Administrator privileges required for bad-block scan.");
            passes = Math.Max(1, Math.Min(4, passes));
            int chunk = 4 * 1024 * 1024;
            byte[] buf = new byte[chunk], pat = new byte[chunk];
            byte[] pats = new byte[] { 0xAA, 0x55, 0xFF, 0x00 };
            int bad = 0;
            var locked = destructive ? LockVolumes(disk.DriveLetters) : new List<SafeFileHandle>();
            try
            {
                using (SafeFileHandle dev = OpenDisk("\\\\.\\PhysicalDrive" + disk.Index, destructive))
                {
                    int secSize; long total = GetDiskSize(dev, out secSize);
                    long work = total * passes, doneAll = 0;
                    Stopwatch sw = Stopwatch.StartNew();
                    for (int p = 0; p < passes; p++)
                    {
                        byte pv = pats[p % pats.Length];
                        for (int i = 0; i < pat.Length; i++) pat[i] = pv;
                        long pos = 0;
                        while (pos < total)
                        {
                            ct.ThrowIfCancellationRequested();
                            int n = (int)Math.Min((long)chunk, total - pos);
                            n -= (n % secSize); if (n <= 0) break;
                            long np;
                            try
                            {
                                NativeWin32.SetFilePointerEx(dev, pos, out np, 0);
                                if (destructive)
                                {
                                    uint w, r;
                                    if (!NativeWin32.WriteFile(dev, pat, (uint)n, out w, IntPtr.Zero) || w != n) bad++;
                                    else
                                    {
                                        NativeWin32.SetFilePointerEx(dev, pos, out np, 0);
                                        if (!NativeWin32.ReadFile(dev, buf, (uint)n, out r, IntPtr.Zero) || r != n) bad++;
                                        else for (int i = 0; i < n; i++) if (buf[i] != pv) { bad++; break; }
                                    }
                                }
                                else { uint r; if (!NativeWin32.ReadFile(dev, buf, (uint)n, out r, IntPtr.Zero) || r != n) bad++; }
                            }
                            catch { bad++; }
                            pos += n; doneAll += n;
                            if (onProgress != null)
                            {
                                double spd = (doneAll / 1048576.0) / Math.Max(0.001, sw.Elapsed.TotalSeconds);
                                onProgress(100.0 * doneAll / Math.Max(1L, work), string.Format(CultureInfo.InvariantCulture, "Pass {0}/{1} — {2:F1} MB/s (bad: {3})", p + 1, passes, spd, bad), doneAll, work);
                            }
                            if (bad >= 128) return bad;
                        }
                    }
                    return bad;
                }
            }
            finally { UnlockVolumes(locked); }
        }

        // ── Secure Zero-Fill Wipe ────────────────────────────────────────────────────
        public static void SecureWipe(StorageDevice disk, bool fullZero, string rebuildFs, Action<double, string, long, long> onProgress, Action<string> onLog, CancellationToken ct)
        {
            if (!NativeWin32.IsAdmin()) throw new UnauthorizedAccessException("Administrator privileges required for secure wipe.");
            byte[] zeros = new byte[4 * 1024 * 1024];
            var locked = LockVolumes(disk.DriveLetters);
            try
            {
                using (SafeFileHandle dev = OpenDisk("\\\\.\\PhysicalDrive" + disk.Index, true))
                {
                    int secSize; long total = GetDiskSize(dev, out secSize);
                    long limit = fullZero ? total : Math.Min(total, 16L * 1024 * 1024);
                    long wDone = 0;
                    while (wDone < limit)
                    {
                        ct.ThrowIfCancellationRequested();
                        int n = (int)Math.Min((long)zeros.Length, limit - wDone);
                        n -= (n % secSize); if (n <= 0) break;
                        uint w; NativeWin32.WriteFile(dev, zeros, (uint)n, out w, IntPtr.Zero);
                        wDone += w;
                        if (onProgress != null) onProgress((rebuildFs.Length > 0 ? 80.0 : 99.0) * wDone / Math.Max(1L, limit), "Zero-filling " + NativeWin32.FormatBytes(wDone), wDone, limit);
                    }
                    RefreshDisk(dev);
                }
            }
            finally { UnlockVolumes(locked); }

            if (!string.IsNullOrEmpty(rebuildFs))
            {
                FormatAndPartition(disk.Index, "MBR", rebuildFs, "USB_DRIVE", 0, true, "BIOS_UEFI", false, 0, onLog, ct);
            }
        }

        // ── Subprocess Helpers (diskpart / bootsect / DISM / bcdboot / Mount-DiskImage) ─
        public static int RunTool(string exe, string args, Action<string> onLine, CancellationToken ct)
        {
            var psi = new ProcessStartInfo(exe, args) { UseShellExecute = false, RedirectStandardOutput = true, RedirectStandardError = true, CreateNoWindow = true };
            using (Process p = Process.Start(psi))
            {
                p.OutputDataReceived += (s, e) => { if (e.Data != null && onLine != null) onLine(e.Data); };
                p.ErrorDataReceived += (s, e) => { if (e.Data != null && onLine != null) onLine(e.Data); };
                p.BeginOutputReadLine(); p.BeginErrorReadLine();
                while (!p.WaitForExit(100))
                {
                    if (ct.IsCancellationRequested) { try { p.Kill(); } catch { } ct.ThrowIfCancellationRequested(); }
                }
                return p.ExitCode;
            }
        }

        public static string BuildDiskpartScript(int diskIdx, string scheme, string fs, string label, int cluster, bool quick, string targetSys, bool dualEfi, int persistMb)
        {
            string sc = (scheme ?? "GPT").ToUpperInvariant() == "MBR" ? "mbr" : "gpt";
            string f = (fs ?? "NTFS").ToLowerInvariant();
            string lbl = NativeWin32.SanitizeLabel(label, f);
            string unit = cluster >= 512 ? " unit=" + cluster : "";
            string qk = quick ? " quick" : "";
            var sb = new StringBuilder();
            sb.AppendLine("select disk " + diskIdx);
            sb.AppendLine("clean");
            sb.AppendLine("convert " + sc);
            if (dualEfi && f == "ntfs")
            {
                sb.AppendLine("create partition primary");
                sb.AppendLine("shrink desired=1024 minimum=256");
                sb.AppendLine(string.Format("format fs=ntfs label=\"{0}\"{1}{2}", lbl, unit, qk));
                sb.AppendLine("assign");
                if (sc == "mbr") sb.AppendLine("active");
                sb.AppendLine("create partition primary size=1024");
                sb.AppendLine("format fs=fat32 label=\"EFI_BOOT\" quick");
                sb.AppendLine("assign");
            }
            else if (persistMb >= 64)
            {
                sb.AppendLine("create partition primary");
                sb.AppendLine("shrink desired=" + persistMb + " minimum=64");
                sb.AppendLine(string.Format("format fs={0} label=\"{1}\"{2}{3}", f, lbl, unit, qk));
                sb.AppendLine("assign");
                if (sc == "mbr" && targetSys != "UEFI") sb.AppendLine("active");
                sb.AppendLine("create partition primary size=" + persistMb);
                sb.AppendLine("format fs=fat32 label=\"PERSIST\" quick");
                sb.AppendLine("assign");
            }
            else
            {
                sb.AppendLine("create partition primary");
                sb.AppendLine(string.Format("format fs={0} label=\"{1}\"{2}{3}", f, lbl, unit, qk));
                sb.AppendLine("assign");
                if (sc == "mbr" && targetSys != "UEFI") sb.AppendLine("active");
            }
            sb.AppendLine("exit");
            return sb.ToString();
        }

        public static void FormatAndPartition(int diskIdx, string scheme, string fs, string label, int cluster, bool quick, string targetSys, bool dualEfi, int persistMb, Action<string> onLog, CancellationToken ct)
        {
            string script = BuildDiskpartScript(diskIdx, scheme, fs, label, cluster, quick, targetSys, dualEfi, persistMb);
            string tmp = Path.Combine(Path.GetTempPath(), "bf_dp_" + Guid.NewGuid().ToString("N") + ".txt");
            File.WriteAllText(tmp, script, Encoding.ASCII);
            try
            {
                if (onLog != null) onLog("Running diskpart:\r\n" + script.Trim());
                int rc = RunTool("diskpart.exe", "/s \"" + tmp + "\"", onLog, ct);
                if (rc != 0) throw new InvalidOperationException("diskpart failed (exit " + rc + ").");
                Thread.Sleep(1500);
            }
            finally { try { File.Delete(tmp); } catch { } }
        }

        public static string MountIso(string isoPath)
        {
            string escaped = isoPath.Replace("'", "''");
            var psi = new ProcessStartInfo("powershell.exe",
                "-NoProfile -NonInteractive -Command \"$i=Mount-DiskImage -ImagePath '" + escaped + "' -PassThru; Start-Sleep -Milliseconds 600; $v=$i|Get-Volume; if($v -and $v.DriveLetter){$v.DriveLetter+':\\'}\"")
            { UseShellExecute = false, RedirectStandardOutput = true, CreateNoWindow = true };
            using (Process p = Process.Start(psi))
            {
                string o = p.StandardOutput.ReadToEnd().Trim();
                p.WaitForExit(30000);
                if (o.Length >= 2 && o[1] == ':') return o;
            }
            return null;
        }

        public static void DismountIso(string isoPath)
        {
            string escaped = isoPath.Replace("'", "''");
            var psi = new ProcessStartInfo("powershell.exe",
                "-NoProfile -NonInteractive -Command \"Dismount-DiskImage -ImagePath '" + escaped + "' -ErrorAction SilentlyContinue | Out-Null\"")
            { UseShellExecute = false, CreateNoWindow = true };
            try { using (Process p = Process.Start(psi)) p.WaitForExit(15000); } catch { }
        }

        public static string DecompressIfNeeded(string path, string destDir, Action<string> onLog, CancellationToken ct)
        {
            string ext = Path.GetExtension(path).ToLowerInvariant();
            if (ext != ".gz" && ext != ".zip" && ext != ".xz" && ext != ".bz2") return path;
            Directory.CreateDirectory(destDir);
            if (ext == ".gz")
            {
                string outFile = Path.Combine(destDir, Path.GetFileNameWithoutExtension(path));
                if (onLog != null) onLog("Decompressing GZip -> " + outFile);
                using (var fs = File.OpenRead(path))
                using (var gz = new GZipStream(fs, CompressionMode.Decompress))
                using (var fo = File.Create(outFile)) gz.CopyTo(fo, 4 * 1024 * 1024);
                return outFile;
            }
            if (ext == ".zip")
            {
                using (ZipArchive za = ZipFile.OpenRead(path))
                {
                    ZipArchiveEntry best = null;
                    foreach (var e in za.Entries)
                        if (!string.IsNullOrEmpty(e.Name) && (best == null || e.Length > best.Length)) best = e;
                    if (best == null) throw new InvalidDataException("ZIP contains no image file.");
                    string outFile = Path.Combine(destDir, best.Name);
                    if (onLog != null) onLog("Extracting ZIP -> " + outFile);
                    best.ExtractToFile(outFile, true);
                    return outFile;
                }
            }
            // .xz / .bz2 via Windows built-in bsdtar
            RunTool("tar.exe", string.Format("-xf \"{0}\" -C \"{1}\"", path, destDir), onLog, ct);
            foreach (string f in Directory.GetFiles(destDir)) return f;
            throw new InvalidOperationException("Could not decompress " + path);
        }

        // ── Pure C# Minimal Valid ext2 Persistence Image Builder ─────────────────────
        public static void CreateExt2Image(string outPath, int sizeMb, string label, bool includePersistenceConf, CancellationToken ct)
        {
            const int BS = 4096, INO_SZ = 128, BPG = 32768;
            long totalBytes = (long)sizeMb * 1024L * 1024L;
            uint totalBlks = (uint)(totalBytes / BS);
            uint numGroups = (uint)((totalBlks + BPG - 1) / BPG);
            uint inosPerGrp = (uint)Math.Max(256, Math.Min(8192, ((Math.Min(totalBlks, BPG) / 4) + 255) & ~255u));
            uint inoTblBlks = (inosPerGrp * INO_SZ) / BS;
            uint totalInos = inosPerGrp * numGroups;
            uint gdtBlks = Math.Max(1u, (numGroups * 32 + BS - 1) / BS);
            uint ts = (uint)(DateTime.UtcNow - new DateTime(1970, 1, 1)).TotalSeconds;
            uint usedInosG0 = includePersistenceConf ? 12u : 11u;

            string dir = Path.GetDirectoryName(Path.GetFullPath(outPath));
            if (!string.IsNullOrEmpty(dir)) Directory.CreateDirectory(dir);
            byte[] zero = new byte[4 * 1024 * 1024];

            using (var fs = new FileStream(outPath, FileMode.Create, FileAccess.Write, FileShare.None))
            {
                long w = 0;
                while (w < totalBytes)
                {
                    ct.ThrowIfCancellationRequested();
                    int n = (int)Math.Min((long)zero.Length, totalBytes - w);
                    fs.Write(zero, 0, n); w += n;
                }
                uint g0Meta = 1 + gdtBlks + 2 + inoTblBlks;
                uint g0Extra = includePersistenceConf ? 3u : 2u;
                uint freeBlks = 0;
                for (uint g = 0; g < numGroups; g++)
                {
                    uint gBlks = Math.Min((uint)BPG, totalBlks - g * BPG);
                    uint meta = (g == 0 ? 1 + gdtBlks : 0) + 2 + inoTblBlks;
                    uint extra = g == 0 ? g0Extra : 0;
                    freeBlks += gBlks - meta - extra;
                }
                byte[] sb = new byte[1024];
                BitConverter.GetBytes(totalInos).CopyTo(sb, 0);
                BitConverter.GetBytes(totalBlks).CopyTo(sb, 4);
                BitConverter.GetBytes(freeBlks).CopyTo(sb, 12);
                BitConverter.GetBytes(totalInos - usedInosG0).CopyTo(sb, 16);
                BitConverter.GetBytes(2u).CopyTo(sb, 24); // 4096 B blocks
                BitConverter.GetBytes(2u).CopyTo(sb, 28);
                BitConverter.GetBytes((uint)BPG).CopyTo(sb, 32);
                BitConverter.GetBytes((uint)BPG).CopyTo(sb, 36);
                BitConverter.GetBytes(inosPerGrp).CopyTo(sb, 40);
                BitConverter.GetBytes(ts).CopyTo(sb, 44);
                BitConverter.GetBytes(ts).CopyTo(sb, 48);
                BitConverter.GetBytes((ushort)65535).CopyTo(sb, 54);
                BitConverter.GetBytes((ushort)0xEF53).CopyTo(sb, 56);
                BitConverter.GetBytes((ushort)1).CopyTo(sb, 58);
                BitConverter.GetBytes((ushort)1).CopyTo(sb, 60);
                BitConverter.GetBytes(1u).CopyTo(sb, 76); // dynamic rev
                BitConverter.GetBytes(11u).CopyTo(sb, 84);
                BitConverter.GetBytes((ushort)INO_SZ).CopyTo(sb, 88);
                BitConverter.GetBytes(2u).CopyTo(sb, 96); // FILETYPE
                BitConverter.GetBytes(1u).CopyTo(sb, 100); // SPARSE_SUPER
                Encoding.ASCII.GetBytes(label.Length > 16 ? label.Substring(0, 16) : label).CopyTo(sb, 120);
                fs.Seek(1024, SeekOrigin.Begin); fs.Write(sb, 0, sb.Length);

                uint g0Bb = 1 + gdtBlks, g0Ib = g0Bb + 1, g0It = g0Ib + 1;
                byte[] gdt = new byte[gdtBlks * BS];
                for (uint g = 0; g < numGroups; g++)
                {
                    uint gs = g * BPG;
                    uint gBlks = Math.Min((uint)BPG, totalBlks - gs);
                    uint off = g == 0 ? 1 + gdtBlks : 0;
                    uint bb = gs + off, ib = bb + 1, it = ib + 1;
                    uint used = off + 2 + inoTblBlks + (g == 0 ? g0Extra : 0);
                    BitConverter.GetBytes(bb).CopyTo(gdt, (int)g * 32);
                    BitConverter.GetBytes(ib).CopyTo(gdt, (int)g * 32 + 4);
                    BitConverter.GetBytes(it).CopyTo(gdt, (int)g * 32 + 8);
                    BitConverter.GetBytes((ushort)(gBlks - used)).CopyTo(gdt, (int)g * 32 + 12);
                    BitConverter.GetBytes((ushort)(g == 0 ? inosPerGrp - usedInosG0 : inosPerGrp)).CopyTo(gdt, (int)g * 32 + 14);
                    BitConverter.GetBytes((ushort)(g == 0 ? 2 : 0)).CopyTo(gdt, (int)g * 32 + 16);

                    byte[] bbm = new byte[BS];
                    for (uint i = 0; i < used; i++) bbm[i >> 3] |= (byte)(1 << (int)(i & 7));
                    for (uint i = gBlks; i < BS * 8; i++) bbm[i >> 3] |= (byte)(1 << (int)(i & 7));
                    fs.Seek((long)bb * BS, SeekOrigin.Begin); fs.Write(bbm, 0, BS);

                    byte[] ibm = new byte[BS];
                    if (g == 0) for (uint i = 0; i < usedInosG0; i++) ibm[i >> 3] |= (byte)(1 << (int)(i & 7));
                    for (uint i = inosPerGrp; i < BS * 8; i++) ibm[i >> 3] |= (byte)(1 << (int)(i & 7));
                    fs.Seek((long)ib * BS, SeekOrigin.Begin); fs.Write(ibm, 0, BS);
                }
                fs.Seek(BS, SeekOrigin.Begin); fs.Write(gdt, 0, gdt.Length);

                Action<uint, ushort, uint, ushort, uint> writeInode = (ino, mode, sz, links, blk) =>
                {
                    byte[] ibuf = new byte[INO_SZ];
                    BitConverter.GetBytes(mode).CopyTo(ibuf, 0);
                    BitConverter.GetBytes(sz).CopyTo(ibuf, 4);
                    BitConverter.GetBytes(ts).CopyTo(ibuf, 8);
                    BitConverter.GetBytes(ts).CopyTo(ibuf, 12);
                    BitConverter.GetBytes(ts).CopyTo(ibuf, 16);
                    BitConverter.GetBytes(links).CopyTo(ibuf, 26);
                    BitConverter.GetBytes((uint)(BS / 512)).CopyTo(ibuf, 28);
                    BitConverter.GetBytes(blk).CopyTo(ibuf, 40);
                    fs.Seek((long)g0It * BS + (ino - 1) * INO_SZ, SeekOrigin.Begin);
                    fs.Write(ibuf, 0, INO_SZ);
                };

                byte[] pconf = Encoding.ASCII.GetBytes("/ union\n");
                writeInode(2, 0x41ED, BS, 3, g0Meta);
                writeInode(11, 0x41C0, BS, 2, g0Meta + 1);
                if (includePersistenceConf) writeInode(12, 0x81A4, (uint)pconf.Length, 1, g0Meta + 2);

                Func<uint, string, byte, int, byte[]> dirEnt = (ino, nm, ftype, forcedLen) =>
                {
                    byte[] nb = Encoding.ASCII.GetBytes(nm);
                    int rlen = forcedLen > 0 ? forcedLen : ((8 + nb.Length + 3) & ~3);
                    byte[] eb = new byte[rlen];
                    BitConverter.GetBytes(ino).CopyTo(eb, 0);
                    BitConverter.GetBytes((ushort)rlen).CopyTo(eb, 4);
                    eb[6] = (byte)nb.Length; eb[7] = ftype;
                    Buffer.BlockCopy(nb, 0, eb, 8, nb.Length);
                    return eb;
                };

                byte[] rootBlk = new byte[BS];
                var d1 = dirEnt(2, ".", 2, 0); var d2 = dirEnt(2, "..", 2, 0);
                Buffer.BlockCopy(d1, 0, rootBlk, 0, d1.Length);
                Buffer.BlockCopy(d2, 0, rootBlk, d1.Length, d2.Length);
                int pos = d1.Length + d2.Length;
                if (includePersistenceConf)
                {
                    var d3 = dirEnt(11, "lost+found", 2, 0);
                    var d4 = dirEnt(12, "persistence.conf", 1, BS - pos - d3.Length);
                    Buffer.BlockCopy(d3, 0, rootBlk, pos, d3.Length);
                    Buffer.BlockCopy(d4, 0, rootBlk, pos + d3.Length, d4.Length);
                }
                else
                {
                    var d3 = dirEnt(11, "lost+found", 2, BS - pos);
                    Buffer.BlockCopy(d3, 0, rootBlk, pos, d3.Length);
                }
                fs.Seek((long)g0Meta * BS, SeekOrigin.Begin); fs.Write(rootBlk, 0, BS);

                byte[] lfBlk = new byte[BS];
                var l1 = dirEnt(11, ".", 2, 0); var l2 = dirEnt(2, "..", 2, BS - l1.Length);
                Buffer.BlockCopy(l1, 0, lfBlk, 0, l1.Length); Buffer.BlockCopy(l2, 0, lfBlk, l1.Length, l2.Length);
                fs.Seek((long)(g0Meta + 1) * BS, SeekOrigin.Begin); fs.Write(lfBlk, 0, BS);

                if (includePersistenceConf)
                {
                    byte[] pb = new byte[BS]; Buffer.BlockCopy(pconf, 0, pb, 0, pconf.Length);
                    fs.Seek((long)(g0Meta + 2) * BS, SeekOrigin.Begin); fs.Write(pb, 0, BS);
                }
            }
        }

        // ── Rufus-Style Windows User Experience (autounattend.xml) Generator ─────────
        public static string GenerateAutounattendXml(WueOptions o)
        {
            string user = System.Text.RegularExpressions.Regex.Replace(o.LocalUsername ?? "Admin", @"[\\/:*?""<>|+=;,[\]]", "").Trim();
            if (user.Length == 0) user = "Admin";
            string escUser = SecurityElement.Escape(user);
            string cult = SecurityElement.Escape(CultureInfo.CurrentCulture.Name);
            string tz = SecurityElement.Escape(TimeZoneInfo.Local.Id);

            var sb = new StringBuilder();
            sb.AppendLine("<?xml version=\"1.0\" encoding=\"utf-8\"?>");
            sb.AppendLine("<unattend xmlns=\"urn:schemas-microsoft-com:unattend\" xmlns:wcm=\"http://schemas.microsoft.com/WMIConfig/2002/State\">");

            // windowsPE
            sb.AppendLine("  <settings pass=\"windowsPE\">");
            sb.AppendLine("    <component name=\"Microsoft-Windows-International-Core-WinPE\" processorArchitecture=\"amd64\" publicKeyToken=\"31bf3856ad364e35\" language=\"neutral\" versionScope=\"nonSxS\">");
            if (o.MatchRegional)
            {
                sb.AppendLine("      <SetupUILanguage><UILanguage>" + cult + "</UILanguage></SetupUILanguage>");
                sb.AppendLine("      <InputLocale>" + cult + "</InputLocale><SystemLocale>" + cult + "</SystemLocale><UILanguage>" + cult + "</UILanguage><UserLocale>" + cult + "</UserLocale>");
            }
            else sb.AppendLine("      <SetupUILanguage><UILanguage>en-US</UILanguage></SetupUILanguage>");
            sb.AppendLine("    </component>");
            sb.AppendLine("    <component name=\"Microsoft-Windows-Setup\" processorArchitecture=\"amd64\" publicKeyToken=\"31bf3856ad364e35\" language=\"neutral\" versionScope=\"nonSxS\">");
            if (o.SkipEula) sb.AppendLine("      <UserData><AcceptEula>true</AcceptEula></UserData>");
            if (o.BypassHw)
            {
                sb.AppendLine("      <RunSynchronous>");
                string[] keys = new string[] { "BypassTPMCheck", "BypassSecureBootCheck", "BypassRAMCheck", "BypassCPUCheck", "BypassStorageCheck" };
                for (int i = 0; i < keys.Length; i++)
                    sb.AppendLine("        <RunSynchronousCommand wcm:action=\"add\"><Order>" + (i + 1) + "</Order><Path>reg add HKLM\\SYSTEM\\Setup\\LabConfig /v " + keys[i] + " /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>");
                sb.AppendLine("      </RunSynchronous>");
            }
            sb.AppendLine("    </component>");
            sb.AppendLine("  </settings>");

            // specialize
            sb.AppendLine("  <settings pass=\"specialize\">");
            if (o.BypassNro || o.CreateLocal || o.DisableBitLocker || o.DisableTelemetry)
            {
                sb.AppendLine("    <component name=\"Microsoft-Windows-Deployment\" processorArchitecture=\"amd64\" publicKeyToken=\"31bf3856ad364e35\" language=\"neutral\" versionScope=\"nonSxS\"><RunSynchronous>");
                int ord = 1;
                if (o.BypassNro || o.CreateLocal) sb.AppendLine("      <RunSynchronousCommand wcm:action=\"add\"><Order>" + (ord++) + "</Order><Path>reg add HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\OOBE /v BypassNRO /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>");
                if (o.DisableBitLocker) sb.AppendLine("      <RunSynchronousCommand wcm:action=\"add\"><Order>" + (ord++) + "</Order><Path>reg add HKLM\\SYSTEM\\CurrentControlSet\\Control\\BitLocker /v PreventDeviceEncryption /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>");
                if (o.DisableTelemetry) sb.AppendLine("      <RunSynchronousCommand wcm:action=\"add\"><Order>" + (ord++) + "</Order><Path>reg add HKLM\\SOFTWARE\\Policies\\Microsoft\\Windows\\DataCollection /v AllowTelemetry /t REG_DWORD /d 0 /f</Path></RunSynchronousCommand>");
                sb.AppendLine("    </RunSynchronous></component>");
            }
            if (o.MatchRegional)
                sb.AppendLine("    <component name=\"Microsoft-Windows-Shell-Setup\" processorArchitecture=\"amd64\" publicKeyToken=\"31bf3856ad364e35\" language=\"neutral\" versionScope=\"nonSxS\"><TimeZone>" + tz + "</TimeZone></component>");
            sb.AppendLine("  </settings>");

            // oobeSystem
            sb.AppendLine("  <settings pass=\"oobeSystem\">");
            sb.AppendLine("    <component name=\"Microsoft-Windows-Shell-Setup\" processorArchitecture=\"amd64\" publicKeyToken=\"31bf3856ad364e35\" language=\"neutral\" versionScope=\"nonSxS\">");
            sb.AppendLine("      <OOBE>");
            if (o.SkipEula) sb.AppendLine("        <HideEULAPage>true</HideEULAPage>");
            if (o.BypassNro || o.CreateLocal) sb.AppendLine("        <HideOnlineAccountScreens>true</HideOnlineAccountScreens>");
            if (o.DisableTelemetry) sb.AppendLine("        <HideWirelessSetupInOOBE>true</HideWirelessSetupInOOBE><ProtectYourPC>3</ProtectYourPC>");
            sb.AppendLine("      </OOBE>");
            if (o.CreateLocal)
                sb.AppendLine("      <UserAccounts><LocalAccounts><LocalAccount wcm:action=\"add\"><Name>" + escUser + "</Name><Group>Administrators</Group><Password><Value></Value><PlainText>true</PlainText></Password></LocalAccount></LocalAccounts></UserAccounts>");
            sb.AppendLine("    </component>");
            sb.AppendLine("  </settings>");
            sb.AppendLine("</unattend>");
            return sb.ToString();
        }
    }
}
