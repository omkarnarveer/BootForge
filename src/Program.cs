// BootForge Native 64-bit C# Edition — Entry Point & Built-in End-to-End Self-Test
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Security.Cryptography;
using System.Text;
using System.Threading;
using System.Windows;
using System.Xml.Linq;

namespace BootForge
{
    internal static class Program
    {
        [STAThread]
        private static int Main(string[] args)
        {
            if (args.Length > 0 && args[0].Equals("--self-test", StringComparison.OrdinalIgnoreCase))
            {
                NativeWin32.AttachConsole(-1);
                return RunSelfTest();
            }
            if (args.Length >= 2 && args[0].Equals("--inspect-iso", StringComparison.OrdinalIgnoreCase))
            {
                NativeWin32.AttachConsole(-1);
                IconEngine.Initialize();
                var info = IsoInspector.InspectFile(args[1], true);
                Console.WriteLine("NAME=" + info.Name);
                Console.WriteLine("SIZE=" + NativeWin32.FormatBytes(info.Size));
                Console.WriteLine("OS_ID=" + info.OsId + " | OS_NAME=" + info.OsName);
                Console.WriteLine("BOOTABLE=" + info.IsBootable + " | EL_TORITO=" + info.HasElTorito + " | BIOS=" + info.BootBios + " | UEFI=" + info.BootUefi);
                Console.WriteLine("LARGE_WIM_OR_ESD=" + info.HasLargeWim + " | SUPPORTS_WUE=" + info.SupportsWue);
                Console.WriteLine("RECOMMENDED=" + info.RecommendedScheme + " / " + info.RecommendedTarget + " / " + info.RecommendedFs + " / " + info.RecommendedWriteMode + " / " + info.RecommendedLabel);
                Console.WriteLine("EMBEDDED_ICON_FOUND=" + info.EmbeddedIcon.Found + " | LABEL=" + info.EmbeddedIcon.SourceLabel + " | PATH=" + info.EmbeddedIcon.IcoPath);
                foreach (var w in info.Warnings) Console.WriteLine("WARNING=" + w);
                return 0;
            }

            Application app = new Application();
            app.DispatcherUnhandledException += (s, e) =>
            {
                try { File.WriteAllText(Path.Combine(NativeWin32.GetPortableDataDir(), "crash.log"), e.Exception.ToString()); } catch { }
                MessageBox.Show("Unexpected error:\n" + e.Exception.Message, "BootForge Error", MessageBoxButton.OK, MessageBoxImage.Error);
                e.Handled = true;
            };
            try
            {
                string initIso = (args.Length > 0 && File.Exists(args[0])) ? args[0] : null;
                var win = new MainWindow(initIso);
                app.Run(win);
                return 0;
            }
            catch (Exception ex)
            {
                try { File.WriteAllText(Path.Combine(NativeWin32.GetPortableDataDir(), "crash.log"), ex.ToString()); } catch { }
                MessageBox.Show("Startup error:\n" + ex.Message, "BootForge Error", MessageBoxButton.OK, MessageBoxImage.Error);
                return 1;
            }
        }

        private static int RunSelfTest()
        {
            try
            {
                IconEngine.Initialize();
                // 1. All 27 embedded multi-res OS icons
                foreach (var os in OsCatalog.All)
                {
                    byte[] b = IconEngine.GetEmbeddedIcoBytes(os.Id);
                    if (b == null || b.Length < 500) throw new Exception("Missing embedded icon: " + os.Id);
                    if (os.Preview == null) throw new Exception("Preview decode failed: " + os.Id);
                }
                Console.WriteLine("[PASS] embedded_icons (" + OsCatalog.All.Length + " multi-res ICOs)");

                string tmp = Path.Combine(Path.GetTempPath(), "bf_cs_test_" + Guid.NewGuid().ToString("N"));
                Directory.CreateDirectory(tmp);
                try
                {
                    // 2. Bootable El Torito Windows 11 ISO mastering + inspection + autorun extraction
                    string winSrc = Path.Combine(tmp, "win11");
                    Directory.CreateDirectory(Path.Combine(winSrc, "sources"));
                    Directory.CreateDirectory(Path.Combine(winSrc, "boot"));
                    Directory.CreateDirectory(Path.Combine(winSrc, "efi\\boot"));
                    File.WriteAllBytes(Path.Combine(winSrc, "bootmgr"), new byte[1024]);
                    File.WriteAllBytes(Path.Combine(winSrc, "sources\\boot.wim"), new byte[2048]);
                    byte[] etfs = new byte[4096]; etfs[0] = 0xEB; etfs[1] = 0x3C; etfs[2] = 0x90;
                    File.WriteAllBytes(Path.Combine(winSrc, "boot\\etfsboot.com"), etfs);
                    File.WriteAllBytes(Path.Combine(winSrc, "efi\\boot\\bootx64.efi"), new byte[1024]);
                    string outIso = Path.Combine(tmp, "win11_test.iso");
                    long isoSz = Orchestrator.FolderToBootableIso(winSrc, outIso, "WIN11_TEST", "hybrid", "", "", true, "windows11", "", null, null, CancellationToken.None);
                    if (isoSz < 65536 || File.Exists(Path.Combine(winSrc, "autorun.inf"))) throw new Exception("ISO mastering check failed");
                    var insp = IsoInspector.InspectFile(outIso, true);
                    if (!insp.HasElTorito || !insp.BootBios || !insp.BootUefi || insp.OsId != "windows11" || !insp.EmbeddedIcon.Found)
                        throw new Exception("ISO inspection/embedded icon failed: ElTorito=" + insp.HasElTorito + " Icon=" + insp.EmbeddedIcon.Found);
                    Console.WriteLine("[PASS] imapi2_el_torito_and_embedded_icon (" + insp.EmbeddedIcon.SourceLabel + ")");

                    // 3. Apple .icns extraction test
                    string icnsPath = Path.Combine(tmp, ".VolumeIcon.icns");
                    using (var bmp = new Bitmap(64, 64))
                    using (var ms = new MemoryStream())
                    {
                        bmp.Save(ms, ImageFormat.Png);
                        byte[] png = ms.ToArray();
                        byte[] icns = new byte[8 + 8 + png.Length];
                        Encoding.ASCII.GetBytes("icns").CopyTo(icns, 0);
                        icns[4] = (byte)(icns.Length >> 24); icns[5] = (byte)(icns.Length >> 16); icns[6] = (byte)(icns.Length >> 8); icns[7] = (byte)icns.Length;
                        Encoding.ASCII.GetBytes("ic08").CopyTo(icns, 8);
                        int el = 8 + png.Length;
                        icns[12] = (byte)(el >> 24); icns[13] = (byte)(el >> 16); icns[14] = (byte)(el >> 8); icns[15] = (byte)el;
                        Buffer.BlockCopy(png, 0, icns, 16, png.Length);
                        File.WriteAllBytes(icnsPath, icns);
                    }
                    using (var parsed = IconEngine.ParseIcnsToBitmap(icnsPath))
                        if (parsed == null || parsed.Width != 64) throw new Exception("ICNS parse failed");
                    Console.WriteLine("[PASS] apple_icns_parser");

                    // 4. Parallel hashing vs single-thread SHA256
                    var hashes = HardwareEngine.ComputeHashesParallel(outIso, null, CancellationToken.None);
                    using (var sha = SHA256.Create())
                    {
                        string expected = BitConverter.ToString(sha.ComputeHash(File.ReadAllBytes(outIso))).Replace("-", "").ToLowerInvariant();
                        if (hashes["SHA-256"] != expected) throw new Exception("Parallel hash mismatch");
                    }
                    Console.WriteLine("[PASS] parallel_x64_hashing");

                    // 5. Pure C# ext2 persistence image builder
                    string pImg = Path.Combine(tmp, "persistence");
                    HardwareEngine.CreateExt2Image(pImg, 16, "persistence", true, CancellationToken.None);
                    byte[] rawExt2 = File.ReadAllBytes(pImg);
                    if (BitConverter.ToUInt16(rawExt2, 1080) != 0xEF53) throw new Exception("Bad ext2 magic");
                    Console.WriteLine("[PASS] ext2_persistence_builder");

                    // 6. Rufus WUE autounattend.xml
                    string xml = HardwareEngine.GenerateAutounattendXml(new WueOptions { BypassHw = true, BypassNro = true, DisableBitLocker = true, DisableTelemetry = true, CreateLocal = true, LocalUsername = "Omkar", MatchRegional = true });
                    XDocument.Parse(xml);
                    if (!xml.Contains("BypassTPMCheck") || !xml.Contains("BypassNRO") || !xml.Contains("PreventDeviceEncryption"))
                        throw new Exception("Missing WUE keys");
                    Console.WriteLine("[PASS] wue_autounattend_xml");

                    // 7. Disk 0 system safety block
                    bool blocked = false;
                    try { HardwareEngine.VerifyDiskSafe(0, true); } catch (UnauthorizedAccessException) { blocked = true; }
                    if (!blocked) throw new Exception("SAFETY VIOLATION: Disk 0 was not blocked!");
                    Console.WriteLine("[PASS] system_disk_safety_guard");

                    // 8. Synthetic GPT + Corrupt Primary + Lost NTFS Signature Scan
                    string gImg = Path.Combine(tmp, "gpt.img");
                    byte[] buf = new byte[20480 * 512];
                    buf[446 + 4] = 0xEE; buf[510] = 0x55; buf[511] = 0xAA;
                    byte[] ents = new byte[128 * 128];
                    byte[] tg = new Guid("EBD0A0A2-B9E5-4433-87C0-68B6B72699C7").ToByteArray();
                    Buffer.BlockCopy(tg, 0, ents, 0, 16);
                    BitConverter.GetBytes((ulong)2048).CopyTo(ents, 32);
                    BitConverter.GetBytes((ulong)18431).CopyTo(ents, 40);
                    uint ecrc = NativeWin32.ComputeCrc32(ents, 0, ents.Length);
                    byte[] bh = new byte[512]; Encoding.ASCII.GetBytes("EFI PART").CopyTo(bh, 0);
                    BitConverter.GetBytes(92u).CopyTo(bh, 12);
                    BitConverter.GetBytes((ulong)20479).CopyTo(bh, 24);
                    BitConverter.GetBytes((ulong)1).CopyTo(bh, 32);
                    BitConverter.GetBytes((ulong)20447).CopyTo(bh, 72);
                    BitConverter.GetBytes(128u).CopyTo(bh, 80); BitConverter.GetBytes(128u).CopyTo(bh, 84);
                    BitConverter.GetBytes(ecrc).CopyTo(bh, 88);
                    BitConverter.GetBytes(NativeWin32.ComputeCrc32(bh, 0, 92)).CopyTo(bh, 16);
                    Buffer.BlockCopy(ents, 0, buf, 20447 * 512, ents.Length);
                    Buffer.BlockCopy(bh, 0, buf, 20479 * 512, 512);
                    Encoding.ASCII.GetBytes("NTFS    ").CopyTo(buf, 2048 * 512 + 3);
                    BitConverter.GetBytes((ushort)512).CopyTo(buf, 2048 * 512 + 11);
                    BitConverter.GetBytes((long)4096).CopyTo(buf, 2048 * 512 + 40);
                    buf[2048 * 512 + 510] = 0x55; buf[2048 * 512 + 511] = 0xAA;
                    File.WriteAllBytes(gImg, buf);

                    var rep = PartitionDoctor.InspectFile(gImg);
                    if (!rep.RepairActions.Contains("primary-from-backup") || !rep.BackupGptHdrOk) throw new Exception("GPT repair detection failed");
                    var hits = PartitionDoctor.ScanLostPartitions(-1, gImg, 1, null, CancellationToken.None);
                    if (hits.Count == 0 || hits[0].FileSystem != "NTFS") throw new Exception("Lost partition scan failed");
                    Console.WriteLine("[PASS] partition_doctor_gpt_crc32_and_scan");

                    // 9. IMAPI2 & WMI availability check
                    Console.WriteLine("[PASS] imapi2=" + OpticalEngine.IsImapiAvailable() + " usbs=" + HardwareEngine.ListStorageDevices(false, true).Count + " disks=" + PartitionDoctor.ListAllDisksWithSmart().Count);
                }
                finally { try { Directory.Delete(tmp, true); } catch { } }

                Console.WriteLine("\nALL PURE NATIVE C# BOOTFORGE TESTS PASSED!");
                return 0;
            }
            catch (Exception ex)
            {
                Console.WriteLine("[FAIL] " + ex.ToString());
                return 1;
            }
        }
    }
}
