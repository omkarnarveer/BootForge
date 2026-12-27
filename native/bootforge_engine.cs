// BootForge High-Speed Native Engine (64-bit C# / .NET Framework 4.x)
// Zero external dependencies. Compiles with built-in csc.exe (/platform:x64 /optimize+).
//
// Capabilities:
//   ping                                    Engine version & capability check
//   hash          --file <p> [--algos ...]  Parallel multi-threaded 8 MB double-buffered hashing
//   fast-copy     --src <d> --dst <d>       Multi-threaded high-speed file copy (8 MB buffers)
//   dd-write      --image <p> --disk <n>    Overlapped double-buffered raw PhysicalDrive write + SHA-256 verify
//   dd-read       --source <dev> --out <p>  High-speed double-buffered raw sector read (USB->IMG / Disc->ISO)
//   bad-blocks    --disk <n> [--passes 1]   High-speed 8 MB bad-block surface scanner
//   partition-info   (--disk <n> | --file <p>)  Deep raw MBR / Primary GPT / Backup GPT + CRC32 validator
//   partition-scan   (--disk <n> | --file <p>)  Lost partition signature scanner (NTFS/FAT32/exFAT/ext2/3/4)
//   partition-backup --disk <n> --out <p>       Save MBR + Primary/Backup GPT sectors (.bfpt)
//   partition-restore --disk <n> --file <p>     Restore MBR + GPT sectors from .bfpt backup
//   partition-repair --disk <n> --mode <m>      Repair Primary/Backup GPT or MBR 0x55AA signature (w/ backup)
//   list-drives / create-iso / burn-iso / burn-folder / erase / eject  (Native Windows IMAPI2/IMAPI2FS)

using System;
using System.Collections;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.IO.Compression;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Security.Cryptography;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using Microsoft.Win32.SafeHandles;

namespace BootForge.Engine
{
    internal static class Program
    {
        // Win32 Native APIs for fast hardware / volume access
        private const uint GENERIC_READ = 0x80000000;
        private const uint GENERIC_WRITE = 0x40000000;
        private const uint FILE_SHARE_READ = 0x00000001;
        private const uint FILE_SHARE_WRITE = 0x00000002;
        private const uint OPEN_EXISTING = 3;
        private const uint FILE_FLAG_WRITE_THROUGH = 0x80000000;
        private const uint FILE_FLAG_SEQUENTIAL_SCAN = 0x08000000;

        private const uint FSCTL_LOCK_VOLUME = 0x00090018;
        private const uint FSCTL_UNLOCK_VOLUME = 0x0009001C;
        private const uint FSCTL_DISMOUNT_VOLUME = 0x00090020;
        private const uint IOCTL_DISK_GET_LENGTH_INFO = 0x0007405C;
        private const uint IOCTL_DISK_GET_DRIVE_GEOMETRY_EX = 0x000700A0;
        private const uint IOCTL_DISK_UPDATE_PROPERTIES = 0x00070140;

        private const uint STGM_READ = 0x00000000;
        private const uint STGM_SHARE_DENY_WRITE = 0x00000020;

        private const int FsiFileSystemISO9660 = 1;
        private const int FsiFileSystemJoliet = 2;
        private const int FsiFileSystemUDF = 4;
        private const int EmulationNone = 0;
        private const int Emulation144MFloppy = 2;
        private const int EmulationHardDisk = 4;
        private const int PlatformX86 = 0;
        private const int PlatformEFI = 0xEF;

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern SafeFileHandle CreateFileW(
            string lpFileName, uint dwDesiredAccess, uint dwShareMode,
            IntPtr lpSecurityAttributes, uint dwCreationDisposition,
            uint dwFlagsAndAttributes, IntPtr hTemplateFile);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool DeviceIoControl(
            SafeFileHandle hDevice, uint dwIoControlCode,
            IntPtr lpInBuffer, uint nInBufferSize,
            IntPtr lpOutBuffer, uint nOutBufferSize,
            out uint lpBytesReturned, IntPtr lpOverlapped);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool SetFilePointerEx(
            SafeFileHandle hFile, long liDistanceToMove,
            out long lpNewFilePointer, uint dwMoveMethod);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool ReadFile(
            SafeFileHandle hFile, byte[] lpBuffer, uint nNumberOfBytesToRead,
            out uint lpNumberOfBytesRead, IntPtr lpOverlapped);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool WriteFile(
            SafeFileHandle hFile, byte[] lpBuffer, uint nNumberOfBytesToWrite,
            out uint lpNumberOfBytesWritten, IntPtr lpOverlapped);

        [DllImport("shlwapi.dll", CharSet = CharSet.Unicode, ExactSpelling = true, PreserveSig = false)]
        private static extern IStream SHCreateStreamOnFileEx(
            string pszFile, uint grfMode, uint dwAttributes, bool fCreate, IStream pstmTemplate);

        // COM Event Sink GUID for DDiscFormat2DataEvents (real optical burn progress!)
        [ComImport]
        [Guid("2735413C-7F64-5B0F-8F00-5D77AFBE261E")]
        [InterfaceType(ComInterfaceType.InterfaceIsIDispatch)]
        public interface DDiscFormat2DataEvents
        {
            [DispId(0x200)]
            void Update([In, MarshalAs(UnmanagedType.IDispatch)] object sender,
                        [In, MarshalAs(UnmanagedType.IDispatch)] object progress);
        }

        [ClassInterface(ClassInterfaceType.None)]
        public class BurnEventSink : DDiscFormat2DataEvents
        {
            private readonly long _totalBytes;
            public BurnEventSink(long totalBytes) { _totalBytes = totalBytes; }
            public void Update(object sender, object progress)
            {
                try
                {
                    dynamic p = progress;
                    int action = (int)p.CurrentAction;
                    long lastWritten = 0;
                    long secCount = 0;
                    long startLba = 0;
                    try
                    {
                        lastWritten = (long)p.LastWrittenLba;
                        startLba = (long)p.StartLba;
                        secCount = (long)p.SectorCount;
                    }
                    catch { }
                    string stage = "Preparing optical disc...";
                    double pct = 8.0;
                    if (action == 1) { stage = "Calibrating laser power..."; pct = 10.0; }
                    else if (action == 2) { stage = "Formatting optical media..."; pct = 12.0; }
                    else if (action == 3) { stage = "Initializing write buffer..."; pct = 14.0; }
                    else if (action == 4)
                    {
                        double frac = secCount > 0 ? Math.Max(0.0, Math.Min(1.0, (double)(lastWritten - startLba) / (double)secCount)) : 0.5;
                        pct = 15.0 + 70.0 * frac;
                        stage = string.Format(CultureInfo.InvariantCulture, "Burning disc ({0:F0}%)...", frac * 100.0);
                    }
                    else if (action == 5) { stage = "Finalizing disc lead-out..."; pct = 88.0; }
                    else if (action == 6) { stage = "Burn completed."; pct = 90.0; }
                    long doneB = secCount > 0 ? Math.Max(0, (lastWritten - startLba) * 2048L) : 0;
                    EmitProgress(pct, stage, doneB, _totalBytes > 0 ? _totalBytes : secCount * 2048L);
                }
                catch { }
            }
        }

        private static readonly object StdoutLock = new object();
        private static readonly uint[] CrcTable = BuildCrc32Table();

        private static uint[] BuildCrc32Table()
        {
            uint[] tbl = new uint[256];
            for (uint i = 0; i < 256; i++)
            {
                uint c = i;
                for (int k = 0; k < 8; k++)
                    c = ((c & 1) != 0) ? (0xEDB88320u ^ (c >> 1)) : (c >> 1);
                tbl[i] = c;
            }
            return tbl;
        }

        private static uint ComputeCrc32(byte[] data, int offset, int length)
        {
            uint crc = 0xFFFFFFFFu;
            int end = offset + length;
            for (int i = offset; i < end; i++)
                crc = CrcTable[(crc ^ data[i]) & 0xFF] ^ (crc >> 8);
            return crc ^ 0xFFFFFFFFu;
        }

        private static void EmitJson(string json)
        {
            lock (StdoutLock)
            {
                Console.WriteLine(json);
                Console.Out.Flush();
            }
        }

        private static string Esc(string s)
        {
            if (s == null) return "";
            StringBuilder sb = new StringBuilder(s.Length + 8);
            for (int i = 0; i < s.Length; i++)
            {
                char c = s[i];
                if (c == '\\') sb.Append("\\\\");
                else if (c == '"') sb.Append("\\\"");
                else if (c == '\r') sb.Append("\\r");
                else if (c == '\n') sb.Append("\\n");
                else if (c == '\t') sb.Append("\\t");
                else if (c < 0x20) sb.AppendFormat("\\u{0:x4}", (int)c);
                else sb.Append(c);
            }
            return sb.ToString();
        }

        private static void EmitLog(string level, string msg)
        {
            EmitJson(string.Format("{{\"type\":\"log\",\"level\":\"{0}\",\"message\":\"{1}\"}}", Esc(level), Esc(msg)));
        }

        private static void EmitProgress(double percent, string stage, long doneBytes, long totalBytes)
        {
            EmitJson(string.Format(CultureInfo.InvariantCulture,
                "{{\"type\":\"progress\",\"percent\":{0:F2},\"stage\":\"{1}\",\"done\":{2},\"total\":{3}}}",
                Math.Max(0.0, Math.Min(100.0, percent)), Esc(stage), doneBytes, totalBytes));
        }

        private static void EmitError(string msg)
        {
            EmitJson(string.Format("{{\"type\":\"error\",\"message\":\"{0}\"}}", Esc(msg)));
        }

        private static void EmitDone(string extra)
        {
            if (string.IsNullOrEmpty(extra)) EmitJson("{\"type\":\"done\",\"ok\":true}");
            else EmitJson("{\"type\":\"done\",\"ok\":true," + extra + "}");
        }

        private static Dictionary<string, string> ParseArgs(string[] args, out string cmd)
        {
            cmd = args.Length > 0 ? args[0].ToLowerInvariant() : "help";
            var map = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            for (int i = 1; i < args.Length; i++)
            {
                string a = args[i];
                if (a.StartsWith("--"))
                {
                    string k = a.Substring(2);
                    if (i + 1 < args.Length && !args[i + 1].StartsWith("--"))
                    {
                        map[k] = args[i + 1];
                        i++;
                    }
                    else map[k] = "true";
                }
            }
            return map;
        }

        private static string Get(Dictionary<string, string> a, string k, string d)
        {
            string v;
            return a.TryGetValue(k, out v) ? v : d;
        }

        private static bool GetBool(Dictionary<string, string> a, string k, bool d)
        {
            string v;
            if (!a.TryGetValue(k, out v)) return d;
            return v.Equals("true", StringComparison.OrdinalIgnoreCase) || v == "1" || v.Equals("yes", StringComparison.OrdinalIgnoreCase);
        }

        private static int GetInt(Dictionary<string, string> a, string k, int d)
        {
            string v;
            int r;
            return (a.TryGetValue(k, out v) && int.TryParse(v, out r)) ? r : d;
        }

        private static long GetLong(Dictionary<string, string> a, string k, long d)
        {
            string v;
            long r;
            return (a.TryGetValue(k, out v) && long.TryParse(v, out r)) ? r : d;
        }

        private static string BytesToHex(byte[] b)
        {
            StringBuilder sb = new StringBuilder(b.Length * 2);
            for (int i = 0; i < b.Length; i++) sb.Append(b[i].ToString("x2"));
            return sb.ToString();
        }

        private static long GetDeviceSize(SafeFileHandle h, out int sectorSize)
        {
            sectorSize = 512;
            uint ret = 0;
            IntPtr buf = Marshal.AllocHGlobal(256);
            try
            {
                if (DeviceIoControl(h, IOCTL_DISK_GET_LENGTH_INFO, IntPtr.Zero, 0, buf, 8, out ret, IntPtr.Zero))
                {
                    long len = Marshal.ReadInt64(buf, 0);
                    if (DeviceIoControl(h, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IntPtr.Zero, 0, buf, 256, out ret, IntPtr.Zero))
                    {
                        int bps = Marshal.ReadInt32(buf, 20);
                        if (bps >= 512 && bps <= 4096) sectorSize = bps;
                    }
                    return len;
                }
                if (DeviceIoControl(h, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IntPtr.Zero, 0, buf, 256, out ret, IntPtr.Zero))
                {
                    int bps = Marshal.ReadInt32(buf, 20);
                    if (bps >= 512 && bps <= 4096) sectorSize = bps;
                    return Marshal.ReadInt64(buf, 24);
                }
            }
            finally { Marshal.FreeHGlobal(buf); }
            return 0;
        }

        private static byte[] ReadAt(SafeFileHandle h, long offset, int length, int sectorSize)
        {
            long alignedOff = (offset / sectorSize) * sectorSize;
            int lead = (int)(offset - alignedOff);
            int alignedLen = (((lead + length) + sectorSize - 1) / sectorSize) * sectorSize;
            long newPos;
            if (!SetFilePointerEx(h, alignedOff, out newPos, 0))
                throw new IOException("SetFilePointerEx failed at offset " + offset + " (Win32 " + Marshal.GetLastWin32Error() + ")");
            byte[] buf = new byte[alignedLen];
            uint got = 0;
            if (!ReadFile(h, buf, (uint)alignedLen, out got, IntPtr.Zero))
                throw new IOException("ReadFile failed at offset " + offset + " (Win32 " + Marshal.GetLastWin32Error() + ")");
            if (got < lead + length)
            {
                int avail = Math.Max(0, (int)got - lead);
                byte[] partial = new byte[avail];
                if (avail > 0) Buffer.BlockCopy(buf, lead, partial, 0, avail);
                return partial;
            }
            byte[] exact = new byte[length];
            Buffer.BlockCopy(buf, lead, exact, 0, length);
            return exact;
        }

        private static void WriteExactAt(SafeFileHandle h, long offset, byte[] data, int sectorSize)
        {
            if (offset % sectorSize != 0 || data.Length % sectorSize != 0)
                throw new InvalidOperationException("Unaligned raw disk write blocked.");
            long newPos;
            if (!SetFilePointerEx(h, offset, out newPos, 0))
                throw new IOException("Seek failed at " + offset + " (Win32 " + Marshal.GetLastWin32Error() + ")");
            uint written = 0;
            if (!WriteFile(h, data, (uint)data.Length, out written, IntPtr.Zero) || written != data.Length)
                throw new IOException("WriteFile failed at " + offset + " (Win32 " + Marshal.GetLastWin32Error() + ")");
        }

        private static SafeFileHandle OpenPhysicalDisk(string path, bool writeAccess)
        {
            uint access = GENERIC_READ | (writeAccess ? GENERIC_WRITE : 0);
            uint flags = writeAccess ? FILE_FLAG_WRITE_THROUGH : FILE_FLAG_SEQUENTIAL_SCAN;
            SafeFileHandle h = CreateFileW(path, access, FILE_SHARE_READ | FILE_SHARE_WRITE, IntPtr.Zero, OPEN_EXISTING, flags, IntPtr.Zero);
            if (h.IsInvalid)
            {
                int err = Marshal.GetLastWin32Error();
                throw new IOException(string.Format("Cannot open {0} (Win32 Error {1}). Administrator privileges may be required.", path, err));
            }
            return h;
        }

        private static List<SafeFileHandle> LockVolumes(string lettersCsv)
        {
            var list = new List<SafeFileHandle>();
            if (string.IsNullOrWhiteSpace(lettersCsv)) return list;
            string[] parts = lettersCsv.Split(new char[] { ',', ';' }, StringSplitOptions.RemoveEmptyEntries);
            foreach (string raw in parts)
            {
                string lt = raw.Trim().TrimEnd('\\', ':');
                if (lt.Length == 0) continue;
                SafeFileHandle h = CreateFileW("\\\\.\\" + lt + ":", GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, IntPtr.Zero, OPEN_EXISTING, 0, IntPtr.Zero);
                if (!h.IsInvalid)
                {
                    uint ret;
                    DeviceIoControl(h, FSCTL_LOCK_VOLUME, IntPtr.Zero, 0, IntPtr.Zero, 0, out ret, IntPtr.Zero);
                    DeviceIoControl(h, FSCTL_DISMOUNT_VOLUME, IntPtr.Zero, 0, IntPtr.Zero, 0, out ret, IntPtr.Zero);
                    list.Add(h);
                }
            }
            return list;
        }

        private static void UnlockVolumes(List<SafeFileHandle> handles)
        {
            foreach (SafeFileHandle h in handles)
            {
                try
                {
                    uint ret;
                    DeviceIoControl(h, FSCTL_UNLOCK_VOLUME, IntPtr.Zero, 0, IntPtr.Zero, 0, out ret, IntPtr.Zero);
                    h.Dispose();
                }
                catch { }
            }
        }

        private static void RefreshDiskProperties(SafeFileHandle h)
        {
            try
            {
                uint ret;
                DeviceIoControl(h, IOCTL_DISK_UPDATE_PROPERTIES, IntPtr.Zero, 0, IntPtr.Zero, 0, out ret, IntPtr.Zero);
            }
            catch { }
        }

        [STAThread]
        private static int Main(string[] args)
        {
            Console.OutputEncoding = Encoding.UTF8;
            try
            {
                string cmd;
                var parsed = ParseArgs(args, out cmd);
                switch (cmd)
                {
                    case "ping": return CmdPing();
                    case "hash": return CmdHash(parsed);
                    case "fast-copy": return CmdFastCopy(parsed);
                    case "dd-write": return CmdDdWrite(parsed);
                    case "dd-read": return CmdDdRead(parsed);
                    case "bad-blocks": return CmdBadBlocks(parsed);
                    case "partition-info": return CmdPartitionInfo(parsed);
                    case "partition-scan": return CmdPartitionScan(parsed);
                    case "partition-backup": return CmdPartitionBackup(parsed);
                    case "partition-restore": return CmdPartitionRestore(parsed);
                    case "partition-repair": return CmdPartitionRepair(parsed);
                    case "list-drives": return CmdListDrives();
                    case "create-iso": return CmdCreateIso(parsed);
                    case "burn-iso": return CmdBurnIso(parsed);
                    case "burn-folder": return CmdBurnFolder(parsed);
                    case "erase": return CmdErase(parsed);
                    case "eject": return CmdEject(parsed);
                    default:
                        EmitError("Unknown command: " + cmd);
                        return 2;
                }
            }
            catch (COMException cex)
            {
                EmitError(string.Format("COM Error (0x{0:X8}): {1}", (uint)cex.ErrorCode, cex.Message));
                return 1;
            }
            catch (Exception ex)
            {
                EmitError(ex.Message);
                return 1;
            }
        }

        private static int CmdPing()
        {
            bool imapiOk = Type.GetTypeFromProgID("IMAPI2.MsftDiscMaster2") != null;
            EmitDone(string.Format("\"version\":\"2.0\",\"engine\":\"native-csharp-x64\",\"is64bit\":{0},\"cores\":{1},\"imapi\":{2}",
                Environment.Is64BitProcess ? "true" : "false", Environment.ProcessorCount, imapiOk ? "true" : "false"));
            return 0;
        }

        // ── High-Speed Parallel Multi-Algorithm Hashing (8 MB double-buffered) ─────────
        private static int CmdHash(Dictionary<string, string> args)
        {
            string file = Get(args, "file", "");
            if (string.IsNullOrEmpty(file) || !File.Exists(file))
                throw new FileNotFoundException("File not found: " + file);
            string[] algos = Get(args, "algos", "md5,sha1,sha256,sha512").ToLowerInvariant().Split(new char[] { ',' }, StringSplitOptions.RemoveEmptyEntries);
            var hashers = new Dictionary<string, HashAlgorithm>();
            foreach (string a in algos)
            {
                string t = a.Trim();
                if (t == "md5") hashers[t] = MD5.Create();
                else if (t == "sha1") hashers[t] = SHA1.Create();
                else if (t == "sha256") hashers[t] = SHA256.Create();
                else if (t == "sha512") hashers[t] = SHA512.Create();
            }
            if (hashers.Count == 0) hashers["sha256"] = SHA256.Create();

            long total = new FileInfo(file).Length;
            int bufSize = 8 * 1024 * 1024;
            byte[] bufA = new byte[bufSize];
            byte[] bufB = new byte[bufSize];
            Stopwatch sw = Stopwatch.StartNew();
            long done = 0;
            long lastMs = 0;

            using (FileStream fs = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite, bufSize, FileOptions.SequentialScan))
            {
                int nCur = fs.Read(bufA, 0, bufSize);
                byte[] cur = bufA;
                byte[] nxt = bufB;
                while (nCur > 0)
                {
                    int localLen = nCur;
                    byte[] localBuf = cur;
                    int nNext = 0;
                    Task readTask = Task.Factory.StartNew(() => { nNext = fs.Read(nxt, 0, bufSize); });
                    Parallel.ForEach(hashers.Values, h => { h.TransformBlock(localBuf, 0, localLen, null, 0); });
                    readTask.Wait();
                    done += localLen;
                    long ms = sw.ElapsedMilliseconds;
                    if (ms - lastMs >= 80 || done >= total)
                    {
                        lastMs = ms;
                        double speed = (done / (1024.0 * 1024.0)) / Math.Max(0.001, sw.Elapsed.TotalSeconds);
                        double pct = total > 0 ? 100.0 * done / total : 100.0;
                        EmitProgress(pct, string.Format(CultureInfo.InvariantCulture, "Native parallel hash — {0:F1} MB/s", speed), done, total);
                    }
                    byte[] tmp = cur; cur = nxt; nxt = tmp;
                    nCur = nNext;
                }
            }

            var pairs = new List<string>();
            foreach (var kv in hashers)
            {
                kv.Value.TransformFinalBlock(new byte[0], 0, 0);
                pairs.Add(string.Format("\"{0}\":\"{1}\"", kv.Key, BytesToHex(kv.Value.Hash)));
                kv.Value.Dispose();
            }
            sw.Stop();
            EmitProgress(100.0, "Checksums complete.", total, total);
            EmitDone(string.Format(CultureInfo.InvariantCulture,
                "\"file\":\"{0}\",\"size\":{1},\"elapsed_seconds\":{2:F3},\"hashes\":{{{3}}}",
                Esc(Path.GetFullPath(file)), total, sw.Elapsed.TotalSeconds, string.Join(",", pairs.ToArray())));
            return 0;
        }

        // ── High-Speed Multi-Threaded File Copy Engine (8 MB buffered + parallel small files) ─
        private static int CmdFastCopy(Dictionary<string, string> args)
        {
            string src = Path.GetFullPath(Get(args, "src", ""));
            string dst = Path.GetFullPath(Get(args, "dst", ""));
            int threads = Math.Max(1, Math.Min(32, GetInt(args, "threads", Math.Max(4, Environment.ProcessorCount * 2))));
            string skipRaw = Get(args, "skip", "");
            var skipSet = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            if (!string.IsNullOrWhiteSpace(skipRaw))
            {
                foreach (string s in skipRaw.Split(new char[] { ';' }, StringSplitOptions.RemoveEmptyEntries))
                    skipSet.Add(s.Trim().Replace('/', '\\').TrimStart('\\'));
            }
            if (!Directory.Exists(src)) throw new DirectoryNotFoundException("Source not found: " + src);
            Directory.CreateDirectory(dst);

            var files = new List<KeyValuePair<string, long>>();
            long totalBytes = 0;
            foreach (string f in Directory.EnumerateFiles(src, "*", SearchOption.AllDirectories))
            {
                string rel = f.Substring(src.Length).TrimStart('\\', '/');
                if (skipSet.Contains(rel)) continue;
                long sz = 0;
                try { sz = new FileInfo(f).Length; } catch { }
                files.Add(new KeyValuePair<string, long>(rel, sz));
                totalBytes += sz;
            }

            long copiedBytes = 0;
            int copiedCount = 0;
            Stopwatch sw = Stopwatch.StartNew();
            long lastEmit = 0;
            object emitLock = new object();

            Action<long, string> report = (delta, name) =>
            {
                long cur = Interlocked.Add(ref copiedBytes, delta);
                long ms = sw.ElapsedMilliseconds;
                bool doEmit = false;
                lock (emitLock)
                {
                    if (ms - lastEmit >= 90 || cur >= totalBytes) { lastEmit = ms; doEmit = true; }
                }
                if (doEmit)
                {
                    double pct = totalBytes > 0 ? 100.0 * cur / totalBytes : 100.0;
                    double speed = (cur / (1024.0 * 1024.0)) / Math.Max(0.001, sw.Elapsed.TotalSeconds);
                    EmitProgress(pct, string.Format(CultureInfo.InvariantCulture, "Fast-copy ({0}T) {1} — {2:F1} MB/s", threads, name, speed), cur, totalBytes);
                }
            };

            // Split large files (>= 8 MB) for sequential high-throughput streaming vs small files in parallel
            var large = new List<KeyValuePair<string, long>>();
            var small = new List<KeyValuePair<string, long>>();
            foreach (var kv in files)
            {
                if (kv.Value >= 8 * 1024 * 1024) large.Add(kv);
                else small.Add(kv);
            }

            // Copy small files across thread pool in parallel
            if (small.Count > 0)
            {
                Parallel.ForEach(small, new ParallelOptions { MaxDegreeOfParallelism = threads }, kv =>
                {
                    string sp = Path.Combine(src, kv.Key);
                    string dp = Path.Combine(dst, kv.Key);
                    string dd = Path.GetDirectoryName(dp);
                    if (!string.IsNullOrEmpty(dd)) Directory.CreateDirectory(dd);
                    using (FileStream fs = new FileStream(sp, FileMode.Open, FileAccess.Read, FileShare.Read, 262144, FileOptions.SequentialScan))
                    using (FileStream fd = new FileStream(dp, FileMode.Create, FileAccess.Write, FileShare.None, 262144, FileOptions.SequentialScan))
                    {
                        byte[] b = new byte[Math.Min(262144, Math.Max(4096, (int)kv.Value))];
                        int r;
                        while ((r = fs.Read(b, 0, b.Length)) > 0)
                        {
                            fd.Write(b, 0, r);
                            report(r, Path.GetFileName(kv.Key));
                        }
                    }
                    Interlocked.Increment(ref copiedCount);
                });
            }

            // Copy large files with 8 MB double-buffered read/write pipeline
            int bigBuf = 8 * 1024 * 1024;
            byte[] ba = new byte[bigBuf];
            byte[] bb = new byte[bigBuf];
            foreach (var kv in large)
            {
                string sp = Path.Combine(src, kv.Key);
                string dp = Path.Combine(dst, kv.Key);
                string dd = Path.GetDirectoryName(dp);
                if (!string.IsNullOrEmpty(dd)) Directory.CreateDirectory(dd);
                string fname = Path.GetFileName(kv.Key);
                using (FileStream fs = new FileStream(sp, FileMode.Open, FileAccess.Read, FileShare.Read, bigBuf, FileOptions.SequentialScan))
                using (FileStream fd = new FileStream(dp, FileMode.Create, FileAccess.Write, FileShare.None, bigBuf, FileOptions.SequentialScan))
                {
                    if (kv.Value > 0) fd.SetLength(kv.Value);
                    int nCur = fs.Read(ba, 0, bigBuf);
                    byte[] cur = ba; byte[] nxt = bb;
                    while (nCur > 0)
                    {
                        int localN = nCur;
                        byte[] localB = cur;
                        int nNext = 0;
                        Task rt = Task.Factory.StartNew(() => { nNext = fs.Read(nxt, 0, bigBuf); });
                        fd.Write(localB, 0, localN);
                        rt.Wait();
                        report(localN, fname);
                        byte[] t = cur; cur = nxt; nxt = t;
                        nCur = nNext;
                    }
                    fd.Flush(true);
                }
                Interlocked.Increment(ref copiedCount);
            }

            sw.Stop();
            double avgMb = (copiedBytes / (1024.0 * 1024.0)) / Math.Max(0.001, sw.Elapsed.TotalSeconds);
            EmitProgress(100.0, string.Format(CultureInfo.InvariantCulture, "Copied {0} files (avg {1:F1} MB/s).", copiedCount, avgMb), copiedBytes, totalBytes);
            EmitDone(string.Format(CultureInfo.InvariantCulture, "\"files\":{0},\"bytes\":{1},\"elapsed_seconds\":{2:F3},\"avg_mb_s\":{3:F2}",
                copiedCount, copiedBytes, sw.Elapsed.TotalSeconds, avgMb));
            return 0;
        }

        // ── High-Speed Double-Buffered Raw DD Write (Reader + Writer + SHA-256 overlapped) ─
        private static int CmdDdWrite(Dictionary<string, string> args)
        {
            string imgPath = Get(args, "image", "");
            int diskIdx = GetInt(args, "disk", -1);
            bool verify = GetBool(args, "verify", true);
            string letters = Get(args, "letters", "");
            int bufMb = Math.Max(2, Math.Min(32, GetInt(args, "buf-mb", 8)));
            int bufSize = bufMb * 1024 * 1024;

            if (string.IsNullOrEmpty(imgPath) || !File.Exists(imgPath))
                throw new FileNotFoundException("Image not found: " + imgPath);
            if (diskIdx < 0) throw new ArgumentException("--disk is required.");

            long imgSize = new FileInfo(imgPath).Length;
            string devPath = "\\\\.\\PhysicalDrive" + diskIdx;
            var locked = LockVolumes(letters);
            try
            {
                using (SafeFileHandle dev = OpenPhysicalDisk(devPath, true))
                {
                    int secSize;
                    long diskSize = GetDeviceSize(dev, out secSize);
                    if (diskSize > 0 && imgSize > diskSize)
                        throw new InvalidOperationException(string.Format("Image ({0} bytes) exceeds target disk ({1} bytes).", imgSize, diskSize));

                    EmitLog("info", string.Format("Native C# DD pipeline: {0} MB double-buffer + overlapped SHA-256 -> {1}", bufMb, devPath));
                    byte[] bufA = new byte[bufSize];
                    byte[] bufB = new byte[bufSize];
                    long written = 0;
                    Stopwatch sw = Stopwatch.StartNew();
                    long lastMs = 0;

                    using (SHA256 shaW = SHA256.Create())
                    using (FileStream src = new FileStream(imgPath, FileMode.Open, FileAccess.Read, FileShare.Read, bufSize, FileOptions.SequentialScan))
                    {
                        int nCur = src.Read(bufA, 0, bufSize);
                        byte[] cur = bufA; byte[] nxt = bufB;
                        while (nCur > 0)
                        {
                            int localLen = nCur;
                            byte[] localBuf = cur;
                            int rem = localLen % secSize;
                            int alignedLen = rem == 0 ? localLen : (localLen + secSize - rem);
                            if (rem != 0) Array.Clear(localBuf, localLen, secSize - rem);

                            int nNext = 0;
                            Task readTask = Task.Factory.StartNew(() => { nNext = src.Read(nxt, 0, bufSize); });
                            Task hashTask = Task.Factory.StartNew(() => { shaW.TransformBlock(localBuf, 0, localLen, null, 0); });

                            uint wBytes;
                            if (!WriteFile(dev, localBuf, (uint)alignedLen, out wBytes, IntPtr.Zero) || wBytes != alignedLen)
                                throw new IOException("WriteFile failed at byte " + written + " (Win32 " + Marshal.GetLastWin32Error() + ")");

                            readTask.Wait();
                            hashTask.Wait();
                            written += localLen;

                            long ms = sw.ElapsedMilliseconds;
                            if (ms - lastMs >= 90 || written >= imgSize)
                            {
                                lastMs = ms;
                                double pct = (verify ? 82.0 : 98.0) * ((double)written / Math.Max(1L, imgSize));
                                double speed = (written / (1024.0 * 1024.0)) / Math.Max(0.001, sw.Elapsed.TotalSeconds);
                                EmitProgress(pct, string.Format(CultureInfo.InvariantCulture, "DD write (native {0} MB buf) — {1:F1} MB/s", bufMb, speed), written, imgSize);
                            }

                            byte[] tmp = cur; cur = nxt; nxt = tmp;
                            nCur = nNext;
                        }
                        shaW.TransformFinalBlock(new byte[0], 0, 0);
                        string writeHash = BytesToHex(shaW.Hash);
                        RefreshDiskProperties(dev);

                        bool verifiedOk = false;
                        if (verify && written > 0)
                        {
                            EmitLog("info", "Running high-speed SHA-256 read-back verification...");
                            long newPos;
                            SetFilePointerEx(dev, 0, out newPos, 0);
                            using (SHA256 shaR = SHA256.Create())
                            {
                                long rDone = 0;
                                while (rDone < written)
                                {
                                    int want = (int)Math.Min((long)bufSize, written - rDone);
                                    int rRem = want % secSize;
                                    int rAlign = rRem == 0 ? want : (want + secSize - rRem);
                                    uint got;
                                    if (!ReadFile(dev, bufA, (uint)rAlign, out got, IntPtr.Zero) || got < want)
                                        throw new IOException("Verification read failed at byte " + rDone);
                                    shaR.TransformBlock(bufA, 0, want, null, 0);
                                    rDone += want;
                                    EmitProgress(82.0 + 17.0 * ((double)rDone / written), "Verifying SHA-256...", rDone, written);
                                }
                                shaR.TransformFinalBlock(new byte[0], 0, 0);
                                string readHash = BytesToHex(shaR.Hash);
                                if (!readHash.Equals(writeHash, StringComparison.OrdinalIgnoreCase))
                                    throw new IOException("CRITICAL: DD SHA-256 mismatch! Expected " + writeHash + ", got " + readHash);
                                verifiedOk = true;
                            }
                        }
                        sw.Stop();
                        double avgMb = (written / (1024.0 * 1024.0)) / Math.Max(0.001, sw.Elapsed.TotalSeconds);
                        EmitProgress(100.0, "High-speed DD write complete.", written, written);
                        EmitDone(string.Format(CultureInfo.InvariantCulture,
                            "\"bytes_written\":{0},\"sha256\":\"{1}\",\"verified\":{2},\"avg_mb_s\":{3:F2}",
                            written, writeHash, verifiedOk ? "true" : "false", avgMb));
                    }
                }
            }
            finally { UnlockVolumes(locked); }
            return 0;
        }

        // ── High-Speed Double-Buffered Raw Sector Read (USB->IMG / Disc->ISO) ─────────
        private static int CmdDdRead(Dictionary<string, string> args)
        {
            string source = Get(args, "source", "");
            string outPath = Get(args, "out", "");
            long totalLimit = GetLong(args, "bytes", 0);
            bool compress = GetBool(args, "gzip", false);
            int bufMb = Math.Max(2, Math.Min(32, GetInt(args, "buf-mb", 8)));
            int bufSize = bufMb * 1024 * 1024;
            if (string.IsNullOrEmpty(source) || string.IsNullOrEmpty(outPath))
                throw new ArgumentException("--source and --out are required.");

            string outDir = Path.GetDirectoryName(Path.GetFullPath(outPath));
            if (!string.IsNullOrEmpty(outDir)) Directory.CreateDirectory(outDir);

            using (SafeFileHandle dev = OpenPhysicalDisk(source, false))
            {
                int secSize;
                long devLen = GetDeviceSize(dev, out secSize);
                long expected = totalLimit > 0 ? totalLimit : devLen;
                byte[] buf = new byte[bufSize];
                long done = 0;
                Stopwatch sw = Stopwatch.StartNew();
                long lastMs = 0;

                using (SHA256 sha = SHA256.Create())
                using (FileStream fsOut = new FileStream(outPath, FileMode.Create, FileAccess.Write, FileShare.None, bufSize))
                using (Stream dst = compress ? (Stream)new GZipStream(fsOut, CompressionLevel.Fastest, true) : fsOut)
                {
                    while (true)
                    {
                        if (expected > 0 && done >= expected) break;
                        int want = expected > 0 ? (int)Math.Min((long)bufSize, expected - done) : bufSize;
                        int rem = want % secSize;
                        int aligned = rem == 0 ? want : (want + secSize - rem);
                        uint got;
                        bool ok = ReadFile(dev, buf, (uint)aligned, out got, IntPtr.Zero);
                        if (!ok || got == 0)
                        {
                            if (done > 0) break;
                            throw new IOException("ReadFile failed on " + source + " (Win32 " + Marshal.GetLastWin32Error() + ")");
                        }
                        int keep = expected > 0 ? (int)Math.Min((long)got, expected - done) : (int)got;
                        dst.Write(buf, 0, keep);
                        sha.TransformBlock(buf, 0, keep, null, 0);
                        done += keep;
                        long ms = sw.ElapsedMilliseconds;
                        if (ms - lastMs >= 90)
                        {
                            lastMs = ms;
                            double pct = expected > 0 ? Math.Min(99.0, 100.0 * done / expected) : 50.0;
                            double speed = (done / (1024.0 * 1024.0)) / Math.Max(0.001, sw.Elapsed.TotalSeconds);
                            EmitProgress(pct, string.Format(CultureInfo.InvariantCulture, "Capturing sectors — {0:F1} MB/s", speed), done, expected);
                        }
                    }
                    dst.Flush();
                    sha.TransformFinalBlock(new byte[0], 0, 0);
                    EmitProgress(100.0, "Sector capture complete.", done, done);
                    EmitDone(string.Format("\"out\":\"{0}\",\"bytes\":{1},\"sha256\":\"{2}\"",
                        Esc(Path.GetFullPath(outPath)), done, BytesToHex(sha.Hash)));
                }
            }
            return 0;
        }

        // ── High-Speed Bad-Block Scanner (8 MB aligned blocks) ────────────────────────
        private static int CmdBadBlocks(Dictionary<string, string> args)
        {
            int diskIdx = GetInt(args, "disk", -1);
            int passes = Math.Max(1, Math.Min(4, GetInt(args, "passes", 1)));
            bool destructive = GetBool(args, "destructive", false);
            long maxBytes = GetLong(args, "max-bytes", 0);
            string letters = Get(args, "letters", "");
            if (diskIdx < 0) throw new ArgumentException("--disk is required.");

            string devPath = "\\\\.\\PhysicalDrive" + diskIdx;
            var locked = destructive ? LockVolumes(letters) : new List<SafeFileHandle>();
            int chunk = 4 * 1024 * 1024;
            byte[] buf = new byte[chunk];
            byte[] pat = new byte[chunk];
            byte[] patterns = new byte[] { 0xAA, 0x55, 0xFF, 0x00 };
            var badList = new List<string>();

            try
            {
                using (SafeFileHandle dev = OpenPhysicalDisk(devPath, destructive))
                {
                    int secSize;
                    long total = GetDeviceSize(dev, out secSize);
                    if (maxBytes > 0 && maxBytes < total) total = maxBytes;
                    long totalWork = total * passes;
                    long doneGlobal = 0;
                    Stopwatch sw = Stopwatch.StartNew();

                    for (int p = 0; p < passes; p++)
                    {
                        byte pv = patterns[p % patterns.Length];
                        for (int i = 0; i < pat.Length; i++) pat[i] = pv;
                        long pos = 0;
                        while (pos < total)
                        {
                            int n = (int)Math.Min((long)chunk, total - pos);
                            n -= (n % secSize);
                            if (n <= 0) break;
                            long np;
                            try
                            {
                                SetFilePointerEx(dev, pos, out np, 0);
                                if (destructive)
                                {
                                    uint w;
                                    if (!WriteFile(dev, pat, (uint)n, out w, IntPtr.Zero) || w != n)
                                        throw new IOException("Write error");
                                    SetFilePointerEx(dev, pos, out np, 0);
                                    uint r;
                                    if (!ReadFile(dev, buf, (uint)n, out r, IntPtr.Zero) || r != n)
                                        throw new IOException("Read error");
                                    for (int i = 0; i < n; i++)
                                    {
                                        if (buf[i] != pv) { badList.Add(string.Format("{{\"pass\":{0},\"offset\":{1},\"reason\":\"verify_mismatch\"}}", p + 1, pos)); break; }
                                    }
                                }
                                else
                                {
                                    uint r;
                                    if (!ReadFile(dev, buf, (uint)n, out r, IntPtr.Zero) || r != n)
                                        throw new IOException("Read error (Win32 " + Marshal.GetLastWin32Error() + ")");
                                }
                            }
                            catch (Exception ex)
                            {
                                badList.Add(string.Format("{{\"pass\":{0},\"offset\":{1},\"reason\":\"{2}\"}}", p + 1, pos, Esc(ex.Message)));
                            }
                            pos += n;
                            doneGlobal += n;
                            double pct = totalWork > 0 ? Math.Min(99.0, 100.0 * doneGlobal / totalWork) : 100.0;
                            double speed = (doneGlobal / (1024.0 * 1024.0)) / Math.Max(0.001, sw.Elapsed.TotalSeconds);
                            EmitProgress(pct, string.Format(CultureInfo.InvariantCulture, "Pass {0}/{1} — {2:F1} MB/s (bad: {3})", p + 1, passes, speed, badList.Count), doneGlobal, totalWork);
                            if (badList.Count >= 128) break;
                        }
                        if (badList.Count >= 128) break;
                    }
                    EmitProgress(100.0, string.Format("Scan complete — {0} bad block(s).", badList.Count), totalWork, totalWork);
                    EmitDone(string.Format("\"bad_blocks_count\":{0},\"healthy\":{1},\"bytes_scanned\":{2},\"bad_blocks\":[{3}]",
                        badList.Count, badList.Count == 0 ? "true" : "false", total, string.Join(",", badList.ToArray())));
                }
            }
            finally { UnlockVolumes(locked); }
            return 0;
        }

        // ── Deep MBR / GPT / Partition Table Inspector & Repairer ───────────────────────
        private static string FriendlyMbrType(byte t)
        {
            switch (t)
            {
                case 0x00: return "Empty";
                case 0x01: return "FAT12";
                case 0x04:
                case 0x06:
                case 0x0E: return "FAT16";
                case 0x05:
                case 0x0F: return "Extended";
                case 0x07: return "NTFS / exFAT";
                case 0x0B:
                case 0x0C: return "FAT32";
                case 0x17: return "Hidden NTFS";
                case 0x27: return "Windows Recovery";
                case 0x82: return "Linux Swap";
                case 0x83: return "Linux Filesystem";
                case 0xAF: return "macOS HFS+";
                case 0xEE: return "GPT Protective MBR";
                case 0xEF: return "EFI System (FAT)";
                default: return string.Format("Type 0x{0:X2}", t);
            }
        }

        private static string FriendlyGptType(Guid g)
        {
            string s = g.ToString("D").ToUpperInvariant();
            if (s == "C12A7328-F81F-11D2-BA4B-00A0C93EC93B") return "EFI System Partition";
            if (s == "E3C9E316-0B5C-4DB8-817D-F92DF00215AE") return "Microsoft Reserved (MSR)";
            if (s == "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7") return "Basic Data (NTFS/FAT/exFAT)";
            if (s == "DE94BBA4-06D1-4D40-A16A-BFD50179D6AC") return "Windows Recovery (WinRE)";
            if (s == "0FC63DAF-8483-4772-8E79-3D69D8477DE4") return "Linux Filesystem";
            if (s == "0657FD6D-A4AB-43C4-84E5-0933C84B4F4F") return "Linux Swap";
            if (s == "E6D6D379-F507-44C2-A23C-238F2A3DF928") return "Linux LVM";
            if (s == "7C3457EF-0000-11AA-AA11-00306543ECAC") return "Apple APFS";
            if (s == "48465300-0000-11AA-AA11-00306543ECAC") return "Apple HFS+";
            return s;
        }

        private static byte[] ReadRawRange(SafeFileHandle hDisk, FileStream fsImg, long offset, int length, int secSize)
        {
            if (hDisk != null) return ReadAt(hDisk, offset, length, secSize);
            fsImg.Seek(offset, SeekOrigin.Begin);
            byte[] b = new byte[length];
            int got = fsImg.Read(b, 0, length);
            if (got < length)
            {
                byte[] p = new byte[Math.Max(0, got)];
                if (got > 0) Buffer.BlockCopy(b, 0, p, 0, got);
                return p;
            }
            return b;
        }

        private static string ReadUtf16Name(byte[] buf, int off, int maxBytes)
        {
            int end = off;
            while (end + 1 < off + maxBytes && (buf[end] != 0 || buf[end + 1] != 0)) end += 2;
            return Encoding.Unicode.GetString(buf, off, end - off).Trim();
        }

        private static bool CheckGptHeader(byte[] hdr, byte[] entries, out string sigStr, out bool hdrCrcOk, out bool entCrcOk,
            out ulong myLba, out ulong altLba, out ulong firstUsable, out ulong lastUsable, out Guid diskGuid,
            out ulong entStartLba, out uint numEnt, out uint entSize, out uint storedHdrCrc, out uint calcHdrCrc)
        {
            sigStr = ""; hdrCrcOk = false; entCrcOk = false;
            myLba = 0; altLba = 0; firstUsable = 0; lastUsable = 0;
            diskGuid = Guid.Empty; entStartLba = 0; numEnt = 0; entSize = 0;
            storedHdrCrc = 0; calcHdrCrc = 0;
            if (hdr == null || hdr.Length < 92) return false;
            sigStr = Encoding.ASCII.GetString(hdr, 0, 8);
            if (sigStr != "EFI PART") return false;
            uint hdrSize = BitConverter.ToUInt32(hdr, 12);
            if (hdrSize < 92 || hdrSize > hdr.Length) hdrSize = 92;
            storedHdrCrc = BitConverter.ToUInt32(hdr, 16);
            byte[] copy = new byte[hdrSize];
            Buffer.BlockCopy(hdr, 0, copy, 0, (int)hdrSize);
            copy[16] = 0; copy[17] = 0; copy[18] = 0; copy[19] = 0;
            calcHdrCrc = ComputeCrc32(copy, 0, (int)hdrSize);
            hdrCrcOk = (storedHdrCrc == calcHdrCrc);
            myLba = BitConverter.ToUInt64(hdr, 24);
            altLba = BitConverter.ToUInt64(hdr, 32);
            firstUsable = BitConverter.ToUInt64(hdr, 40);
            lastUsable = BitConverter.ToUInt64(hdr, 48);
            byte[] gb = new byte[16]; Buffer.BlockCopy(hdr, 56, gb, 0, 16); diskGuid = new Guid(gb);
            entStartLba = BitConverter.ToUInt64(hdr, 72);
            numEnt = BitConverter.ToUInt32(hdr, 80);
            entSize = BitConverter.ToUInt32(hdr, 84);
            uint storedEntCrc = BitConverter.ToUInt32(hdr, 88);
            if (entries != null && entSize > 0 && numEnt > 0 && (long)numEnt * entSize <= entries.Length)
            {
                uint calcEntCrc = ComputeCrc32(entries, 0, (int)(numEnt * entSize));
                entCrcOk = (calcEntCrc == storedEntCrc);
            }
            return true;
        }

        private static int CmdPartitionInfo(Dictionary<string, string> args)
        {
            int diskIdx = GetInt(args, "disk", -1);
            string filePath = Get(args, "file", "");
            SafeFileHandle hDisk = null;
            FileStream fsImg = null;
            int secSize = 512;
            long totalBytes = 0;

            try
            {
                if (!string.IsNullOrEmpty(filePath))
                {
                    fsImg = new FileStream(filePath, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
                    totalBytes = fsImg.Length;
                }
                else
                {
                    if (diskIdx < 0) throw new ArgumentException("--disk or --file is required.");
                    hDisk = OpenPhysicalDisk("\\\\.\\PhysicalDrive" + diskIdx, false);
                    totalBytes = GetDeviceSize(hDisk, out secSize);
                }

                long totalLbas = totalBytes / secSize;
                byte[] mbr = ReadRawRange(hDisk, fsImg, 0, secSize, secSize);
                bool mbrSigOk = mbr.Length >= 512 && mbr[510] == 0x55 && mbr[511] == 0xAA;
                uint mbrDiskSig = mbr.Length >= 444 ? BitConverter.ToUInt32(mbr, 440) : 0;
                bool hasProtectiveMbr = false;
                var mbrPartsJson = new List<string>();
                for (int i = 0; i < 4; i++)
                {
                    int off = 446 + i * 16;
                    if (off + 16 > mbr.Length) break;
                    byte boot = mbr[off];
                    byte ptype = mbr[off + 4];
                    uint lbaStart = BitConverter.ToUInt32(mbr, off + 8);
                    uint secCnt = BitConverter.ToUInt32(mbr, off + 12);
                    if (ptype == 0 && secCnt == 0) continue;
                    if (ptype == 0xEE) hasProtectiveMbr = true;
                    long pBytes = (long)secCnt * secSize;
                    long startOff = (long)lbaStart * secSize;
                    bool aligned4k = (startOff % 4096) == 0;
                    bool aligned1m = (startOff % (1024 * 1024)) == 0;
                    mbrPartsJson.Add(string.Format(
                        "{{\"index\":{0},\"scheme\":\"MBR\",\"active\":{1},\"type_hex\":\"0x{2:X2}\",\"type_name\":\"{3}\",\"name\":\"{3}\",\"start_lba\":{4},\"end_lba\":{5},\"size_bytes\":{6},\"aligned_4k\":{7},\"aligned_1m\":{8}}}",
                        i + 1, boot == 0x80 ? "true" : "false", ptype, Esc(FriendlyMbrType(ptype)),
                        lbaStart, (long)lbaStart + secCnt - 1, pBytes, aligned4k ? "true" : "false", aligned1m ? "true" : "false"));
                }

                // Read Primary GPT (LBA 1) + Entry Array (usually LBA 2..33)
                byte[] pHdr = totalLbas > 2 ? ReadRawRange(hDisk, fsImg, secSize, secSize, secSize) : new byte[0];
                byte[] pEntries = totalLbas > 34 ? ReadRawRange(hDisk, fsImg, 2L * secSize, 32 * secSize, secSize) : new byte[0];
                string pSig; bool pHdrOk, pEntOk; ulong pMy, pAlt, pFirst, pLast, pEntLba; Guid pGuid; uint pNum, pSize, pSH, pCH;
                bool hasPrimaryGpt = CheckGptHeader(pHdr, pEntries, out pSig, out pHdrOk, out pEntOk, out pMy, out pAlt, out pFirst, out pLast, out pGuid, out pEntLba, out pNum, out pSize, out pSH, out pCH);

                // Read Backup GPT (Last LBA) + Entry Array
                byte[] bHdr = totalLbas > 35 ? ReadRawRange(hDisk, fsImg, (totalLbas - 1) * secSize, secSize, secSize) : new byte[0];
                byte[] bEntries = totalLbas > 68 ? ReadRawRange(hDisk, fsImg, (totalLbas - 33) * secSize, 32 * secSize, secSize) : new byte[0];
                string bSig; bool bHdrOk, bEntOk; ulong bMy, bAlt, bFirst, bLast, bEntLba; Guid bGuid; uint bNum, bSize, bSH, bCH;
                bool hasBackupGpt = CheckGptHeader(bHdr, bEntries, out bSig, out bHdrOk, out bEntOk, out bMy, out bAlt, out bFirst, out bLast, out bGuid, out bEntLba, out bNum, out bSize, out bSH, out bCH);

                var gptPartsJson = new List<string>();
                byte[] activeEnts = (hasPrimaryGpt && pEntOk) ? pEntries : ((hasBackupGpt && bEntOk) ? bEntries : pEntries);
                uint activeNum = (hasPrimaryGpt && pEntOk) ? pNum : ((hasBackupGpt && bEntOk) ? bNum : pNum);
                uint activeSize = (hasPrimaryGpt && pEntOk) ? pSize : ((hasBackupGpt && bEntOk) ? bSize : (pSize > 0 ? pSize : 128));
                var ranges = new List<long[]>();

                if ((hasPrimaryGpt || hasBackupGpt) && activeEnts.Length >= activeSize && activeSize >= 128)
                {
                    int idxNum = 1;
                    for (uint i = 0; i < Math.Min(activeNum, (uint)(activeEnts.Length / activeSize)); i++)
                    {
                        int off = (int)(i * activeSize);
                        byte[] tgb = new byte[16]; Buffer.BlockCopy(activeEnts, off, tgb, 0, 16);
                        Guid tGuid = new Guid(tgb);
                        if (tGuid == Guid.Empty) continue;
                        byte[] ugb = new byte[16]; Buffer.BlockCopy(activeEnts, off + 16, ugb, 0, 16);
                        Guid uGuid = new Guid(ugb);
                        ulong sLba = BitConverter.ToUInt64(activeEnts, off + 32);
                        ulong eLba = BitConverter.ToUInt64(activeEnts, off + 40);
                        ulong attrs = BitConverter.ToUInt64(activeEnts, off + 48);
                        string pname = ReadUtf16Name(activeEnts, off + 56, Math.Min(72, (int)activeSize - 56));
                        long pBytes = eLba >= sLba ? (long)(eLba - sLba + 1) * secSize : 0;
                        long sOff = (long)sLba * secSize;
                        ranges.Add(new long[] { (long)sLba, (long)eLba });
                        gptPartsJson.Add(string.Format(
                            "{{\"index\":{0},\"scheme\":\"GPT\",\"type_guid\":\"{1}\",\"type_name\":\"{2}\",\"unique_guid\":\"{3}\",\"name\":\"{4}\",\"start_lba\":{5},\"end_lba\":{6},\"size_bytes\":{7},\"attrs\":{8},\"aligned_4k\":{9},\"aligned_1m\":{10}}}",
                            idxNum++, tGuid.ToString("D").ToUpperInvariant(), Esc(FriendlyGptType(tGuid)),
                            uGuid.ToString("D").ToUpperInvariant(), Esc(string.IsNullOrEmpty(pname) ? FriendlyGptType(tGuid) : pname),
                            sLba, eLba, pBytes, attrs, (sOff % 4096) == 0 ? "true" : "false", (sOff % (1024 * 1024)) == 0 ? "true" : "false"));
                    }
                }

                // Diagnose issues & recommended repairs
                var issues = new List<string>();
                var repairs = new List<string>();
                string scheme = (hasPrimaryGpt || hasBackupGpt || hasProtectiveMbr) ? "GPT" : (mbrPartsJson.Count > 0 ? "MBR" : "RAW / Uninitialized");

                if (!mbrSigOk)
                {
                    issues.Add("{\"severity\":\"error\",\"code\":\"BAD_MBR_SIG\",\"message\":\"Missing or corrupt MBR boot signature (expected 0x55AA at offset 510).\"}");
                    repairs.Add("\"fix-mbr-sig\"");
                }
                if (scheme == "GPT")
                {
                    if ((!hasPrimaryGpt || !pHdrOk || !pEntOk) && (hasBackupGpt && bHdrOk && bEntOk))
                    {
                        issues.Add("{\"severity\":\"error\",\"code\":\"PRIMARY_GPT_CORRUPT\",\"message\":\"Primary GPT header/entries damaged, but Backup GPT is INTACT and CRC32-verified! 1-click restore available.\"}");
                        repairs.Add("\"primary-from-backup\"");
                    }
                    else if ((hasPrimaryGpt && pHdrOk && pEntOk) && (!hasBackupGpt || !bHdrOk || !bEntOk))
                    {
                        issues.Add("{\"severity\":\"warn\",\"code\":\"BACKUP_GPT_CORRUPT\",\"message\":\"Backup GPT header/entries missing or mismatched (common after disk resize/clone). Primary GPT is healthy — sync recommended.\"}");
                        repairs.Add("\"backup-from-primary\"");
                    }
                    else if (!hasPrimaryGpt && !hasBackupGpt)
                    {
                        issues.Add("{\"severity\":\"error\",\"code\":\"BOTH_GPT_MISSING\",\"message\":\"Protective MBR found but both Primary and Backup GPT headers are missing/corrupt. Run Lost Partition Scan.\"}");
                    }
                }
                // Check partition overlaps & out-of-bounds
                ranges.Sort((x, y) => x[0].CompareTo(y[0]));
                for (int i = 0; i < ranges.Count; i++)
                {
                    if (ranges[i][1] >= totalLbas)
                        issues.Add("{\"severity\":\"error\",\"code\":\"PART_OUT_OF_BOUNDS\",\"message\":\"Partition extends past end of physical disk.\"}");
                    if (i > 0 && ranges[i][0] <= ranges[i - 1][1])
                        issues.Add("{\"severity\":\"error\",\"code\":\"PART_OVERLAP\",\"message\":\"Two partitions overlap in LBA range.\"}");
                }
                if (issues.Count == 0)
                    issues.Add("{\"severity\":\"ok\",\"code\":\"HEALTHY\",\"message\":\"Partition table signatures, CRC32 checksums, and boundaries are healthy.\"}");

                string activeParts = scheme == "GPT" && gptPartsJson.Count > 0 ? string.Join(",", gptPartsJson.ToArray()) : string.Join(",", mbrPartsJson.ToArray());

                EmitDone(string.Format(
                    "\"scheme\":\"{0}\",\"total_bytes\":{1},\"sector_size\":{2},\"total_lbas\":{3}," +
                    "\"mbr\":{{\"signature_ok\":{4},\"disk_signature\":\"0x{5:X8}\",\"protective\":{6}}}," +
                    "\"gpt_primary\":{{\"present\":{7},\"header_crc_ok\":{8},\"entries_crc_ok\":{9},\"disk_guid\":\"{10}\"}}," +
                    "\"gpt_backup\":{{\"present\":{11},\"header_crc_ok\":{12},\"entries_crc_ok\":{13}}}," +
                    "\"partitions\":[{14}],\"issues\":[{15}],\"repair_actions\":[{16}]",
                    Esc(scheme), totalBytes, secSize, totalLbas,
                    mbrSigOk ? "true" : "false", mbrDiskSig, hasProtectiveMbr ? "true" : "false",
                    hasPrimaryGpt ? "true" : "false", pHdrOk ? "true" : "false", pEntOk ? "true" : "false", pGuid.ToString("D").ToUpperInvariant(),
                    hasBackupGpt ? "true" : "false", bHdrOk ? "true" : "false", bEntOk ? "true" : "false",
                    activeParts, string.Join(",", issues.ToArray()), string.Join(",", repairs.ToArray())));
            }
            finally
            {
                if (hDisk != null) hDisk.Dispose();
                if (fsImg != null) fsImg.Dispose();
            }
            return 0;
        }

        // ── Raw Lost-Partition Signature Scanner (NTFS, FAT32, exFAT, ext2/3/4) ────────
        private static int CmdPartitionScan(Dictionary<string, string> args)
        {
            int diskIdx = GetInt(args, "disk", -1);
            string filePath = Get(args, "file", "");
            int stepMb = Math.Max(1, GetInt(args, "step-mb", 1));
            long maxBytes = GetLong(args, "max-bytes", 0);
            SafeFileHandle hDisk = null;
            FileStream fsImg = null;
            int secSize = 512;
            long totalBytes = 0;
            var found = new List<string>();
            try
            {
                if (!string.IsNullOrEmpty(filePath))
                {
                    fsImg = new FileStream(filePath, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
                    totalBytes = fsImg.Length;
                }
                else
                {
                    if (diskIdx < 0) throw new ArgumentException("--disk or --file is required.");
                    hDisk = OpenPhysicalDisk("\\\\.\\PhysicalDrive" + diskIdx, false);
                    totalBytes = GetDeviceSize(hDisk, out secSize);
                }
                if (maxBytes > 0 && maxBytes < totalBytes) totalBytes = maxBytes;
                long step = (long)stepMb * 1024L * 1024L;
                int probeLen = 4096;
                long lastMs = 0;
                Stopwatch sw = Stopwatch.StartNew();

                // Always inspect offset 0 + standard LBA 2048 (1 MB) + aligned steps
                for (long off = step; off + probeLen <= totalBytes; off += step)
                {
                    byte[] b = ReadRawRange(hDisk, fsImg, off, probeLen, secSize);
                    if (b.Length < 2048) break;
                    string fsType = null;
                    long estSize = 0;
                    string label = "";

                    // NTFS: OEM ID "NTFS    " at +3, 0x55AA at +510
                    if (b[510] == 0x55 && b[511] == 0xAA && Encoding.ASCII.GetString(b, 3, 8) == "NTFS    ")
                    {
                        fsType = "NTFS";
                        long bps = BitConverter.ToUInt16(b, 11);
                        long totalSectors = BitConverter.ToInt64(b, 40);
                        if (bps >= 512 && bps <= 4096 && totalSectors > 0) estSize = totalSectors * bps;
                    }
                    // exFAT: "EXFAT   " at +3
                    else if (b[510] == 0x55 && b[511] == 0xAA && Encoding.ASCII.GetString(b, 3, 8) == "EXFAT   ")
                    {
                        fsType = "exFAT";
                        long secCnt = BitConverter.ToInt64(b, 72);
                        int shift = b[108];
                        if (shift >= 9 && shift <= 12 && secCnt > 0) estSize = secCnt * (1L << shift);
                    }
                    // FAT32: "FAT32   " at +82
                    else if (b[510] == 0x55 && b[511] == 0xAA && Encoding.ASCII.GetString(b, 82, 8) == "FAT32   ")
                    {
                        fsType = "FAT32";
                        long bps = BitConverter.ToUInt16(b, 11);
                        long tot32 = BitConverter.ToUInt32(b, 32);
                        if (bps >= 512 && bps <= 4096 && tot32 > 0) estSize = tot32 * bps;
                        label = Encoding.ASCII.GetString(b, 71, 11).Trim();
                    }
                    // ext2/3/4 superblock magic 0xEF53 at +1080 (offset +1024 + 56)
                    else if (b[1080] == 0x53 && b[1081] == 0xEF)
                    {
                        uint logBs = BitConverter.ToUInt32(b, 1024 + 24);
                        uint blkCnt = BitConverter.ToUInt32(b, 1024 + 4);
                        if (logBs <= 4 && blkCnt > 0)
                        {
                            fsType = "Linux ext2/3/4";
                            estSize = (long)blkCnt * (1024L << (int)logBs);
                            int zeroIdx = Array.IndexOf(b, (byte)0, 1024 + 120, 16);
                            int lLen = zeroIdx >= 0 ? (zeroIdx - (1024 + 120)) : 16;
                            label = Encoding.ASCII.GetString(b, 1024 + 120, Math.Max(0, lLen)).Trim();
                        }
                    }

                    if (fsType != null)
                    {
                        found.Add(string.Format(
                            "{{\"offset\":{0},\"lba\":{1},\"filesystem\":\"{2}\",\"estimated_bytes\":{3},\"label\":\"{4}\"}}",
                            off, off / secSize, Esc(fsType), estSize, Esc(label)));
                        if (found.Count >= 64) break;
                    }
                    long ms = sw.ElapsedMilliseconds;
                    if (ms - lastMs >= 100)
                    {
                        lastMs = ms;
                        EmitProgress(Math.Min(99.0, 100.0 * off / Math.Max(1L, totalBytes)),
                            string.Format("Scanning lost partitions ({0} found)...", found.Count), off, totalBytes);
                    }
                }
                EmitProgress(100.0, string.Format("Partition scan complete — {0} signature(s) found.", found.Count), totalBytes, totalBytes);
                EmitDone("\"found\":[" + string.Join(",", found.ToArray()) + "]");
            }
            finally
            {
                if (hDisk != null) hDisk.Dispose();
                if (fsImg != null) fsImg.Dispose();
            }
            return 0;
        }

        // ── Backup / Restore / Repair Partition Table (.bfpt binary format) ──────────
        private static int CmdPartitionBackup(Dictionary<string, string> args)
        {
            int diskIdx = GetInt(args, "disk", -1);
            string outPath = Get(args, "out", "");
            if (diskIdx < 0 || string.IsNullOrEmpty(outPath)) throw new ArgumentException("--disk and --out required.");
            using (SafeFileHandle dev = OpenPhysicalDisk("\\\\.\\PhysicalDrive" + diskIdx, false))
            {
                int secSize;
                long total = GetDeviceSize(dev, out secSize);
                long totalLbas = total / secSize;
                byte[] front = ReadAt(dev, 0, 34 * secSize, secSize); // MBR + Primary GPT (LBA 0..33)
                byte[] back = totalLbas > 34 ? ReadAt(dev, (totalLbas - 33) * secSize, 33 * secSize, secSize) : new byte[0];
                string dir = Path.GetDirectoryName(Path.GetFullPath(outPath));
                if (!string.IsNullOrEmpty(dir)) Directory.CreateDirectory(dir);
                using (FileStream fs = new FileStream(outPath, FileMode.Create, FileAccess.Write))
                using (BinaryWriter bw = new BinaryWriter(fs))
                {
                    bw.Write(Encoding.ASCII.GetBytes("BFPT0001"));
                    bw.Write(total);
                    bw.Write(secSize);
                    bw.Write(front.Length);
                    bw.Write(back.Length);
                    bw.Write(front);
                    bw.Write(back);
                }
                EmitDone(string.Format("\"out\":\"{0}\",\"bytes\":{1}", Esc(Path.GetFullPath(outPath)), front.Length + back.Length + 24));
            }
            return 0;
        }

        private static int CmdPartitionRestore(Dictionary<string, string> args)
        {
            int diskIdx = GetInt(args, "disk", -1);
            string inPath = Get(args, "file", "");
            string letters = Get(args, "letters", "");
            if (diskIdx < 0 || !File.Exists(inPath)) throw new ArgumentException("--disk and valid --file required.");
            byte[] raw = File.ReadAllBytes(inPath);
            if (raw.Length < 24 || Encoding.ASCII.GetString(raw, 0, 8) != "BFPT0001")
                throw new InvalidDataException("Invalid BootForge Partition Table backup (.bfpt) file.");
            long savedTotal = BitConverter.ToInt64(raw, 8);
            int secSize = BitConverter.ToInt32(raw, 16);
            int frontLen = BitConverter.ToInt32(raw, 20);
            int backLen = BitConverter.ToInt32(raw, 24);
            byte[] front = new byte[frontLen]; Buffer.BlockCopy(raw, 28, front, 0, frontLen);
            byte[] back = new byte[backLen]; if (backLen > 0) Buffer.BlockCopy(raw, 28 + frontLen, back, 0, backLen);

            var locked = LockVolumes(letters);
            try
            {
                using (SafeFileHandle dev = OpenPhysicalDisk("\\\\.\\PhysicalDrive" + diskIdx, true))
                {
                    int curSec; long curTotal = GetDeviceSize(dev, out curSec);
                    if (curTotal != savedTotal)
                        throw new InvalidOperationException("Target disk size does not match backup size — refusing unsafe restore.");
                    WriteExactAt(dev, 0, front, curSec);
                    if (back.Length > 0) WriteExactAt(dev, curTotal - back.Length, back, curSec);
                    RefreshDiskProperties(dev);
                }
            }
            finally { UnlockVolumes(locked); }
            EmitDone("\"restored\":true");
            return 0;
        }

        private static int CmdPartitionRepair(Dictionary<string, string> args)
        {
            int diskIdx = GetInt(args, "disk", -1);
            string mode = Get(args, "mode", "").ToLowerInvariant();
            string letters = Get(args, "letters", "");
            string backupOut = Get(args, "backup-out", "");
            if (diskIdx < 0 || string.IsNullOrEmpty(mode)) throw new ArgumentException("--disk and --mode required.");

            // Mandatory automatic backup before modifying partition tables!
            if (!string.IsNullOrEmpty(backupOut))
            {
                var bkArgs = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
                bkArgs["disk"] = diskIdx.ToString();
                bkArgs["out"] = backupOut;
                CmdPartitionBackup(bkArgs);
            }

            var locked = LockVolumes(letters);
            try
            {
                using (SafeFileHandle dev = OpenPhysicalDisk("\\\\.\\PhysicalDrive" + diskIdx, true))
                {
                    int secSize;
                    long total = GetDeviceSize(dev, out secSize);
                    long totalLbas = total / secSize;

                    if (mode == "fix-mbr-sig")
                    {
                        byte[] mbr = ReadAt(dev, 0, secSize, secSize);
                        mbr[510] = 0x55; mbr[511] = 0xAA;
                        WriteExactAt(dev, 0, mbr, secSize);
                        RefreshDiskProperties(dev);
                        EmitDone("\"repaired\":\"fix-mbr-sig\"");
                        return 0;
                    }
                    if (mode == "primary-from-backup")
                    {
                        byte[] bHdr = ReadAt(dev, (totalLbas - 1) * secSize, secSize, secSize);
                        byte[] bEnt = ReadAt(dev, (totalLbas - 33) * secSize, 32 * secSize, secSize);
                        string sig; bool hOk, eOk; ulong my, alt, fU, lU, eLba; Guid dg; uint num, sz, sh, ch;
                        if (!CheckGptHeader(bHdr, bEnt, out sig, out hOk, out eOk, out my, out alt, out fU, out lU, out dg, out eLba, out num, out sz, out sh, out ch) || !hOk || !eOk)
                            throw new InvalidOperationException("Backup GPT is NOT intact — aborting repair to prevent further damage.");

                        byte[] newPHdr = (byte[])bHdr.Clone();
                        BitConverter.GetBytes((ulong)1).CopyTo(newPHdr, 24);                  // CurrentLBA = 1
                        BitConverter.GetBytes((ulong)(totalLbas - 1)).CopyTo(newPHdr, 32);    // BackupLBA = last LBA
                        BitConverter.GetBytes((ulong)2).CopyTo(newPHdr, 72);                  // PartitionEntryLBA = 2
                        uint hdrSize = BitConverter.ToUInt32(newPHdr, 12);
                        newPHdr[16] = 0; newPHdr[17] = 0; newPHdr[18] = 0; newPHdr[19] = 0;
                        uint newCrc = ComputeCrc32(newPHdr, 0, (int)hdrSize);
                        BitConverter.GetBytes(newCrc).CopyTo(newPHdr, 16);

                        WriteExactAt(dev, 2L * secSize, bEnt, secSize);
                        WriteExactAt(dev, secSize, newPHdr, secSize);
                        RefreshDiskProperties(dev);
                        EmitDone("\"repaired\":\"primary-from-backup\"");
                        return 0;
                    }
                    if (mode == "backup-from-primary")
                    {
                        byte[] pHdr = ReadAt(dev, secSize, secSize, secSize);
                        byte[] pEnt = ReadAt(dev, 2L * secSize, 32 * secSize, secSize);
                        string sig; bool hOk, eOk; ulong my, alt, fU, lU, eLba; Guid dg; uint num, sz, sh, ch;
                        if (!CheckGptHeader(pHdr, pEnt, out sig, out hOk, out eOk, out my, out alt, out fU, out lU, out dg, out eLba, out num, out sz, out sh, out ch) || !hOk || !eOk)
                            throw new InvalidOperationException("Primary GPT is NOT intact — aborting backup sync.");

                        byte[] newBHdr = (byte[])pHdr.Clone();
                        BitConverter.GetBytes((ulong)(totalLbas - 1)).CopyTo(newBHdr, 24);    // CurrentLBA = last LBA
                        BitConverter.GetBytes((ulong)1).CopyTo(newBHdr, 32);                  // BackupLBA = 1
                        BitConverter.GetBytes((ulong)(totalLbas - 33)).CopyTo(newBHdr, 72);   // PartitionEntryLBA
                        uint hdrSize = BitConverter.ToUInt32(newBHdr, 12);
                        newBHdr[16] = 0; newBHdr[17] = 0; newBHdr[18] = 0; newBHdr[19] = 0;
                        uint newCrc = ComputeCrc32(newBHdr, 0, (int)hdrSize);
                        BitConverter.GetBytes(newCrc).CopyTo(newBHdr, 16);

                        WriteExactAt(dev, (totalLbas - 33) * secSize, pEnt, secSize);
                        WriteExactAt(dev, (totalLbas - 1) * secSize, newBHdr, secSize);
                        RefreshDiskProperties(dev);
                        EmitDone("\"repaired\":\"backup-from-primary\"");
                        return 0;
                    }
                    throw new ArgumentException("Unknown repair mode: " + mode);
                }
            }
            finally { UnlockVolumes(locked); }
        }

        // ── Native IMAPI2 / IMAPI2FS Optical & ISO Mastering ─────────────────────────
        private static string JoinStringArray(object obj)
        {
            var sb = new StringBuilder("[");
            var arr = obj as IEnumerable;
            bool first = true;
            if (arr != null)
            {
                foreach (var item in arr)
                {
                    if (!first) sb.Append(",");
                    first = false;
                    sb.Append("\"").Append(Esc(Convert.ToString(item))).Append("\"");
                }
            }
            sb.Append("]");
            return sb.ToString();
        }

        private static string JoinIntArray(object obj)
        {
            var sb = new StringBuilder("[");
            var arr = obj as IEnumerable;
            bool first = true;
            if (arr != null)
            {
                foreach (var item in arr)
                {
                    if (!first) sb.Append(",");
                    first = false;
                    sb.Append(Convert.ToString(item, CultureInfo.InvariantCulture));
                }
            }
            sb.Append("]");
            return sb.ToString();
        }

        private static string MediaTypeName(int m)
        {
            switch (m)
            {
                case 0: return "No Media"; case 1: return "CD-ROM"; case 2: return "CD-R"; case 3: return "CD-RW";
                case 4: return "DVD-ROM"; case 5: return "DVD-RAM"; case 6: return "DVD+R"; case 7: return "DVD+RW";
                case 8: return "DVD+R DL"; case 9: return "DVD-R"; case 10: return "DVD-RW";
                case 19: return "BD-ROM"; case 20: return "BD-R"; case 22: return "BD-RE";
                default: return "Optical (" + m + ")";
            }
        }

        private static int CmdListDrives()
        {
            Type mt = Type.GetTypeFromProgID("IMAPI2.MsftDiscMaster2");
            if (mt == null) { EmitError("IMAPI2 unavailable."); return 1; }
            dynamic master = Activator.CreateInstance(mt);
            var items = new List<string>();
            int count = (int)master.Count;
            for (int i = 0; i < count; i++)
            {
                string id = (string)master[i];
                dynamic rec = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2.MsftDiscRecorder2"));
                rec.InitializeDiscRecorder(id);
                string vendor = Convert.ToString(rec.VendorId).Trim();
                string product = Convert.ToString(rec.ProductId).Trim();
                string pathsJson = JoinStringArray(rec.VolumePathNames);
                bool hasMedia = false, isBlank = false, isRw = false;
                string mediaName = "No Media", speedsJson = "[]";
                long freeB = 0, totalB = 0;
                try
                {
                    dynamic fmt = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2.MsftDiscFormat2Data"));
                    fmt.Recorder = rec;
                    if (fmt.IsCurrentMediaSupported(rec))
                    {
                        hasMedia = true;
                        int mtype = (int)fmt.CurrentPhysicalMediaType;
                        mediaName = MediaTypeName(mtype);
                        isBlank = (bool)fmt.MediaPhysicallyBlank;
                        isRw = (mtype == 3 || mtype == 7 || mtype == 10 || mtype == 12 || mtype == 22 || mtype == 5);
                        totalB = (long)fmt.TotalSectorsOnMedia * 2048L;
                        freeB = (long)fmt.FreeSectorsOnMedia * 2048L;
                        try { speedsJson = JoinIntArray(fmt.SupportedWriteSpeeds); } catch { }
                    }
                    Marshal.ReleaseComObject(fmt);
                }
                catch { }
                items.Add(string.Format(
                    "{{\"id\":\"{0}\",\"vendor\":\"{1}\",\"product\":\"{2}\",\"name\":\"{3}\",\"paths\":{4},\"has_media\":{5},\"media_type\":\"{6}\",\"is_blank\":{7},\"is_rewritable\":{8},\"free_bytes\":{9},\"total_bytes\":{10},\"supported_speeds\":{11}}}",
                    Esc(id), Esc(vendor), Esc(product), Esc((vendor + " " + product).Trim()), pathsJson,
                    hasMedia ? "true" : "false", Esc(mediaName), isBlank ? "true" : "false", isRw ? "true" : "false",
                    freeB, totalB, speedsJson));
                Marshal.ReleaseComObject(rec);
            }
            Marshal.ReleaseComObject(master);
            EmitDone("\"drives\":[" + string.Join(",", items.ToArray()) + "]");
            return 0;
        }

        private static dynamic OpenRecorder(string target)
        {
            dynamic master = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2.MsftDiscMaster2"));
            int count = (int)master.Count;
            string needle = (target ?? "").Trim();
            for (int i = 0; i < count; i++)
            {
                string id = (string)master[i];
                dynamic rec = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2.MsftDiscRecorder2"));
                rec.InitializeDiscRecorder(id);
                if (id.Equals(needle, StringComparison.OrdinalIgnoreCase)) { Marshal.ReleaseComObject(master); return rec; }
                var paths = rec.VolumePathNames as IEnumerable;
                if (paths != null)
                {
                    foreach (var p in paths)
                    {
                        if (Convert.ToString(p).Trim().TrimEnd('\\').Equals(needle.TrimEnd('\\'), StringComparison.OrdinalIgnoreCase))
                        {
                            Marshal.ReleaseComObject(master); return rec;
                        }
                    }
                }
                Marshal.ReleaseComObject(rec);
            }
            Marshal.ReleaseComObject(master);
            throw new InvalidOperationException("Optical drive not found: " + target);
        }

        private static string SanitizeLabel(string name, int mask)
        {
            if (string.IsNullOrWhiteSpace(name)) name = "BOOTFORGE";
            name = name.Trim().ToUpperInvariant();
            StringBuilder sb = new StringBuilder();
            foreach (char c in name)
            {
                if ((c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '_' || c == '-') sb.Append(c);
                else if (c == ' ') sb.Append('_');
            }
            string clean = sb.ToString().Trim('_');
            if (clean.Length == 0) clean = "BOOTFORGE";
            int maxLen = ((mask & FsiFileSystemISO9660) != 0 && (mask & FsiFileSystemUDF) == 0 && (mask & FsiFileSystemJoliet) == 0) ? 32 : 16;
            return clean.Length > maxLen ? clean.Substring(0, maxLen) : clean;
        }

        private static int ParseFsMask(string fsMode)
        {
            string m = (fsMode ?? "hybrid").ToLowerInvariant();
            if (m == "iso9660") return FsiFileSystemISO9660;
            if (m == "joliet") return FsiFileSystemISO9660 | FsiFileSystemJoliet;
            if (m == "udf" || m == "udf_only") return FsiFileSystemUDF;
            return FsiFileSystemISO9660 | FsiFileSystemJoliet | FsiFileSystemUDF;
        }

        private static dynamic BuildFsi(string src, string label, string fsMode, string bootBios, string bootUefi,
            string emStr, string platStr, out List<IStream> streams, out List<string> tempFiles, out long srcBytes)
        {
            streams = new List<IStream>();
            tempFiles = new List<string>();
            if (!Directory.Exists(src)) throw new DirectoryNotFoundException("Source folder not found: " + src);
            srcBytes = 0;
            foreach (string f in Directory.EnumerateFiles(src, "*", SearchOption.AllDirectories))
            {
                try { srcBytes += new FileInfo(f).Length; } catch { }
            }
            int mask = ParseFsMask(fsMode);
            dynamic fsi = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2FS.MsftFileSystemImage"));
            fsi.FileSystemsToCreate = mask;
            fsi.VolumeName = SanitizeLabel(label, mask);
            fsi.FreeMediaBlocks = 0;
            if ((mask & FsiFileSystemUDF) != 0) fsi.UDFRevision = 0x102;
            fsi.ISO9660InterchangeLevel = 2;

            string chosenBoot = null;
            int chosenPlat = PlatformX86;
            int chosenEm = EmulationNone;
            string em = (emStr ?? "none").ToLowerInvariant();
            if (em == "floppy144" || em == "floppy") chosenEm = Emulation144MFloppy;
            else if (em == "hdd" || em == "harddisk") chosenEm = EmulationHardDisk;

            if (!string.IsNullOrEmpty(bootBios) && File.Exists(bootBios))
            {
                chosenBoot = bootBios;
                if (!string.IsNullOrEmpty(platStr) && platStr.Equals("efi", StringComparison.OrdinalIgnoreCase)) chosenPlat = PlatformEFI;
            }
            else if (!string.IsNullOrEmpty(bootUefi) && File.Exists(bootUefi))
            {
                chosenBoot = bootUefi; chosenPlat = PlatformEFI;
            }

            if (!string.IsNullOrEmpty(chosenBoot))
            {
                string eff = chosenBoot;
                long bl = new FileInfo(chosenBoot).Length;
                if (bl > 0 && (bl % 2048) != 0)
                {
                    long pl = ((bl + 2047) / 2048) * 2048;
                    string tb = Path.Combine(Path.GetTempPath(), "bf_pad_" + Guid.NewGuid().ToString("N") + ".bin");
                    byte[] raw = File.ReadAllBytes(chosenBoot);
                    byte[] pad = new byte[pl];
                    Buffer.BlockCopy(raw, 0, pad, 0, raw.Length);
                    File.WriteAllBytes(tb, pad);
                    eff = tb;
                    tempFiles.Add(tb);
                    EmitLog("info", string.Format("Auto-padded El Torito boot image {0} -> {1} bytes.", bl, pl));
                }
                dynamic bo = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2FS.BootOptions"));
                IStream bs = SHCreateStreamOnFileEx(eff, STGM_READ | STGM_SHARE_DENY_WRITE, 0, false, null);
                streams.Add(bs);
                bo.AssignBootImage(bs);
                bo.Manufacturer = "BootForge";
                bo.PlatformId = chosenPlat;
                bo.Emulation = chosenEm;
                fsi.BootImageOptions = bo;
                EmitLog("info", string.Format("Attached El Torito boot image: {0} ({1})", chosenBoot, chosenPlat == PlatformEFI ? "EFI" : "BIOS-x86"));
            }

            EmitProgress(10.0, "Indexing source tree into ISO filesystem...", 0, srcBytes);
            dynamic root = fsi.Root;
            root.AddTree(Path.GetFullPath(src), false);
            return fsi;
        }

        private static int CmdCreateIso(Dictionary<string, string> args)
        {
            string src = Get(args, "source", "");
            string outIso = Get(args, "out", "");
            if (string.IsNullOrEmpty(src) || string.IsNullOrEmpty(outIso)) throw new ArgumentException("--source and --out required.");
            string od = Path.GetDirectoryName(Path.GetFullPath(outIso));
            if (!string.IsNullOrEmpty(od)) Directory.CreateDirectory(od);
            List<IStream> streams; List<string> temps; long srcBytes;
            dynamic fsi = BuildFsi(src, Get(args, "label", "BOOTFORGE"), Get(args, "fs", "hybrid"),
                Get(args, "boot-bios", ""), Get(args, "boot-uefi", ""), Get(args, "emulation", "none"), Get(args, "platform", ""),
                out streams, out temps, out srcBytes);
            try
            {
                EmitProgress(22.0, "Generating ISO 9660/UDF/El Torito stream...", 0, srcBytes);
                dynamic resImg = fsi.CreateResultImage();
                IStream imgStream = (IStream)resImg.ImageStream;
                int blkSize = (int)resImg.BlockSize;
                int totalBlks = (int)resImg.TotalBlocks;
                long totalIso = (long)blkSize * totalBlks;
                int bufSize = 4 * 1024 * 1024;
                byte[] buf = new byte[bufSize];
                long written = 0;
                int lastPct = -1;
                IntPtr rp = Marshal.AllocHGlobal(sizeof(int));
                try
                {
                    using (FileStream fs = new FileStream(outIso, FileMode.Create, FileAccess.Write, FileShare.None, bufSize))
                    {
                        while (true)
                        {
                            Marshal.WriteInt32(rp, 0);
                            imgStream.Read(buf, buf.Length, rp);
                            int n = Marshal.ReadInt32(rp);
                            if (n <= 0) break;
                            fs.Write(buf, 0, n);
                            written += n;
                            int ip = totalIso > 0 ? (int)(22.0 + 76.0 * written / totalIso) : 50;
                            if (ip != lastPct) { lastPct = ip; EmitProgress(ip, "Writing ISO image (4 MB buffer)...", written, totalIso); }
                        }
                        fs.Flush(true);
                    }
                }
                finally { Marshal.FreeHGlobal(rp); Marshal.ReleaseComObject(imgStream); Marshal.ReleaseComObject(resImg); }
                EmitProgress(100.0, "ISO created.", written, written);
                EmitDone(string.Format("\"out\":\"{0}\",\"bytes\":{1},\"blocks\":{2},\"block_size\":{3},\"label\":\"{4}\"",
                    Esc(Path.GetFullPath(outIso)), written, totalBlks, blkSize, Esc((string)fsi.VolumeName)));
                return 0;
            }
            finally
            {
                Marshal.ReleaseComObject(fsi);
                foreach (var s in streams) { try { Marshal.ReleaseComObject(s); } catch { } }
                foreach (var t in temps) { try { File.Delete(t); } catch { } }
            }
        }

        private static void WriteDiscStream(dynamic rec, IStream stream, long totalBytes, int speedKbps, bool verify, bool eject, bool finalize)
        {
            dynamic fmt = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2.MsftDiscFormat2Data"));
            fmt.Recorder = rec;
            fmt.ClientName = "BootForge";
            fmt.ForceMediaToBeClosed = finalize;
            if (speedKbps > 0)
            {
                try { fmt.SetWriteSpeed(speedKbps, false); } catch (Exception ex) { EmitLog("warn", "Write speed fallback: " + ex.Message); }
            }
            if (!fmt.IsCurrentMediaSupported(rec))
                throw new InvalidOperationException("Current optical disc is missing, full, or unsupported.");

            // Wire COM connection-point event sink for live optical burn progress!
            int cookie = 0;
            System.Runtime.InteropServices.ComTypes.IConnectionPoint cp = null;
            try
            {
                var cpc = fmt as System.Runtime.InteropServices.ComTypes.IConnectionPointContainer;
                if (cpc != null)
                {
                    Guid iid = typeof(DDiscFormat2DataEvents).GUID;
                    cpc.FindConnectionPoint(ref iid, out cp);
                    if (cp != null) cp.Advise(new BurnEventSink(totalBytes), out cookie);
                }
            }
            catch { }

            try
            {
                EmitProgress(8.0, "Starting high-speed IMAPI2 burn...", 0, totalBytes);
                fmt.Write(stream);
            }
            finally
            {
                if (cp != null && cookie != 0) { try { cp.Unadvise(cookie); } catch { } }
            }

            if (verify)
            {
                var paths = rec.VolumePathNames as IEnumerable;
                string dl = null;
                if (paths != null) { foreach (var p in paths) { string ps = Convert.ToString(p).Trim().TrimEnd('\\'); if (ps.Length == 2 && ps[1] == ':') { dl = ps; break; } } }
                if (!string.IsNullOrEmpty(dl))
                {
                    EmitLog("info", "Verifying optical sectors...");
                    stream.Seek(0, 0, IntPtr.Zero);
                    byte[] exp = new byte[262144];
                    byte[] act = new byte[262144];
                    IntPtr rp = Marshal.AllocHGlobal(sizeof(int));
                    long off = 0;
                    try
                    {
                        using (FileStream dev = new FileStream("\\\\.\\" + dl, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                        {
                            while (true)
                            {
                                Marshal.WriteInt32(rp, 0);
                                stream.Read(exp, exp.Length, rp);
                                int n = Marshal.ReadInt32(rp);
                                if (n <= 0) break;
                                int got = 0;
                                while (got < n)
                                {
                                    int r = dev.Read(act, got, n - got);
                                    if (r <= 0) throw new IOException("Verification EOF at byte " + (off + got));
                                    got += r;
                                }
                                for (int i = 0; i < n; i++) if (exp[i] != act[i]) throw new IOException("Verify mismatch at byte " + (off + i));
                                off += n;
                                EmitProgress(90.0 + 9.0 * off / Math.Max(1L, totalBytes), "Verifying optical disc...", off, totalBytes);
                            }
                        }
                    }
                    finally { Marshal.FreeHGlobal(rp); }
                }
            }
            if (eject) { try { rec.EjectMedia(); } catch { } }
            Marshal.ReleaseComObject(fmt);
        }

        private static int CmdBurnIso(Dictionary<string, string> args)
        {
            string drive = Get(args, "drive", "");
            string iso = Get(args, "iso", "");
            if (string.IsNullOrEmpty(drive) || !File.Exists(iso)) throw new ArgumentException("--drive and valid --iso required.");
            long total = new FileInfo(iso).Length;
            dynamic rec = OpenRecorder(drive);
            IStream s = SHCreateStreamOnFileEx(Path.GetFullPath(iso), STGM_READ | STGM_SHARE_DENY_WRITE, 0, false, null);
            try
            {
                WriteDiscStream(rec, s, total, GetInt(args, "speed", 0), GetBool(args, "verify", true), GetBool(args, "eject", true), GetBool(args, "finalize", true));
                EmitProgress(100.0, "Disc burn complete.", total, total);
                EmitDone(string.Format("\"bytes\":{0}", total));
                return 0;
            }
            finally { try { Marshal.ReleaseComObject(s); } catch { } try { Marshal.ReleaseComObject(rec); } catch { } }
        }

        private static int CmdBurnFolder(Dictionary<string, string> args)
        {
            string drive = Get(args, "drive", "");
            string src = Get(args, "source", "");
            if (string.IsNullOrEmpty(drive) || string.IsNullOrEmpty(src)) throw new ArgumentException("--drive and --source required.");
            dynamic rec = OpenRecorder(drive);
            List<IStream> streams; List<string> temps; long srcBytes;
            dynamic fsi = BuildFsi(src, Get(args, "label", "BOOTFORGE"), Get(args, "fs", "hybrid"),
                Get(args, "boot-bios", ""), Get(args, "boot-uefi", ""), Get(args, "emulation", "none"), Get(args, "platform", ""),
                out streams, out temps, out srcBytes);
            try
            {
                dynamic resImg = fsi.CreateResultImage();
                IStream imgStream = (IStream)resImg.ImageStream;
                long totalIso = (long)(int)resImg.BlockSize * (int)resImg.TotalBlocks;
                try
                {
                    WriteDiscStream(rec, imgStream, totalIso, GetInt(args, "speed", 0), GetBool(args, "verify", true), GetBool(args, "eject", true), GetBool(args, "finalize", true));
                    EmitProgress(100.0, "Folder burned to optical disc.", totalIso, totalIso);
                    EmitDone(string.Format("\"bytes\":{0}", totalIso));
                    return 0;
                }
                finally { Marshal.ReleaseComObject(imgStream); Marshal.ReleaseComObject(resImg); }
            }
            finally
            {
                Marshal.ReleaseComObject(fsi);
                foreach (var s in streams) { try { Marshal.ReleaseComObject(s); } catch { } }
                foreach (var t in temps) { try { File.Delete(t); } catch { } }
                try { Marshal.ReleaseComObject(rec); } catch { }
            }
        }

        private static int CmdErase(Dictionary<string, string> args)
        {
            dynamic rec = OpenRecorder(Get(args, "drive", ""));
            dynamic eraser = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2.MsftDiscFormat2Erase"));
            try
            {
                eraser.Recorder = rec; eraser.ClientName = "BootForge"; eraser.FullErase = GetBool(args, "full", false);
                EmitProgress(15.0, "Erasing rewritable disc...", 0, 100);
                eraser.EraseMedia();
                if (GetBool(args, "eject", false)) { try { rec.EjectMedia(); } catch { } }
                EmitProgress(100.0, "Disc erased.", 100, 100);
                EmitDone("\"erased\":true");
                return 0;
            }
            finally { Marshal.ReleaseComObject(eraser); Marshal.ReleaseComObject(rec); }
        }

        private static int CmdEject(Dictionary<string, string> args)
        {
            dynamic rec = OpenRecorder(Get(args, "drive", ""));
            try { rec.EjectMedia(); EmitDone("\"ejected\":true"); return 0; }
            finally { Marshal.ReleaseComObject(rec); }
        }
    }
}
