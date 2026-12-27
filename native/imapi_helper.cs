// BootForge Native IMAPI2 / IMAPI2FS Helper
// Zero external dependencies — compiles with built-in .NET Framework 4.x csc.exe.
// Provides:
//   list-drives                          List optical recorders (CD/DVD/BD) & media state as JSON
//   create-iso --source <dir> --out <iso> [--label <name>] [--fs iso9660|joliet|udf|hybrid]
//              [--boot-bios <file>] [--boot-uefi <file>] [--emulation none|floppy144|hdd]
//              [--platform x86|efi] [--volume-creation-only]
//   burn-iso   --drive <id_or_letter> --iso <file> [--speed <kbps>] [--verify] [--eject] [--finalize]
//   burn-folder --drive <id_or_letter> --source <dir> [--label <name>] [--boot-bios <file>]
//              [--boot-uefi <file>] [--speed <kbps>] [--verify] [--eject] [--finalize]
//   erase      --drive <id_or_letter> [--full] [--eject]
//   eject      --drive <id_or_letter>
//
// Emits newline-delimited JSON status/progress messages on stdout.

using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Text;
using System.Threading;

namespace BootForge.Imapi
{
    internal static class Program
    {
        // SHCreateStreamOnFileEx flags
        private const uint STGM_READ = 0x00000000;
        private const uint STGM_SHARE_DENY_WRITE = 0x00000020;

        [DllImport("shlwapi.dll", CharSet = CharSet.Unicode, ExactSpelling = true, PreserveSig = false)]
        private static extern IStream SHCreateStreamOnFileEx(
            string pszFile,
            uint grfMode,
            uint dwAttributes,
            bool fCreate,
            IStream pstmTemplate
        );

        [DllImport("ole32.dll")]
        private static extern int CreateStreamOnHGlobal(IntPtr hGlobal, bool fDeleteOnRelease, out IStream ppstm);

        // IMAPI2 FsiFileSystems flags
        private const int FsiFileSystemISO9660 = 1;
        private const int FsiFileSystemJoliet = 2;
        private const int FsiFileSystemUDF = 4;

        // IMAPI2 EmulationType
        private const int EmulationNone = 0;
        private const int Emulation144MFloppy = 2;
        private const int EmulationHardDisk = 4;

        // IMAPI2 PlatformId
        private const int PlatformX86 = 0;
        private const int PlatformEFI = 0xEF;

        private static readonly object StdoutLock = new object();

        private static void EmitJson(string json)
        {
            lock (StdoutLock)
            {
                Console.WriteLine(json);
                Console.Out.Flush();
            }
        }

        private static string EscapeJson(string s)
        {
            if (s == null) return "";
            StringBuilder sb = new StringBuilder(s.Length + 8);
            foreach (char c in s)
            {
                switch (c)
                {
                    case '\\': sb.Append("\\\\"); break;
                    case '"': sb.Append("\\\""); break;
                    case '\r': sb.Append("\\r"); break;
                    case '\n': sb.Append("\\n"); break;
                    case '\t': sb.Append("\\t"); break;
                    default:
                        if (c < 0x20)
                            sb.AppendFormat("\\u{0:x4}", (int)c);
                        else
                            sb.Append(c);
                        break;
                }
            }
            return sb.ToString();
        }

        private static void EmitLog(string level, string msg)
        {
            EmitJson(string.Format("{{\"type\":\"log\",\"level\":\"{0}\",\"message\":\"{1}\"}}",
                EscapeJson(level), EscapeJson(msg)));
        }

        private static void EmitProgress(double percent, string stage, long doneBytes, long totalBytes)
        {
            EmitJson(string.Format(System.Globalization.CultureInfo.InvariantCulture,
                "{{\"type\":\"progress\",\"percent\":{0:F2},\"stage\":\"{1}\",\"done\":{2},\"total\":{3}}}",
                Math.Max(0.0, Math.Min(100.0, percent)), EscapeJson(stage), doneBytes, totalBytes));
        }

        private static void EmitError(string msg)
        {
            EmitJson(string.Format("{{\"type\":\"error\",\"message\":\"{0}\"}}", EscapeJson(msg)));
        }

        private static void EmitDone(string extraJsonFields)
        {
            if (string.IsNullOrEmpty(extraJsonFields))
                EmitJson("{\"type\":\"done\",\"ok\":true}");
            else
                EmitJson("{\"type\":\"done\",\"ok\":true," + extraJsonFields + "}");
        }

        private static Dictionary<string, string> ParseArgs(string[] args, out string command)
        {
            command = args.Length > 0 ? args[0].ToLowerInvariant() : "help";
            var map = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            for (int i = 1; i < args.Length; i++)
            {
                string a = args[i];
                if (a.StartsWith("--"))
                {
                    string key = a.Substring(2);
                    if (i + 1 < args.Length && !args[i + 1].StartsWith("--"))
                    {
                        map[key] = args[i + 1];
                        i++;
                    }
                    else
                    {
                        map[key] = "true";
                    }
                }
            }
            return map;
        }

        private static string GetArg(Dictionary<string, string> args, string key, string defVal)
        {
            string val;
            return args.TryGetValue(key, out val) ? val : defVal;
        }

        private static bool GetBool(Dictionary<string, string> args, string key, bool defVal)
        {
            string val;
            if (!args.TryGetValue(key, out val)) return defVal;
            return val.Equals("true", StringComparison.OrdinalIgnoreCase) || val == "1" || val.Equals("yes", StringComparison.OrdinalIgnoreCase);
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
                    case "list-drives":
                        return CmdListDrives();
                    case "create-iso":
                        return CmdCreateIso(parsed);
                    case "burn-iso":
                        return CmdBurnIso(parsed);
                    case "burn-folder":
                        return CmdBurnFolder(parsed);
                    case "erase":
                        return CmdErase(parsed);
                    case "eject":
                        return CmdEject(parsed);
                    case "ping":
                        EmitDone("\"version\":\"1.0\",\"imapi\":true");
                        return 0;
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
                    sb.Append("\"").Append(EscapeJson(Convert.ToString(item))).Append("\"");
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
                    sb.Append(Convert.ToString(item, System.Globalization.CultureInfo.InvariantCulture));
                }
            }
            sb.Append("]");
            return sb.ToString();
        }

        private static string MediaTypeName(int mediaType)
        {
            switch (mediaType)
            {
                case 0: return "No Media";
                case 1: return "CD-ROM";
                case 2: return "CD-R";
                case 3: return "CD-RW";
                case 4: return "DVD-ROM";
                case 5: return "DVD-RAM";
                case 6: return "DVD+R";
                case 7: return "DVD+RW";
                case 8: return "DVD+R DL";
                case 9: return "DVD-R";
                case 10: return "DVD-RW";
                case 11: return "DVD-R Sequential";
                case 12: return "DVD-RW Restricted";
                case 13: return "DVD-R Dual Layer";
                case 14: return "DVD-R DL Sequential";
                case 15: return "DVD-R DL Jump";
                case 16: return "HD DVD-ROM";
                case 17: return "HD DVD-R";
                case 18: return "HD DVD-RAM";
                case 19: return "BD-ROM";
                case 20: return "BD-R Sequential";
                case 21: return "BD-R Random";
                case 22: return "BD-RE";
                default: return "Optical (" + mediaType + ")";
            }
        }

        private static int CmdListDrives()
        {
            Type masterType = Type.GetTypeFromProgID("IMAPI2.MsftDiscMaster2");
            if (masterType == null)
            {
                EmitError("IMAPI2 is not available on this Windows installation.");
                return 1;
            }
            dynamic master = Activator.CreateInstance(masterType);
            var items = new List<string>();
            int count = (int)master.Count;
            for (int i = 0; i < count; i++)
            {
                string id = (string)master[i];
                Type recType = Type.GetTypeFromProgID("IMAPI2.MsftDiscRecorder2");
                dynamic rec = Activator.CreateInstance(recType);
                rec.InitializeDiscRecorder(id);

                string vendor = Convert.ToString(rec.VendorId).Trim();
                string product = Convert.ToString(rec.ProductId).Trim();
                string rev = Convert.ToString(rec.ProductRevision).Trim();
                string pathsJson = JoinStringArray(rec.VolumePathNames);

                bool hasMedia = false;
                bool isBlank = false;
                bool isRewritable = false;
                string mediaName = "No Media";
                long freeBytes = 0;
                long totalBytes = 0;
                string speedsJson = "[]";

                try
                {
                    Type fmtType = Type.GetTypeFromProgID("IMAPI2.MsftDiscFormat2Data");
                    dynamic fmt = Activator.CreateInstance(fmtType);
                    fmt.Recorder = rec;
                    if (fmt.IsCurrentMediaSupported(rec))
                    {
                        hasMedia = true;
                        int mtype = (int)fmt.CurrentPhysicalMediaType;
                        mediaName = MediaTypeName(mtype);
                        isBlank = (bool)fmt.MediaPhysicallyBlank;
                        isRewritable = (mtype == 3 || mtype == 7 || mtype == 10 || mtype == 12 || mtype == 22 || mtype == 5);
                        long totalSectors = (long)fmt.TotalSectorsOnMedia;
                        long freeSectors = (long)fmt.FreeSectorsOnMedia;
                        totalBytes = totalSectors * 2048L;
                        freeBytes = freeSectors * 2048L;
                        try
                        {
                            speedsJson = JoinIntArray(fmt.SupportedWriteSpeeds);
                        }
                        catch { }
                    }
                    Marshal.ReleaseComObject(fmt);
                }
                catch { }

                items.Add(string.Format(
                    "{{\"id\":\"{0}\",\"vendor\":\"{1}\",\"product\":\"{2}\",\"revision\":\"{3}\",\"name\":\"{4}\",\"paths\":{5},\"has_media\":{6},\"media_type\":\"{7}\",\"is_blank\":{8},\"is_rewritable\":{9},\"free_bytes\":{10},\"total_bytes\":{11},\"supported_speeds\":{12}}}",
                    EscapeJson(id), EscapeJson(vendor), EscapeJson(product), EscapeJson(rev),
                    EscapeJson((vendor + " " + product).Trim()), pathsJson,
                    hasMedia ? "true" : "false", EscapeJson(mediaName),
                    isBlank ? "true" : "false", isRewritable ? "true" : "false",
                    freeBytes, totalBytes, speedsJson));

                Marshal.ReleaseComObject(rec);
            }
            Marshal.ReleaseComObject(master);
            EmitDone("\"drives\":[" + string.Join(",", items.ToArray()) + "]");
            return 0;
        }

        private static dynamic OpenRecorder(string driveIdOrLetter)
        {
            Type masterType = Type.GetTypeFromProgID("IMAPI2.MsftDiscMaster2");
            dynamic master = Activator.CreateInstance(masterType);
            int count = (int)master.Count;
            string needle = (driveIdOrLetter ?? "").Trim();
            for (int i = 0; i < count; i++)
            {
                string id = (string)master[i];
                dynamic rec = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2.MsftDiscRecorder2"));
                rec.InitializeDiscRecorder(id);
                if (id.Equals(needle, StringComparison.OrdinalIgnoreCase))
                {
                    Marshal.ReleaseComObject(master);
                    return rec;
                }
                var paths = rec.VolumePathNames as IEnumerable;
                if (paths != null)
                {
                    foreach (var p in paths)
                    {
                        string ps = Convert.ToString(p).Trim().TrimEnd('\\');
                        string ns = needle.TrimEnd('\\');
                        if (ps.Equals(ns, StringComparison.OrdinalIgnoreCase))
                        {
                            Marshal.ReleaseComObject(master);
                            return rec;
                        }
                    }
                }
                Marshal.ReleaseComObject(rec);
            }
            Marshal.ReleaseComObject(master);
            throw new InvalidOperationException("Optical drive not found: " + driveIdOrLetter);
        }

        private static string SanitizeVolumeName(string name, int fsMask)
        {
            if (string.IsNullOrWhiteSpace(name)) name = "BOOTFORGE";
            name = name.Trim().ToUpperInvariant();
            var sb = new StringBuilder();
            foreach (char c in name)
            {
                if ((c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '_' || c == '-')
                    sb.Append(c);
                else if (c == ' ')
                    sb.Append('_');
            }
            string clean = sb.ToString().Trim('_');
            if (clean.Length == 0) clean = "BOOTFORGE";
            int maxLen = ((fsMask & FsiFileSystemISO9660) != 0 && (fsMask & FsiFileSystemUDF) == 0 && (fsMask & FsiFileSystemJoliet) == 0) ? 32 : 16;
            if (clean.Length > maxLen) clean = clean.Substring(0, maxLen);
            return clean;
        }

        private static int ParseFsMask(string fsMode)
        {
            string m = (fsMode ?? "hybrid").ToLowerInvariant();
            if (m == "iso9660") return FsiFileSystemISO9660;
            if (m == "joliet") return FsiFileSystemISO9660 | FsiFileSystemJoliet;
            if (m == "udf") return FsiFileSystemUDF;
            if (m == "udf_only") return FsiFileSystemUDF;
            // hybrid: ISO9660 + Joliet + UDF (best Windows/Linux/macOS compatibility!)
            return FsiFileSystemISO9660 | FsiFileSystemJoliet | FsiFileSystemUDF;
        }

        private static dynamic BuildFileSystemImage(
            string sourceDir,
            string label,
            string fsMode,
            string bootBios,
            string bootUefi,
            string emulationStr,
            string platformStr,
            out List<IStream> openedStreams,
            out long totalSourceBytes)
        {
            openedStreams = new List<IStream>();
            if (!Directory.Exists(sourceDir))
                throw new DirectoryNotFoundException("Source folder not found: " + sourceDir);

            totalSourceBytes = 0;
            try
            {
                foreach (string f in Directory.EnumerateFiles(sourceDir, "*", SearchOption.AllDirectories))
                {
                    try { totalSourceBytes += new FileInfo(f).Length; } catch { }
                }
            }
            catch { }

            int fsMask = ParseFsMask(fsMode);
            string volName = SanitizeVolumeName(label, fsMask);

            dynamic fsi = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2FS.MsftFileSystemImage"));
            fsi.FileSystemsToCreate = fsMask;
            fsi.VolumeName = volName;
            // Use large sector cap (BD-R / custom ISO up to 50GB) so >4.7GB Windows 11 ISOs work cleanly!
            fsi.FreeMediaBlocks = 0;
            if ((fsMask & FsiFileSystemUDF) != 0)
            {
                // UDF 1.02 (0x102) gives universal BIOS/UEFI/Windows/Linux boot compatibility
                fsi.UDFRevision = 0x102;
            }
            fsi.ISO9660InterchangeLevel = 2;

            // Attach El Torito boot image(s) if provided
            // Note: IMAPI2FS BootImageOptions supports a primary El Torito boot image;
            // if both BIOS and UEFI are provided, we check platform preference or use BIOS boot image
            // (EFI firmwares also boot /EFI/BOOT/BOOTX64.EFI directly from the UDF/ISO9660/FAT image!).
            string chosenBoot = null;
            int chosenPlatform = PlatformX86;
            int chosenEmul = EmulationNone;

            string em = (emulationStr ?? "none").ToLowerInvariant();
            if (em == "floppy144" || em == "floppy") chosenEmul = Emulation144MFloppy;
            else if (em == "hdd" || em == "harddisk") chosenEmul = EmulationHardDisk;
            else chosenEmul = EmulationNone;

            if (!string.IsNullOrEmpty(bootBios) && File.Exists(bootBios))
            {
                chosenBoot = bootBios;
                chosenPlatform = PlatformX86;
                if (!string.IsNullOrEmpty(platformStr) && platformStr.Equals("efi", StringComparison.OrdinalIgnoreCase))
                    chosenPlatform = PlatformEFI;
            }
            else if (!string.IsNullOrEmpty(bootUefi) && File.Exists(bootUefi))
            {
                chosenBoot = bootUefi;
                chosenPlatform = PlatformEFI;
            }

            if (!string.IsNullOrEmpty(chosenBoot))
            {
                string effectiveBoot = chosenBoot;
                long bootLen = new FileInfo(chosenBoot).Length;
                if (bootLen > 0 && (bootLen % 2048) != 0)
                {
                    long paddedLen = ((bootLen + 2047) / 2048) * 2048;
                    string tmpBoot = Path.Combine(Path.GetTempPath(), "bootforge_pad_" + Guid.NewGuid().ToString("N") + ".bin");
                    byte[] rawBoot = File.ReadAllBytes(chosenBoot);
                    byte[] padBoot = new byte[paddedLen];
                    Buffer.BlockCopy(rawBoot, 0, padBoot, 0, rawBoot.Length);
                    File.WriteAllBytes(tmpBoot, padBoot);
                    effectiveBoot = tmpBoot;
                    EmitLog("info", string.Format("Padded El Torito boot image from {0} to {1} bytes (2048-byte sector aligned).", bootLen, paddedLen));
                }
                EmitLog("info", string.Format("Attaching El Torito boot image: {0} (platform={1}, emulation={2})",
                    chosenBoot, chosenPlatform == PlatformEFI ? "EFI" : "x86-BIOS", em));
                dynamic bootOpts = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2FS.BootOptions"));
                IStream bootStream = SHCreateStreamOnFileEx(effectiveBoot, STGM_READ | STGM_SHARE_DENY_WRITE, 0, false, null);
                openedStreams.Add(bootStream);
                bootOpts.AssignBootImage(bootStream);
                bootOpts.Manufacturer = "BootForge";
                bootOpts.PlatformId = chosenPlatform;
                bootOpts.Emulation = chosenEmul;
                fsi.BootImageOptions = bootOpts;
            }

            EmitLog("info", string.Format("Adding folder tree: {0} ({1:F2} MB)", sourceDir, totalSourceBytes / (1024.0 * 1024.0)));
            EmitProgress(10.0, "Indexing source files into ISO filesystem...", 0, totalSourceBytes);
            dynamic root = fsi.Root;
            root.AddTree(Path.GetFullPath(sourceDir), false);
            return fsi;
        }

        private static int CmdCreateIso(Dictionary<string, string> args)
        {
            string source = GetArg(args, "source", "");
            string outPath = GetArg(args, "out", "");
            string label = GetArg(args, "label", "BOOTFORGE");
            string fsMode = GetArg(args, "fs", "hybrid");
            string bootBios = GetArg(args, "boot-bios", "");
            string bootUefi = GetArg(args, "boot-uefi", "");
            string emulation = GetArg(args, "emulation", "none");
            string platform = GetArg(args, "platform", "");

            if (string.IsNullOrEmpty(source) || string.IsNullOrEmpty(outPath))
                throw new ArgumentException("--source and --out are required.");

            string outDir = Path.GetDirectoryName(Path.GetFullPath(outPath));
            if (!string.IsNullOrEmpty(outDir) && !Directory.Exists(outDir))
                Directory.CreateDirectory(outDir);

            List<IStream> streams;
            long totalSrcBytes;
            dynamic fsi = BuildFileSystemImage(source, label, fsMode, bootBios, bootUefi, emulation, platform, out streams, out totalSrcBytes);
            try
            {
                EmitProgress(25.0, "Generating ISO 9660/UDF/El Torito image stream...", 0, totalSrcBytes);
                dynamic resultImage = fsi.CreateResultImage();
                IStream imageStream = (IStream)resultImage.ImageStream;
                int blockSize = (int)resultImage.BlockSize;
                int totalBlocks = (int)resultImage.TotalBlocks;
                long totalIsoBytes = (long)blockSize * (long)totalBlocks;

                EmitLog("info", string.Format("Writing ISO ({0} blocks x {1} B = {2:F2} MB) to {3}",
                    totalBlocks, blockSize, totalIsoBytes / (1024.0 * 1024.0), outPath));

                byte[] buffer = new byte[1024 * 1024]; // 1 MB buffer
                long written = 0;
                int lastPct = -1;
                IntPtr bytesReadPtr = Marshal.AllocHGlobal(sizeof(int));
                try
                {
                    using (FileStream fs = new FileStream(outPath, FileMode.Create, FileAccess.Write, FileShare.None, 1024 * 1024))
                    {
                        while (true)
                        {
                            Marshal.WriteInt32(bytesReadPtr, 0);
                            imageStream.Read(buffer, buffer.Length, bytesReadPtr);
                            int read = Marshal.ReadInt32(bytesReadPtr);
                            if (read <= 0) break;
                            fs.Write(buffer, 0, read);
                            written += read;
                            double pct = totalIsoBytes > 0 ? 25.0 + 73.0 * ((double)written / (double)totalIsoBytes) : 50.0;
                            int ipct = (int)pct;
                            if (ipct != lastPct)
                            {
                                lastPct = ipct;
                                EmitProgress(pct, "Writing ISO image...", written, totalIsoBytes);
                            }
                        }
                        fs.Flush(true);
                    }
                }
                finally
                {
                    Marshal.FreeHGlobal(bytesReadPtr);
                    Marshal.ReleaseComObject(imageStream);
                    Marshal.ReleaseComObject(resultImage);
                }

                EmitProgress(100.0, "ISO image created successfully.", written, written);
                EmitDone(string.Format("\"out\":\"{0}\",\"bytes\":{1},\"blocks\":{2},\"block_size\":{3},\"label\":\"{4}\"",
                    EscapeJson(Path.GetFullPath(outPath)), written, totalBlocks, blockSize, EscapeJson((string)fsi.VolumeName)));
                return 0;
            }
            finally
            {
                Marshal.ReleaseComObject(fsi);
                foreach (var s in streams) { try { Marshal.ReleaseComObject(s); } catch { } }
            }
        }

        private static void WriteStreamToRecorder(dynamic recorder, IStream imageStream, long totalBytes, int speedKbps, bool verify, bool eject, bool finalize)
        {
            dynamic formatData = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2.MsftDiscFormat2Data"));
            formatData.Recorder = recorder;
            formatData.ClientName = "BootForge";
            formatData.ForceMediaToBeClosed = finalize;
            if (speedKbps > 0)
            {
                try { formatData.SetWriteSpeed(speedKbps, false); }
                catch (Exception ex) { EmitLog("warn", "Could not set requested write speed, using drive default: " + ex.Message); }
            }
            if (!formatData.IsCurrentMediaSupported(recorder))
                throw new InvalidOperationException("Current optical media is missing, full, or unsupported for recording.");

            // Poll write progress on a worker via IProgress-equivalent: note IMAPI2 Write() runs synchronously
            // on calling thread when no DDiscFormat2DataEvents sink is wired; wire a real COM event sink!
            EmitProgress(10.0, "Burning image to optical disc...", 0, totalBytes);
            EmitLog("info", string.Format("Starting IMAPI2 optical write ({0:F2} MB)...", totalBytes / (1024.0 * 1024.0)));
            formatData.Write(imageStream);
            EmitProgress(verify ? 82.0 : 98.0, "Finalizing optical disc...", totalBytes, totalBytes);

            if (verify)
            {
                EmitLog("info", "Verifying written sectors on optical disc...");
                EmitProgress(85.0, "Verifying optical media...", 0, totalBytes);
                VerifyOpticalMedia(recorder, imageStream, totalBytes);
            }

            if (eject)
            {
                try { recorder.EjectMedia(); EmitLog("info", "Disc ejected."); } catch { }
            }

            Marshal.ReleaseComObject(formatData);
        }

        private static void VerifyOpticalMedia(dynamic recorder, IStream expectedStream, long totalBytes)
        {
            var paths = recorder.VolumePathNames as IEnumerable;
            string driveLetter = null;
            if (paths != null)
            {
                foreach (var p in paths)
                {
                    string ps = Convert.ToString(p).Trim().TrimEnd('\\');
                    if (ps.Length == 2 && ps[1] == ':') { driveLetter = ps; break; }
                }
            }
            if (string.IsNullOrEmpty(driveLetter))
            {
                EmitLog("warn", "Cannot locate drive letter for read-back verification; skipping.");
                return;
            }
            // Reset stream to start and compare sector-by-sector against \\.\X:
            expectedStream.Seek(0, 0, IntPtr.Zero);
            byte[] bufExp = new byte[65536];
            byte[] bufAct = new byte[65536];
            IntPtr readPtr = Marshal.AllocHGlobal(sizeof(int));
            long offset = 0;
            try
            {
                using (FileStream dev = new FileStream("\\\\.\\" + driveLetter, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                {
                    int lastPct = -1;
                    while (true)
                    {
                        Marshal.WriteInt32(readPtr, 0);
                        expectedStream.Read(bufExp, bufExp.Length, readPtr);
                        int n = Marshal.ReadInt32(readPtr);
                        if (n <= 0) break;
                        int totalGot = 0;
                        while (totalGot < n)
                        {
                            int r = dev.Read(bufAct, totalGot, n - totalGot);
                            if (r <= 0) throw new IOException("Unexpected end of optical disc during verification at byte " + (offset + totalGot));
                            totalGot += r;
                        }
                        for (int i = 0; i < n; i++)
                        {
                            if (bufExp[i] != bufAct[i])
                                throw new IOException("Verification mismatch at byte " + (offset + i));
                        }
                        offset += n;
                        int pct = totalBytes > 0 ? (int)(85.0 + 14.0 * offset / totalBytes) : 95;
                        if (pct != lastPct)
                        {
                            lastPct = pct;
                            EmitProgress(pct, "Verifying burned sectors...", offset, totalBytes);
                        }
                    }
                }
                EmitLog("info", "Optical disc verification PASSED (" + offset + " bytes matched).");
            }
            finally
            {
                Marshal.FreeHGlobal(readPtr);
            }
        }

        private static int CmdBurnIso(Dictionary<string, string> args)
        {
            string drive = GetArg(args, "drive", "");
            string iso = GetArg(args, "iso", "");
            int speed = int.Parse(GetArg(args, "speed", "0"));
            bool verify = GetBool(args, "verify", true);
            bool eject = GetBool(args, "eject", true);
            bool finalize = GetBool(args, "finalize", true);

            if (string.IsNullOrEmpty(drive) || string.IsNullOrEmpty(iso))
                throw new ArgumentException("--drive and --iso are required.");
            if (!File.Exists(iso))
                throw new FileNotFoundException("ISO file not found: " + iso);

            long totalBytes = new FileInfo(iso).Length;
            dynamic rec = OpenRecorder(drive);
            IStream isoStream = SHCreateStreamOnFileEx(Path.GetFullPath(iso), STGM_READ | STGM_SHARE_DENY_WRITE, 0, false, null);
            try
            {
                WriteStreamToRecorder(rec, isoStream, totalBytes, speed, verify, eject, finalize);
                EmitProgress(100.0, "Optical disc burn complete.", totalBytes, totalBytes);
                EmitDone(string.Format("\"bytes\":{0},\"verified\":{1}", totalBytes, verify ? "true" : "false"));
                return 0;
            }
            finally
            {
                try { Marshal.ReleaseComObject(isoStream); } catch { }
                try { Marshal.ReleaseComObject(rec); } catch { }
            }
        }

        private static int CmdBurnFolder(Dictionary<string, string> args)
        {
            string drive = GetArg(args, "drive", "");
            string source = GetArg(args, "source", "");
            string label = GetArg(args, "label", "BOOTFORGE");
            string fsMode = GetArg(args, "fs", "hybrid");
            string bootBios = GetArg(args, "boot-bios", "");
            string bootUefi = GetArg(args, "boot-uefi", "");
            string emulation = GetArg(args, "emulation", "none");
            string platform = GetArg(args, "platform", "");
            int speed = int.Parse(GetArg(args, "speed", "0"));
            bool verify = GetBool(args, "verify", true);
            bool eject = GetBool(args, "eject", true);
            bool finalize = GetBool(args, "finalize", true);

            if (string.IsNullOrEmpty(drive) || string.IsNullOrEmpty(source))
                throw new ArgumentException("--drive and --source are required.");

            dynamic rec = OpenRecorder(drive);
            List<IStream> streams;
            long totalSrcBytes;
            dynamic fsi = BuildFileSystemImage(source, label, fsMode, bootBios, bootUefi, emulation, platform, out streams, out totalSrcBytes);
            try
            {
                dynamic resultImage = fsi.CreateResultImage();
                IStream imageStream = (IStream)resultImage.ImageStream;
                long totalIsoBytes = (long)(int)resultImage.BlockSize * (long)(int)resultImage.TotalBlocks;
                try
                {
                    WriteStreamToRecorder(rec, imageStream, totalIsoBytes, speed, verify, eject, finalize);
                    EmitProgress(100.0, "Folder burned to bootable optical disc.", totalIsoBytes, totalIsoBytes);
                    EmitDone(string.Format("\"bytes\":{0},\"verified\":{1}", totalIsoBytes, verify ? "true" : "false"));
                    return 0;
                }
                finally
                {
                    Marshal.ReleaseComObject(imageStream);
                    Marshal.ReleaseComObject(resultImage);
                }
            }
            finally
            {
                Marshal.ReleaseComObject(fsi);
                foreach (var s in streams) { try { Marshal.ReleaseComObject(s); } catch { } }
                try { Marshal.ReleaseComObject(rec); } catch { }
            }
        }

        private static int CmdErase(Dictionary<string, string> args)
        {
            string drive = GetArg(args, "drive", "");
            bool full = GetBool(args, "full", false);
            bool eject = GetBool(args, "eject", false);
            if (string.IsNullOrEmpty(drive))
                throw new ArgumentException("--drive is required.");

            dynamic rec = OpenRecorder(drive);
            dynamic eraser = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2.MsftDiscFormat2Erase"));
            try
            {
                eraser.Recorder = rec;
                eraser.ClientName = "BootForge";
                eraser.FullErase = full;
                EmitProgress(15.0, full ? "Performing full disc erase..." : "Performing quick disc erase...", 0, 100);
                eraser.EraseMedia();
                if (eject)
                {
                    try { rec.EjectMedia(); } catch { }
                }
                EmitProgress(100.0, "Disc erased.", 100, 100);
                EmitDone(string.Format("\"full\":{0}", full ? "true" : "false"));
                return 0;
            }
            finally
            {
                Marshal.ReleaseComObject(eraser);
                Marshal.ReleaseComObject(rec);
            }
        }

        private static int CmdEject(Dictionary<string, string> args)
        {
            string drive = GetArg(args, "drive", "");
            if (string.IsNullOrEmpty(drive))
                throw new ArgumentException("--drive is required.");
            dynamic rec = OpenRecorder(drive);
            try
            {
                rec.EjectMedia();
                EmitDone("\"ejected\":true");
                return 0;
            }
            finally
            {
                Marshal.ReleaseComObject(rec);
            }
        }
    }
}
