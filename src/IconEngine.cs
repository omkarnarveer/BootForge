// BootForge Native 64-bit C# Edition — Embedded OS Icons, ISO Icon Extractor, ICNS Parser & autorun.inf
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.IO;
using System.Reflection;
using System.Text;
using System.Text.RegularExpressions;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using Microsoft.Win32;

namespace BootForge
{
    internal static class IconEngine
    {
        private static readonly Dictionary<string, byte[]> EmbeddedIcos = new Dictionary<string, byte[]>(StringComparer.OrdinalIgnoreCase);
        private static readonly Dictionary<string, ImageSource> PreviewCache = new Dictionary<string, ImageSource>(StringComparer.OrdinalIgnoreCase);
        private static bool _loaded;

        public static void Initialize()
        {
            if (_loaded) return;
            _loaded = true;
            Assembly asm = Assembly.GetExecutingAssembly();
            foreach (string resName in asm.GetManifestResourceNames())
            {
                // Format: "BootForge.ico.windows11.ico"
                if (resName.StartsWith("BootForge.ico.", StringComparison.OrdinalIgnoreCase) && resName.EndsWith(".ico", StringComparison.OrdinalIgnoreCase))
                {
                    string id = resName.Substring("BootForge.ico.".Length);
                    id = id.Substring(0, id.Length - 4);
                    using (Stream s = asm.GetManifestResourceStream(resName))
                    {
                        if (s != null)
                        {
                            using (MemoryStream ms = new MemoryStream()) { s.CopyTo(ms); EmbeddedIcos[id] = ms.ToArray(); }
                        }
                    }
                }
            }
            foreach (var entry in OsCatalog.All)
            {
                entry.Preview = GetOsPreview(entry.Id);
            }
        }

        public static byte[] GetEmbeddedIcoBytes(string osId)
        {
            Initialize();
            byte[] b;
            if (!string.IsNullOrEmpty(osId) && EmbeddedIcos.TryGetValue(osId, out b)) return b;
            if (EmbeddedIcos.TryGetValue("bootforge", out b)) return b;
            return null;
        }

        public static ImageSource GetOsPreview(string osId)
        {
            ImageSource cached;
            if (PreviewCache.TryGetValue(osId ?? "bootforge", out cached)) return cached;
            byte[] icoBytes = null;
            if (!string.IsNullOrEmpty(osId) && EmbeddedIcos.TryGetValue(osId, out icoBytes)) { }
            else if (EmbeddedIcos.TryGetValue("bootforge", out icoBytes)) { }
            if (icoBytes == null) return null;
            ImageSource img = LoadPreviewFromIcoBytes(icoBytes);
            PreviewCache[osId ?? "bootforge"] = img;
            return img;
        }

        public static ImageSource LoadPreviewFromIcoBytes(byte[] icoBytes)
        {
            try
            {
                // Extract the largest frame cleanly via WPF BitmapDecoder
                using (MemoryStream ms = new MemoryStream(icoBytes))
                {
                    IconBitmapDecoder dec = new IconBitmapDecoder(ms, BitmapCreateOptions.PreservePixelFormat, BitmapCacheOption.OnLoad);
                    BitmapFrame best = null;
                    int bestArea = 0;
                    foreach (BitmapFrame f in dec.Frames)
                    {
                        int area = f.PixelWidth * f.PixelHeight;
                        if (area > bestArea) { bestArea = area; best = f; }
                    }
                    if (best != null) { best.Freeze(); return best; }
                }
            }
            catch { }
            return null;
        }

        public static ImageSource LoadPreviewFromFile(string path)
        {
            if (string.IsNullOrEmpty(path) || !File.Exists(path)) return null;
            try { return LoadPreviewFromIcoBytes(File.ReadAllBytes(path)); }
            catch { return null; }
        }

        // ── Multi-resolution PNG-encoded Windows ICO Writer (256, 128, 64, 48, 32, 16) ──
        public static void SaveMultiResIco(Bitmap src, string outIco)
        {
            string dir = Path.GetDirectoryName(Path.GetFullPath(outIco));
            if (!string.IsNullOrEmpty(dir)) Directory.CreateDirectory(dir);

            int side = Math.Max(src.Width, src.Height);
            using (Bitmap sq = new Bitmap(side, side, System.Drawing.Imaging.PixelFormat.Format32bppArgb))
            {
                using (Graphics g = Graphics.FromImage(sq))
                {
                    g.Clear(System.Drawing.Color.Transparent);
                    g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                    g.DrawImage(src, (side - src.Width) / 2, (side - src.Height) / 2, src.Width, src.Height);
                }
                int[] sizes = new int[] { 256, 128, 64, 48, 32, 16 };
                var pngs = new List<byte[]>();
                foreach (int sz in sizes)
                {
                    using (Bitmap resized = new Bitmap(sz, sz, System.Drawing.Imaging.PixelFormat.Format32bppArgb))
                    {
                        using (Graphics g = Graphics.FromImage(resized))
                        {
                            g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                            g.SmoothingMode = SmoothingMode.HighQuality;
                            g.PixelOffsetMode = PixelOffsetMode.HighQuality;
                            g.DrawImage(sq, 0, 0, sz, sz);
                        }
                        using (MemoryStream ms = new MemoryStream())
                        {
                            resized.Save(ms, ImageFormat.Png);
                            pngs.Add(ms.ToArray());
                        }
                    }
                }
                using (FileStream fs = new FileStream(outIco, FileMode.Create, FileAccess.Write))
                using (BinaryWriter bw = new BinaryWriter(fs))
                {
                    bw.Write((ushort)0); // reserved
                    bw.Write((ushort)1); // ICO type
                    bw.Write((ushort)sizes.Length);
                    int offset = 6 + 16 * sizes.Length;
                    for (int i = 0; i < sizes.Length; i++)
                    {
                        byte dim = sizes[i] >= 256 ? (byte)0 : (byte)sizes[i];
                        bw.Write(dim); bw.Write(dim); bw.Write((byte)0); bw.Write((byte)0);
                        bw.Write((ushort)1); bw.Write((ushort)32);
                        bw.Write((uint)pngs[i].Length);
                        bw.Write((uint)offset);
                        offset += pngs[i].Length;
                    }
                    foreach (byte[] p in pngs) bw.Write(p);
                }
            }
        }

        // ── Apple .icns Parser (extracts largest embedded PNG frame) ─────────────────
        public static Bitmap ParseIcnsToBitmap(string icnsPath)
        {
            byte[] data = File.ReadAllBytes(icnsPath);
            if (data.Length < 8 || Encoding.ASCII.GetString(data, 0, 4) != "icns") return null;
            int totalLen = (data[4] << 24) | (data[5] << 16) | (data[6] << 8) | data[7];
            int pos = 8;
            Bitmap best = null;
            int bestArea = 0;
            while (pos + 8 <= Math.Min(data.Length, totalLen))
            {
                int elemLen = (data[pos + 4] << 24) | (data[pos + 5] << 16) | (data[pos + 6] << 8) | data[pos + 7];
                if (elemLen < 8 || pos + elemLen > data.Length) break;
                int pLen = elemLen - 8;
                if (pLen >= 8 && data[pos + 8] == 0x89 && data[pos + 9] == 0x50 && data[pos + 10] == 0x4E && data[pos + 11] == 0x47)
                {
                    try
                    {
                        using (MemoryStream ms = new MemoryStream(data, pos + 8, pLen))
                        using (Bitmap tmp = new Bitmap(ms))
                        {
                            int area = tmp.Width * tmp.Height;
                            if (area > bestArea)
                            {
                                bestArea = area;
                                if (best != null) best.Dispose();
                                best = new Bitmap(tmp);
                            }
                        }
                    }
                    catch { }
                }
                pos += elemLen;
            }
            return best;
        }

        // ── Extract embedded PE icon from .exe / .dll via Win32 PrivateExtractIconsW ─
        public static bool ExtractPeIconToIco(string pePath, string outIco)
        {
            if (!File.Exists(pePath)) return false;
            IntPtr[] icons = new IntPtr[1];
            uint[] ids = new uint[1];
            uint n = NativeWin32.PrivateExtractIconsW(pePath, 0, 256, 256, icons, ids, 1, 0);
            if (n == 0 || icons[0] == IntPtr.Zero) return false;
            try
            {
                using (Icon ic = Icon.FromHandle(icons[0]))
                using (Bitmap bmp = ic.ToBitmap())
                {
                    SaveMultiResIco(bmp, outIco);
                    return File.Exists(outIco) && new FileInfo(outIco).Length > 100;
                }
            }
            catch { return false; }
            finally { NativeWin32.DestroyIcon(icons[0]); }
        }

        public static bool ConvertAnyFileToIco(string srcPath, string outIco)
        {
            string ext = Path.GetExtension(srcPath).ToLowerInvariant();
            try
            {
                if (ext == ".exe" || ext == ".dll") return ExtractPeIconToIco(srcPath, outIco);
                if (ext == ".icns")
                {
                    using (Bitmap bmp = ParseIcnsToBitmap(srcPath))
                    {
                        if (bmp == null) return false;
                        SaveMultiResIco(bmp, outIco);
                        return true;
                    }
                }
                if (ext == ".ico")
                {
                    File.Copy(srcPath, outIco, true);
                    return new FileInfo(outIco).Length > 100;
                }
                using (Bitmap bmp = new Bitmap(srcPath))
                {
                    SaveMultiResIco(bmp, outIco);
                    return true;
                }
            }
            catch { return false; }
        }

        // ── Extract Official Embedded Icon Directly From Inside ISO / Folder ─────────
        private static string ParseAutorunIconRef(string text)
        {
            string amd64Ref = null, genRef = null, curSec = "";
            foreach (string raw in text.Split(new char[] { '\r', '\n' }, StringSplitOptions.RemoveEmptyEntries))
            {
                string line = raw.Trim();
                if (line.Length == 0 || line.StartsWith(";")) continue;
                if (line.StartsWith("[") && line.EndsWith("]"))
                {
                    curSec = line.Substring(1, line.Length - 2).Trim().ToLowerInvariant();
                    continue;
                }
                if (line.StartsWith("icon=", StringComparison.OrdinalIgnoreCase))
                {
                    string v = line.Substring(5).Trim().Trim('"');
                    v = Regex.Replace(v, @",\s*-?\d+$", "").Trim().TrimStart('.', '\\', '/').Replace('/', '\\');
                    if (v.Length == 0) continue;
                    if (curSec == "autorun.amd64" || curSec == "autorun.x64") amd64Ref = v;
                    else if (curSec == "autorun") genRef = v;
                }
            }
            return !string.IsNullOrEmpty(amd64Ref) ? amd64Ref : genRef;
        }

        private static ExtractedIconResult BuildExtracted(string outIco, string sourceLabel, string originFile)
        {
            return new ExtractedIconResult
            {
                Found = true,
                IcoPath = outIco,
                SourceLabel = sourceLabel,
                OriginFile = originFile,
                Preview = LoadPreviewFromFile(outIco)
            };
        }

        public static ExtractedIconResult ExtractFromFolder(string folder)
        {
            var none = new ExtractedIconResult { Found = false };
            if (string.IsNullOrEmpty(folder) || !Directory.Exists(folder)) return none;
            string outDir = Path.Combine(NativeWin32.GetPortableDataDir(), "iso_icons");
            Directory.CreateDirectory(outDir);
            string outIco = Path.Combine(outDir, "iso_" + DateTime.UtcNow.Ticks + ".ico");

            // 1. autorun.inf
            foreach (string f in Directory.GetFiles(folder))
            {
                if (Path.GetFileName(f).Equals("autorun.inf", StringComparison.OrdinalIgnoreCase))
                {
                    string refPath = ParseAutorunIconRef(File.ReadAllText(f, Encoding.UTF8));
                    if (!string.IsNullOrEmpty(refPath))
                    {
                        string cand = Path.Combine(folder, refPath);
                        if (File.Exists(cand) && ConvertAnyFileToIco(cand, outIco))
                            return BuildExtracted(outIco, "autorun.inf → " + Path.GetFileName(cand), refPath);
                    }
                }
            }
            // 2. macOS .VolumeIcon.icns
            foreach (string nm in new string[] { ".VolumeIcon.icns", "VolumeIcon.icns" })
            {
                string p = Path.Combine(folder, nm);
                if (File.Exists(p) && ConvertAnyFileToIco(p, outIco))
                    return BuildExtracted(outIco, "macOS " + nm, nm);
            }
            // 3. Direct .ico / .icns
            string[] subDirs = new string[] { "", "boot", "sources", "isolinux", "EFI\\BOOT", ".disk" };
            foreach (string sub in subDirs)
            {
                string d = sub.Length == 0 ? folder : Path.Combine(folder, sub);
                if (!Directory.Exists(d)) continue;
                foreach (string f in Directory.GetFiles(d))
                {
                    string ext = Path.GetExtension(f).ToLowerInvariant();
                    if ((ext == ".ico" || ext == ".icns") && ConvertAnyFileToIco(f, outIco))
                        return BuildExtracted(outIco, "Embedded " + Path.GetFileName(f), f);
                }
            }
            // 4. setup.exe / autorun.exe
            foreach (string rel in new string[] { "setup.exe", "sources\\setup.exe", "sources\\SetupPrep.exe", "autorun.exe", "install.exe" })
            {
                string p = Path.Combine(folder, rel);
                if (File.Exists(p) && ExtractPeIconToIco(p, outIco))
                    return BuildExtracted(outIco, "Extracted from " + Path.GetFileName(p), rel);
            }
            return none;
        }

        private static string RunTarCapture(string args, int timeoutMs)
        {
            string tar = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.System), "tar.exe");
            if (!File.Exists(tar)) return "";
            var psi = new ProcessStartInfo(tar, args) { UseShellExecute = false, RedirectStandardOutput = true, CreateNoWindow = true };
            using (Process p = Process.Start(psi))
            {
                string output = p.StandardOutput.ReadToEnd();
                if (!p.WaitForExit(timeoutMs)) { try { p.Kill(); } catch { } }
                return p.ExitCode == 0 ? output : "";
            }
        }

        private static string ExtractTarMember(string isoPath, string member, string destDir)
        {
            string tar = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.System), "tar.exe");
            if (!File.Exists(tar)) return null;
            Directory.CreateDirectory(destDir);
            var psi = new ProcessStartInfo(tar, string.Format("-xf \"{0}\" -C \"{1}\" \"{2}\"", isoPath, destDir, member))
            { UseShellExecute = false, CreateNoWindow = true };
            using (Process p = Process.Start(psi))
            {
                if (!p.WaitForExit(25000)) { try { p.Kill(); } catch { } return null; }
                string cand = Path.Combine(destDir, member.Replace('/', '\\'));
                if (File.Exists(cand)) return cand;
                string want = Path.GetFileName(member);
                foreach (string f in Directory.EnumerateFiles(destDir, "*", SearchOption.AllDirectories))
                    if (Path.GetFileName(f).Equals(want, StringComparison.OrdinalIgnoreCase)) return f;
                return null;
            }
        }

        public static ExtractedIconResult ExtractFromIso(string isoPath)
        {
            var none = new ExtractedIconResult { Found = false };
            if (!File.Exists(isoPath)) return none;
            string outDir = Path.Combine(NativeWin32.GetPortableDataDir(), "iso_icons");
            Directory.CreateDirectory(outDir);
            string outIco = Path.Combine(outDir, "iso_" + DateTime.UtcNow.Ticks + ".ico");

            string listing = RunTarCapture(string.Format("-tf \"{0}\"", isoPath), 20000);
            if (!string.IsNullOrEmpty(listing) && listing.Split(new char[] { '\r', '\n' }, StringSplitOptions.RemoveEmptyEntries).Length >= 3)
            {
                var map = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
                foreach (string line in listing.Split(new char[] { '\r', '\n' }, StringSplitOptions.RemoveEmptyEntries))
                {
                    string m = line.Trim();
                    string k = m.TrimStart('.', '/').Replace('\\', '/').ToLowerInvariant();
                    if (!map.ContainsKey(k)) map[k] = m;
                }
                string tmp = Path.Combine(Path.GetTempPath(), "bf_ico_" + Guid.NewGuid().ToString("N"));
                try
                {
                    string arMember;
                    if (map.TryGetValue("autorun.inf", out arMember))
                    {
                        string arFile = ExtractTarMember(isoPath, arMember, tmp);
                        if (arFile != null)
                        {
                            string refP = ParseAutorunIconRef(File.ReadAllText(arFile, Encoding.UTF8));
                            if (!string.IsNullOrEmpty(refP))
                            {
                                string rk = refP.Replace('\\', '/').ToLowerInvariant();
                                string tm;
                                if (map.TryGetValue(rk, out tm))
                                {
                                    string ef = ExtractTarMember(isoPath, tm, tmp);
                                    if (ef != null && ConvertAnyFileToIco(ef, outIco))
                                        return BuildExtracted(outIco, "autorun.inf → " + Path.GetFileName(ef), refP);
                                }
                            }
                        }
                    }

                    var cands = new List<Tuple<int, string, string>>();
                    string mVal;
                    if (map.TryGetValue(".volumeicon.icns", out mVal)) cands.Add(Tuple.Create(0, mVal, "macOS .VolumeIcon.icns"));
                    if (map.TryGetValue("volumeicon.icns", out mVal)) cands.Add(Tuple.Create(0, mVal, "macOS VolumeIcon.icns"));
                    foreach (var kv in map)
                    {
                        if ((kv.Key.EndsWith(".ico") || kv.Key.EndsWith(".icns")) && kv.Key.Split('/').Length <= 3)
                            cands.Add(Tuple.Create(kv.Key.Contains("icon") || kv.Key.Contains("logo") || kv.Key.Contains("autorun") ? 1 : 2, kv.Value, "Embedded " + Path.GetFileName(kv.Value)));
                    }
                    foreach (string exeKey in new string[] { "setup.exe", "sources/setup.exe", "sources/setupprep.exe", "autorun.exe" })
                    {
                        if (map.TryGetValue(exeKey, out mVal)) cands.Add(Tuple.Create(3, mVal, "Extracted from " + Path.GetFileName(mVal)));
                    }
                    cands.Sort((a, b) => a.Item1.CompareTo(b.Item1));
                    int tried = 0;
                    foreach (var c in cands)
                    {
                        if (++tried > 8) break;
                        string ef = ExtractTarMember(isoPath, c.Item2, tmp);
                        if (ef != null && ConvertAnyFileToIco(ef, outIco))
                            return BuildExtracted(outIco, c.Item3, c.Item2);
                    }
                }
                finally { try { if (Directory.Exists(tmp)) Directory.Delete(tmp, true); } catch { } }
            }
            // Fallback for pure UDF 1.02 Windows 10/11 ISOs where bsdtar only sees '.'!
            string mounted = HardwareEngine.MountIso(isoPath);
            if (!string.IsNullOrEmpty(mounted))
            {
                try { return ExtractFromFolder(mounted); }
                finally { HardwareEngine.DismountIso(isoPath); }
            }
            return none;
        }

        // ── Apply OS Icon + autorun.inf + optional DriveIcons Registry Entry ─────────
        public static void ApplyIconToDirectory(string targetDir, string osId, string label, string customIconPath, bool hideFiles)
        {
            Directory.CreateDirectory(targetDir);
            string icoDest = Path.Combine(targetDir, "bootforge_os.ico");
            string infDest = Path.Combine(targetDir, "autorun.inf");

            if (File.Exists(icoDest)) NativeWin32.SetFileAttributesW(icoDest, NativeWin32.FILE_ATTRIBUTE_NORMAL);
            if (File.Exists(infDest)) NativeWin32.SetFileAttributesW(infDest, NativeWin32.FILE_ATTRIBUTE_NORMAL);

            if (!string.IsNullOrEmpty(customIconPath) && File.Exists(customIconPath))
            {
                ConvertAnyFileToIco(customIconPath, icoDest);
            }
            else
            {
                byte[] emb = GetEmbeddedIcoBytes(osId);
                if (emb != null) File.WriteAllBytes(icoDest, emb);
            }

            string cleanLabel = string.IsNullOrWhiteSpace(label) ? "Bootable Media" : label.Trim();
            string inf = "[autorun]\r\nicon=bootforge_os.ico\r\nlabel=" + cleanLabel + "\r\n";
            File.WriteAllText(infDest, inf, Encoding.UTF8);

            if (hideFiles)
            {
                NativeWin32.SetFileAttributesW(icoDest, NativeWin32.FILE_ATTRIBUTE_HIDDEN | NativeWin32.FILE_ATTRIBUTE_READONLY);
                NativeWin32.SetFileAttributesW(infDest, NativeWin32.FILE_ATTRIBUTE_HIDDEN | NativeWin32.FILE_ATTRIBUTE_READONLY);
            }
        }

        public static bool ApplyRegistryDriveIcon(string driveLetter, string icoPath, string label, out string msg)
        {
            if (!NativeWin32.IsAdmin()) { msg = "Administrator rights required for local DriveIcons registry entry."; return false; }
            string lt = (driveLetter ?? "").Trim().TrimEnd('\\', ':').ToUpperInvariant();
            if (lt.Length == 0) { msg = "Invalid drive letter."; return false; }
            lt = lt.Substring(0, 1);
            try
            {
                string baseKey = @"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\DriveIcons\" + lt;
                using (RegistryKey k = Registry.LocalMachine.CreateSubKey(baseKey + @"\DefaultIcon"))
                    k.SetValue("", icoPath + ",0", RegistryValueKind.String);
                if (!string.IsNullOrWhiteSpace(label))
                {
                    using (RegistryKey k = Registry.LocalMachine.CreateSubKey(baseKey + @"\DefaultLabel"))
                        k.SetValue("", label.Trim(), RegistryValueKind.String);
                }
                NativeWin32.SHChangeNotify(0x08000000, 0, IntPtr.Zero, IntPtr.Zero);
                msg = "Registered Windows Explorer DriveIcon for " + lt + ":";
                return true;
            }
            catch (Exception ex) { msg = ex.Message; return false; }
        }
    }
}
