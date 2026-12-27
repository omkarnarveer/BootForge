// BootForge Native 64-bit C# Edition — IMAPI2 / IMAPI2FS Optical Disc Burning & Bootable ISO Mastering
using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Text;

namespace BootForge
{
    internal static class OpticalEngine
    {
        private const int FsiISO9660 = 1, FsiJoliet = 2, FsiUDF = 4;

        [ComImport, Guid("2735413C-7F64-5B0F-8F00-5D77AFBE261E"), InterfaceType(ComInterfaceType.InterfaceIsIDispatch)]
        public interface DDiscFormat2DataEvents
        {
            [DispId(0x200)]
            void Update([In, MarshalAs(UnmanagedType.IDispatch)] object sender, [In, MarshalAs(UnmanagedType.IDispatch)] object progress);
        }

        [ClassInterface(ClassInterfaceType.None)]
        public sealed class BurnSink : DDiscFormat2DataEvents
        {
            private readonly Action<double, string, long, long> _cb;
            private readonly long _total;
            public BurnSink(long total, Action<double, string, long, long> cb) { _total = total; _cb = cb; }
            public void Update(object sender, object progress)
            {
                if (_cb == null) return;
                try
                {
                    dynamic p = progress;
                    int act = (int)p.CurrentAction;
                    long last = 0, start = 0, cnt = 0;
                    try { last = (long)p.LastWrittenLba; start = (long)p.StartLba; cnt = (long)p.SectorCount; } catch { }
                    double frac = cnt > 0 ? Math.Max(0, Math.Min(1, (double)(last - start) / cnt)) : 0.5;
                    string msg = act == 4 ? string.Format(CultureInfo.InvariantCulture, "Burning disc ({0:F0}%)...", frac * 100) : (act == 5 ? "Finalizing lead-out..." : "Preparing optical drive...");
                    double pct = act == 4 ? 12 + 74 * frac : (act == 5 ? 88 : 8);
                    _cb(pct, msg, Math.Max(0, (last - start) * 2048L), _total > 0 ? _total : cnt * 2048L);
                }
                catch { }
            }
        }

        public static bool IsImapiAvailable()
        {
            return Type.GetTypeFromProgID("IMAPI2.MsftDiscMaster2") != null;
        }

        private static string MediaName(int m)
        {
            switch (m)
            {
                case 0: return "No Media"; case 1: return "CD-ROM"; case 2: return "CD-R"; case 3: return "CD-RW";
                case 4: return "DVD-ROM"; case 5: return "DVD-RAM"; case 6: return "DVD+R"; case 7: return "DVD+RW";
                case 8: return "DVD+R DL"; case 9: return "DVD-R"; case 10: return "DVD-RW";
                case 19: return "BD-ROM"; case 20: return "BD-R"; case 22: return "BD-RE";
                default: return "Optical";
            }
        }

        public static List<OpticalDrive> ListDrives()
        {
            var list = new List<OpticalDrive>();
            Type mt = Type.GetTypeFromProgID("IMAPI2.MsftDiscMaster2");
            if (mt == null) return list;
            try
            {
                dynamic master = Activator.CreateInstance(mt);
                int cnt = (int)master.Count;
                for (int i = 0; i < cnt; i++)
                {
                    string id = (string)master[i];
                    dynamic rec = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2.MsftDiscRecorder2"));
                    rec.InitializeDiscRecorder(id);
                    var drv = new OpticalDrive
                    {
                        Id = id,
                        Name = (Convert.ToString(rec.VendorId).Trim() + " " + Convert.ToString(rec.ProductId).Trim()).Trim(),
                        MediaType = "No Media"
                    };
                    var vp = rec.VolumePathNames as IEnumerable;
                    if (vp != null) foreach (var p in vp) drv.Paths.Add(Convert.ToString(p));
                    try
                    {
                        dynamic fmt = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2.MsftDiscFormat2Data"));
                        fmt.Recorder = rec;
                        if (fmt.IsCurrentMediaSupported(rec))
                        {
                            drv.HasMedia = true;
                            int m = (int)fmt.CurrentPhysicalMediaType;
                            drv.MediaType = MediaName(m);
                            drv.IsBlank = (bool)fmt.MediaPhysicallyBlank;
                            drv.IsRewritable = m == 3 || m == 7 || m == 10 || m == 12 || m == 22 || m == 5;
                            drv.TotalBytes = (long)fmt.TotalSectorsOnMedia * 2048L;
                            drv.FreeBytes = (long)fmt.FreeSectorsOnMedia * 2048L;
                            var sps = fmt.SupportedWriteSpeeds as IEnumerable;
                            if (sps != null) foreach (var sp in sps) drv.SupportedSpeeds.Add(Convert.ToInt32(sp));
                        }
                        Marshal.ReleaseComObject(fmt);
                    }
                    catch { }
                    list.Add(drv);
                    Marshal.ReleaseComObject(rec);
                }
                Marshal.ReleaseComObject(master);
            }
            catch { }
            return list;
        }

        private static dynamic OpenRecorder(string idOrLetter)
        {
            dynamic master = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2.MsftDiscMaster2"));
            int cnt = (int)master.Count;
            string needle = (idOrLetter ?? "").Trim().TrimEnd('\\');
            for (int i = 0; i < cnt; i++)
            {
                string id = (string)master[i];
                dynamic rec = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2.MsftDiscRecorder2"));
                rec.InitializeDiscRecorder(id);
                if (id.Equals(idOrLetter, StringComparison.OrdinalIgnoreCase)) { Marshal.ReleaseComObject(master); return rec; }
                var vp = rec.VolumePathNames as IEnumerable;
                if (vp != null) foreach (var p in vp) if (Convert.ToString(p).Trim().TrimEnd('\\').Equals(needle, StringComparison.OrdinalIgnoreCase)) { Marshal.ReleaseComObject(master); return rec; }
                Marshal.ReleaseComObject(rec);
            }
            Marshal.ReleaseComObject(master);
            throw new InvalidOperationException("Optical drive not found: " + idOrLetter);
        }

        public static void Eject(string idOrLetter)
        {
            dynamic rec = OpenRecorder(idOrLetter);
            try { rec.EjectMedia(); } finally { Marshal.ReleaseComObject(rec); }
        }

        public static void EraseDisc(string idOrLetter, bool full, bool eject, Action<double, string, long, long> onProgress)
        {
            dynamic rec = OpenRecorder(idOrLetter);
            dynamic eraser = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2.MsftDiscFormat2Erase"));
            try
            {
                eraser.Recorder = rec; eraser.ClientName = "BootForge"; eraser.FullErase = full;
                if (onProgress != null) onProgress(15, full ? "Full erasing RW disc..." : "Quick erasing RW disc...", 0, 100);
                eraser.EraseMedia();
                if (eject) { try { rec.EjectMedia(); } catch { } }
                if (onProgress != null) onProgress(100, "Disc erased.", 100, 100);
            }
            finally { Marshal.ReleaseComObject(eraser); Marshal.ReleaseComObject(rec); }
        }

        private static dynamic BuildFsi(string srcDir, string label, string fsMode, string bootBios, string bootUefi,
            out List<IStream> streams, out List<string> temps, Action<string> onLog)
        {
            streams = new List<IStream>();
            temps = new List<string>();
            int mask = fsMode == "iso9660" ? FsiISO9660 : (fsMode == "joliet" ? (FsiISO9660 | FsiJoliet) : (fsMode == "udf" ? FsiUDF : (FsiISO9660 | FsiJoliet | FsiUDF)));
            dynamic fsi = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2FS.MsftFileSystemImage"));
            fsi.FileSystemsToCreate = mask;
            string cleanLbl = NativeWin32.SanitizeLabel(label, mask == FsiISO9660 ? "NTFS" : "EXFAT").ToUpperInvariant().Replace(' ', '_');
            fsi.VolumeName = cleanLbl.Length > 16 && mask != FsiISO9660 ? cleanLbl.Substring(0, 16) : cleanLbl;
            fsi.FreeMediaBlocks = 0;
            if ((mask & FsiUDF) != 0) fsi.UDFRevision = 0x102;
            fsi.ISO9660InterchangeLevel = 2;

            string chosen = null; int plat = 0;
            if (!string.IsNullOrEmpty(bootBios) && File.Exists(bootBios)) { chosen = bootBios; plat = 0; }
            else if (!string.IsNullOrEmpty(bootUefi) && File.Exists(bootUefi)) { chosen = bootUefi; plat = 0xEF; }

            if (chosen != null)
            {
                string eff = chosen;
                long bl = new FileInfo(chosen).Length;
                if (bl > 0 && bl % 2048 != 0)
                {
                    long pl = ((bl + 2047) / 2048) * 2048;
                    string tb = Path.Combine(Path.GetTempPath(), "bf_pad_" + Guid.NewGuid().ToString("N") + ".bin");
                    byte[] raw = File.ReadAllBytes(chosen); byte[] pad = new byte[pl];
                    Buffer.BlockCopy(raw, 0, pad, 0, raw.Length); File.WriteAllBytes(tb, pad);
                    eff = tb; temps.Add(tb);
                    if (onLog != null) onLog(string.Format("Auto-padded El Torito boot image {0} -> {1} bytes.", bl, pl));
                }
                dynamic bo = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2FS.BootOptions"));
                IStream bs = NativeWin32.SHCreateStreamOnFileEx(eff, NativeWin32.STGM_READ | NativeWin32.STGM_SHARE_DENY_WRITE, 0, false, null);
                streams.Add(bs);
                bo.AssignBootImage(bs); bo.Manufacturer = "BootForge"; bo.PlatformId = plat; bo.Emulation = 0;
                fsi.BootImageOptions = bo;
                if (onLog != null) onLog("Attached El Torito boot image: " + chosen);
            }
            fsi.Root.AddTree(Path.GetFullPath(srcDir), false);
            return fsi;
        }

        public static long CreateIso(string srcDir, string outIso, string label, string fsMode, string bootBios, string bootUefi, Action<double, string, long, long> onProgress, Action<string> onLog)
        {
            string od = Path.GetDirectoryName(Path.GetFullPath(outIso));
            if (!string.IsNullOrEmpty(od)) Directory.CreateDirectory(od);
            List<IStream> streams; List<string> temps;
            dynamic fsi = BuildFsi(srcDir, label, fsMode, bootBios, bootUefi, out streams, out temps, onLog);
            try
            {
                if (onProgress != null) onProgress(35, "Mastering ISO 9660/UDF/El Torito stream...", 0, 100);
                dynamic resImg = fsi.CreateResultImage();
                IStream imgStream = (IStream)resImg.ImageStream;
                long total = (long)(int)resImg.BlockSize * (int)resImg.TotalBlocks;
                byte[] buf = new byte[4 * 1024 * 1024];
                long written = 0;
                IntPtr rp = Marshal.AllocHGlobal(sizeof(int));
                try
                {
                    using (var fs = new FileStream(outIso, FileMode.Create, FileAccess.Write, FileShare.None, buf.Length))
                    {
                        while (true)
                        {
                            Marshal.WriteInt32(rp, 0); imgStream.Read(buf, buf.Length, rp);
                            int n = Marshal.ReadInt32(rp); if (n <= 0) break;
                            fs.Write(buf, 0, n); written += n;
                            if (onProgress != null && total > 0) onProgress(35 + 62.0 * written / total, "Writing ISO image...", written, total);
                        }
                        fs.Flush(true);
                    }
                }
                finally { Marshal.FreeHGlobal(rp); Marshal.ReleaseComObject(imgStream); Marshal.ReleaseComObject(resImg); }
                return written;
            }
            finally
            {
                Marshal.ReleaseComObject(fsi);
                foreach (var s in streams) { try { Marshal.ReleaseComObject(s); } catch { } }
                foreach (var t in temps) { try { File.Delete(t); } catch { } }
            }
        }

        public static void BurnIso(string idOrLetter, string isoPath, int speedKbps, bool verify, bool eject, bool finalize, Action<double, string, long, long> onProgress, Action<string> onLog)
        {
            long total = new FileInfo(isoPath).Length;
            dynamic rec = OpenRecorder(idOrLetter);
            IStream s = NativeWin32.SHCreateStreamOnFileEx(Path.GetFullPath(isoPath), NativeWin32.STGM_READ | NativeWin32.STGM_SHARE_DENY_WRITE, 0, false, null);
            try { BurnStream(rec, s, total, speedKbps, verify, eject, finalize, onProgress, onLog); }
            finally { try { Marshal.ReleaseComObject(s); } catch { } try { Marshal.ReleaseComObject(rec); } catch { } }
        }

        public static void BurnFolder(string idOrLetter, string srcDir, string label, string fsMode, string bootBios, string bootUefi, int speedKbps, bool verify, bool eject, bool finalize, Action<double, string, long, long> onProgress, Action<string> onLog)
        {
            dynamic rec = OpenRecorder(idOrLetter);
            List<IStream> streams; List<string> temps;
            dynamic fsi = BuildFsi(srcDir, label, fsMode, bootBios, bootUefi, out streams, out temps, onLog);
            try
            {
                dynamic resImg = fsi.CreateResultImage();
                IStream imgStream = (IStream)resImg.ImageStream;
                long total = (long)(int)resImg.BlockSize * (int)resImg.TotalBlocks;
                try { BurnStream(rec, imgStream, total, speedKbps, verify, eject, finalize, onProgress, onLog); }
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

        private static void BurnStream(dynamic rec, IStream stream, long total, int speedKbps, bool verify, bool eject, bool finalize, Action<double, string, long, long> onProgress, Action<string> onLog)
        {
            dynamic fmt = Activator.CreateInstance(Type.GetTypeFromProgID("IMAPI2.MsftDiscFormat2Data"));
            fmt.Recorder = rec; fmt.ClientName = "BootForge"; fmt.ForceMediaToBeClosed = finalize;
            if (speedKbps > 0) { try { fmt.SetWriteSpeed(speedKbps, false); } catch { } }
            if (!fmt.IsCurrentMediaSupported(rec)) throw new InvalidOperationException("Optical disc is missing, full, or unsupported.");
            int cookie = 0; IConnectionPoint cp = null;
            try
            {
                var cpc = fmt as IConnectionPointContainer;
                if (cpc != null) { Guid iid = typeof(DDiscFormat2DataEvents).GUID; cpc.FindConnectionPoint(ref iid, out cp); if (cp != null) cp.Advise(new BurnSink(total, onProgress), out cookie); }
            }
            catch { }
            try { if (onLog != null) onLog("Burning via native Windows IMAPI2..."); fmt.Write(stream); }
            finally { if (cp != null && cookie != 0) { try { cp.Unadvise(cookie); } catch { } } }
            if (verify)
            {
                string dl = null;
                var vp = rec.VolumePathNames as IEnumerable;
                if (vp != null) foreach (var p in vp) { string ps = Convert.ToString(p).Trim().TrimEnd('\\'); if (ps.Length == 2 && ps[1] == ':') { dl = ps; break; } }
                if (!string.IsNullOrEmpty(dl))
                {
                    if (onLog != null) onLog("Verifying burned sectors on " + dl + "...");
                    stream.Seek(0, 0, IntPtr.Zero);
                    byte[] exp = new byte[262144], act = new byte[262144];
                    IntPtr rp = Marshal.AllocHGlobal(sizeof(int));
                    long off = 0;
                    try
                    {
                        using (var dev = new FileStream("\\\\.\\" + dl, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                        {
                            while (true)
                            {
                                Marshal.WriteInt32(rp, 0); stream.Read(exp, exp.Length, rp);
                                int n = Marshal.ReadInt32(rp); if (n <= 0) break;
                                int got = 0; while (got < n) { int r = dev.Read(act, got, n - got); if (r <= 0) throw new IOException("Verification EOF."); got += r; }
                                for (int i = 0; i < n; i++) if (exp[i] != act[i]) throw new IOException("Verify mismatch at byte " + (off + i));
                                off += n;
                                if (onProgress != null) onProgress(90 + 9.0 * off / Math.Max(1L, total), "Verifying disc...", off, total);
                            }
                        }
                    }
                    finally { Marshal.FreeHGlobal(rp); }
                }
            }
            if (eject) { try { rec.EjectMedia(); } catch { } }
            Marshal.ReleaseComObject(fmt);
        }
    }
}
