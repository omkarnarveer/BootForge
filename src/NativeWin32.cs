// BootForge Native 64-bit C# Edition — Win32 P/Invoke & Low-Level Helpers
using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Security.Principal;
using Microsoft.Win32.SafeHandles;

namespace BootForge
{
    internal static class NativeWin32
    {
        public const uint GENERIC_READ = 0x80000000;
        public const uint GENERIC_WRITE = 0x40000000;
        public const uint FILE_SHARE_READ = 0x00000001;
        public const uint FILE_SHARE_WRITE = 0x00000002;
        public const uint OPEN_EXISTING = 3;
        public const uint FILE_FLAG_WRITE_THROUGH = 0x80000000;
        public const uint FILE_FLAG_SEQUENTIAL_SCAN = 0x08000000;

        public const uint FSCTL_LOCK_VOLUME = 0x00090018;
        public const uint FSCTL_UNLOCK_VOLUME = 0x0009001C;
        public const uint FSCTL_DISMOUNT_VOLUME = 0x00090020;
        public const uint IOCTL_DISK_GET_LENGTH_INFO = 0x0007405C;
        public const uint IOCTL_DISK_GET_DRIVE_GEOMETRY_EX = 0x000700A0;
        public const uint IOCTL_DISK_UPDATE_PROPERTIES = 0x00070140;

        public const uint FILE_ATTRIBUTE_READONLY = 0x01;
        public const uint FILE_ATTRIBUTE_HIDDEN = 0x02;
        public const uint FILE_ATTRIBUTE_NORMAL = 0x80;

        public const uint STGM_READ = 0x00000000;
        public const uint STGM_SHARE_DENY_WRITE = 0x00000020;

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern SafeFileHandle CreateFileW(
            string lpFileName, uint dwDesiredAccess, uint dwShareMode,
            IntPtr lpSecurityAttributes, uint dwCreationDisposition,
            uint dwFlagsAndAttributes, IntPtr hTemplateFile);

        [DllImport("kernel32.dll", SetLastError = true)]
        public static extern bool DeviceIoControl(
            SafeFileHandle hDevice, uint dwIoControlCode,
            IntPtr lpInBuffer, uint nInBufferSize,
            IntPtr lpOutBuffer, uint nOutBufferSize,
            out uint lpBytesReturned, IntPtr lpOverlapped);

        [DllImport("kernel32.dll", SetLastError = true)]
        public static extern bool SetFilePointerEx(
            SafeFileHandle hFile, long liDistanceToMove,
            out long lpNewFilePointer, uint dwMoveMethod);

        [DllImport("kernel32.dll", SetLastError = true)]
        public static extern bool ReadFile(
            SafeFileHandle hFile, byte[] lpBuffer, uint nNumberOfBytesToRead,
            out uint lpNumberOfBytesRead, IntPtr lpOverlapped);

        [DllImport("kernel32.dll", SetLastError = true)]
        public static extern bool WriteFile(
            SafeFileHandle hFile, byte[] lpBuffer, uint nNumberOfBytesToWrite,
            out uint lpNumberOfBytesWritten, IntPtr lpOverlapped);

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern bool SetVolumeLabelW(string lpRootPathName, string lpVolumeName);

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        public static extern bool SetFileAttributesW(string lpFileName, uint dwFileAttributes);

        [DllImport("shlwapi.dll", CharSet = CharSet.Unicode, ExactSpelling = true, PreserveSig = false)]
        public static extern IStream SHCreateStreamOnFileEx(
            string pszFile, uint grfMode, uint dwAttributes, bool fCreate, IStream pstmTemplate);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern uint PrivateExtractIconsW(
            string lpszFile, int nIconIndex, int cxIcon, int cyIcon,
            IntPtr[] phicon, uint[] piconid, uint nIcons, uint flags);

        [DllImport("user32.dll")]
        public static extern bool DestroyIcon(IntPtr hIcon);

        [DllImport("shell32.dll")]
        public static extern void SHChangeNotify(uint wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);

        [DllImport("dwmapi.dll")]
        public static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int attrValue, int attrSize);

        [DllImport("kernel32.dll")]
        public static extern bool AttachConsole(int dwProcessId);

        [DllImport("kernel32.dll")]
        public static extern bool AllocConsole();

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

        public static uint ComputeCrc32(byte[] data, int offset, int length)
        {
            uint crc = 0xFFFFFFFFu;
            int end = offset + length;
            for (int i = offset; i < end; i++)
                crc = CrcTable[(crc ^ data[i]) & 0xFF] ^ (crc >> 8);
            return crc ^ 0xFFFFFFFFu;
        }

        public static bool IsAdmin()
        {
            try
            {
                WindowsIdentity id = WindowsIdentity.GetCurrent();
                WindowsPrincipal p = new WindowsPrincipal(id);
                return p.IsInRole(WindowsBuiltInRole.Administrator);
            }
            catch { return false; }
        }

        public static string GetPortableDataDir()
        {
            string exeDir = AppDomain.CurrentDomain.BaseDirectory;
            string pDir = Path.Combine(exeDir, "BootForge.data");
            try
            {
                Directory.CreateDirectory(pDir);
                string probe = Path.Combine(pDir, ".write_test");
                File.WriteAllText(probe, "ok");
                File.Delete(probe);
                return pDir;
            }
            catch
            {
                string fallback = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "BootForge");
                Directory.CreateDirectory(fallback);
                return fallback;
            }
        }

        public static string FormatBytes(long bytes)
        {
            double n = Math.Max(0, bytes);
            string[] u = new string[] { "B", "KB", "MB", "GB", "TB" };
            for (int i = 0; i < u.Length; i++)
            {
                if (n < 1024.0 || i == u.Length - 1)
                    return i == 0 ? string.Format("{0:F0} B", n) : string.Format("{0:F2} {1}", n, u[i]);
                n /= 1024.0;
            }
            return string.Format("{0:F2} TB", n);
        }

        public static string FormatDuration(double sec)
        {
            if (sec < 0 || sec > 86400 * 7) return "--:--";
            int s = (int)sec;
            int h = s / 3600;
            int m = (s % 3600) / 60;
            int r = s % 60;
            return h > 0 ? string.Format("{0}:{1:D2}:{2:D2}", h, m, r) : string.Format("{0:D2}:{1:D2}", m, r);
        }

        public static void EnableDarkTitleBar(IntPtr hwnd, bool dark)
        {
            try
            {
                int val = dark ? 1 : 0;
                DwmSetWindowAttribute(hwnd, 20, ref val, sizeof(int)); // DWMWA_USE_IMMERSIVE_DARK_MODE
                DwmSetWindowAttribute(hwnd, 19, ref val, sizeof(int));
            }
            catch { }
        }

        public static string SanitizeLabel(string label, string fs)
        {
            string f = (fs ?? "NTFS").ToUpperInvariant();
            string raw = (label ?? "BOOTFORGE").Trim();
            if (f == "FAT32")
            {
                string upper = raw.ToUpperInvariant();
                var sb = new System.Text.StringBuilder();
                foreach (char c in upper)
                {
                    if ((c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '_' || c == '-') sb.Append(c);
                    else if (c == ' ') sb.Append('_');
                }
                string s = sb.ToString().Trim('_');
                if (s.Length > 11) s = s.Substring(0, 11);
                return s.Length > 0 ? s : "BOOTFORGE";
            }
            int max = f == "EXFAT" ? 11 : 32;
            char[] invalid = new char[] { '*', '?', '/', '\\', '|', '.', ',', ';', ':', '+', '=', '[', ']', '<', '>', '"' };
            var outSb = new System.Text.StringBuilder();
            foreach (char c in raw)
            {
                if (Array.IndexOf(invalid, c) < 0) outSb.Append(c);
            }
            string clean = outSb.ToString().Trim();
            if (clean.Length > max) clean = clean.Substring(0, max).Trim();
            return clean.Length > 0 ? clean : "BOOTFORGE";
        }
    }
}
