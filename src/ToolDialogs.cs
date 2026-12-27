// BootForge v4 — Native WPF Sub-Dialogs:
//   - Windows User Experience (EXACT Rufus 4.2 dialog!)
//   - Checksum / Hash Calculator (MD5 / SHA-1 / SHA-256 / SHA-512)
//   - Live Log Window
//   - OS Icon Studio (27 embedded icons + ISO extractor + Change Icon Later!)
//   - CD / DVD / Blu-ray Burner (IMAPI2)
//   - ISO Builder & Clone (Folder -> ISO, USB -> ISO/IMG, CD/DVD -> ISO)
//   - Disk & Partition Table Doctor (Pendrive, SSD & HDD)
//   - Official OS Downloads
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Data;
using System.Windows.Input;
using System.Windows.Media;

namespace BootForge
{
    internal static class ToolDialogs
    {
        public static bool ShowWueDialog(Window owner, WueOptions opt, bool isoHasExistingUnattend)
        {
            var dlg = new Window
            {
                Title = "Windows User Experience",
                Width = 490,
                Height = isoHasExistingUnattend ? 318 : 292,
                WindowStartupLocation = WindowStartupLocation.CenterOwner,
                Owner = owner,
                ResizeMode = ResizeMode.NoResize,
                ShowInTaskbar = false,
                Background = Brushes.White,
                FontFamily = new FontFamily("Segoe UI"),
                FontSize = 12
            };

            var root = new DockPanel { Background = Brushes.White };
            // Bottom button bar (classic Windows dialog grey strip)
            var footer = new Border { Background = new SolidColorBrush(Color.FromRgb(240, 240, 240)), BorderBrush = new SolidColorBrush(Color.FromRgb(223, 223, 223)), BorderThickness = new Thickness(0, 1, 0, 0), Padding = new Thickness(14, 10, 14, 10) };
            var fBtns = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right };
            var okBtn = new Button { Content = "OK", Width = 88, Height = 26, IsDefault = true, Margin = new Thickness(0, 0, 8, 0) };
            var cancelBtn = new Button { Content = "Cancel", Width = 88, Height = 26, IsCancel = true };
            fBtns.Children.Add(okBtn); fBtns.Children.Add(cancelBtn);
            footer.Child = fBtns;
            DockPanel.SetDock(footer, Dock.Bottom);
            root.Children.Add(footer);

            // Body with blue '?' circle icon + exact Rufus checkboxes
            var body = new Grid { Margin = new Thickness(18, 16, 18, 12) };
            body.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(46) });
            body.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

            var qIcon = new Border
            {
                Width = 32, Height = 32, CornerRadius = new CornerRadius(16),
                Background = new LinearGradientBrush(Color.FromRgb(56, 132, 244), Color.FromRgb(18, 78, 198), 90),
                VerticalAlignment = VerticalAlignment.Top, HorizontalAlignment = HorizontalAlignment.Left, Margin = new Thickness(0, 2, 0, 0)
            };
            qIcon.Child = new TextBlock { Text = "?", Foreground = Brushes.White, FontSize = 20, FontWeight = FontWeights.Bold, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, -1, 0, 0) };
            body.Children.Add(qIcon);

            var sp = new StackPanel();
            sp.Children.Add(new TextBlock { Text = "Customize Windows installation?", FontSize = 12.5, Margin = new Thickness(0, 0, 0, 10), Foreground = new SolidColorBrush(Color.FromRgb(20, 20, 20)) });

            var cHw = new CheckBox { Content = "Remove requirement for 4GB+ RAM, Secure Boot and TPM 2.0", IsChecked = opt.BypassHw, Margin = new Thickness(0, 0, 0, 7) };
            var cNro = new CheckBox { Content = "Remove requirement for an online Microsoft account", IsChecked = opt.BypassNro, Margin = new Thickness(0, 0, 0, 6) };

            var locRow = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0, 0, 0, 7) };
            var cLoc = new CheckBox { Content = "Create a local account with username:", IsChecked = opt.CreateLocal, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 6, 0) };
            var tUser = new TextBox { Text = string.IsNullOrWhiteSpace(opt.LocalUsername) ? Environment.UserName : opt.LocalUsername, Width = 112, Height = 22, VerticalContentAlignment = VerticalAlignment.Center, Padding = new Thickness(4, 0, 4, 0), IsEnabled = opt.CreateLocal };
            cLoc.Checked += (s, e) => tUser.IsEnabled = true;
            cLoc.Unchecked += (s, e) => tUser.IsEnabled = false;
            locRow.Children.Add(cLoc); locRow.Children.Add(tUser);

            var cReg = new CheckBox { Content = "Set regional options to the same values as this user's", IsChecked = opt.MatchRegional, Margin = new Thickness(0, 0, 0, 7) };
            var cTel = new CheckBox { Content = "Disable data collection (Skip privacy questions)", IsChecked = opt.DisableTelemetry, Margin = new Thickness(0, 0, 0, 7) };
            var cBit = new CheckBox { Content = "Disable BitLocker automatic device encryption", IsChecked = opt.DisableBitLocker, Margin = new Thickness(0, 0, 0, 6) };

            sp.Children.Add(cHw); sp.Children.Add(cNro); sp.Children.Add(locRow);
            sp.Children.Add(cReg); sp.Children.Add(cTel); sp.Children.Add(cBit);

            CheckBox cRep = null;
            if (isoHasExistingUnattend)
            {
                cRep = new CheckBox { Content = "Override ISO's existing autounattend.xml (backup kept)", IsChecked = opt.ReplaceExistingUnattend, Margin = new Thickness(0, 4, 0, 0), Foreground = new SolidColorBrush(Color.FromRgb(120, 75, 0)) };
                sp.Children.Add(cRep);
            }

            Grid.SetColumn(sp, 1); body.Children.Add(sp);
            root.Children.Add(body);
            dlg.Content = root;

            bool accepted = false;
            okBtn.Click += (s, e) =>
            {
                opt.BypassHw = cHw.IsChecked == true;
                opt.BypassNro = cNro.IsChecked == true;
                opt.CreateLocal = cLoc.IsChecked == true;
                opt.LocalUsername = tUser.Text.Trim();
                opt.MatchRegional = cReg.IsChecked == true;
                opt.DisableTelemetry = cTel.IsChecked == true;
                opt.DisableBitLocker = cBit.IsChecked == true;
                if (cRep != null) opt.ReplaceExistingUnattend = cRep.IsChecked == true;
                accepted = true;
                dlg.DialogResult = true;
                dlg.Close();
            };
            cancelBtn.Click += (s, e) => { dlg.DialogResult = false; dlg.Close(); };
            dlg.ShowDialog();
            return accepted;
        }

        public static void ShowHashDialog(Window owner, string filePath)
        {
            var dlg = new Window
            {
                Title = "Checksums — " + Path.GetFileName(filePath),
                Width = 560, Height = 265,
                WindowStartupLocation = WindowStartupLocation.CenterOwner,
                Owner = owner, ResizeMode = ResizeMode.NoResize,
                FontFamily = new FontFamily("Segoe UI"), FontSize = 11.5
            };
            var sp = new StackPanel { Margin = new Thickness(14) };
            var status = new TextBlock { Text = "Computing MD5, SHA-1, SHA-256, SHA-512 in parallel (x64)...", Margin = new Thickness(0, 0, 0, 8), FontWeight = FontWeights.SemiBold };
            var pb = new ProgressBar { Height = 12, Minimum = 0, Maximum = 100, Margin = new Thickness(0, 0, 0, 10) };
            var grid = new Grid();
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(70) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            string[] names = { "MD5:", "SHA-1:", "SHA-256:", "SHA-512:" };
            TextBox[] boxes = new TextBox[4];
            for (int i = 0; i < 4; i++)
            {
                grid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(28) });
                var l = new TextBlock { Text = names[i], VerticalAlignment = VerticalAlignment.Center, FontWeight = FontWeights.SemiBold };
                var b = new TextBox { IsReadOnly = true, Height = 22, FontFamily = new FontFamily("Consolas"), FontSize = 10.5, VerticalContentAlignment = VerticalAlignment.Center, Padding = new Thickness(4, 0, 4, 0) };
                Grid.SetRow(l, i); Grid.SetColumn(l, 0); Grid.SetRow(b, i); Grid.SetColumn(b, 1);
                grid.Children.Add(l); grid.Children.Add(b); boxes[i] = b;
            }
            var cts = new CancellationTokenSource();
            dlg.Closed += (s, e) => cts.Cancel();
            var expRow = new DockPanel { Margin = new Thickness(0, 8, 0, 0) };
            expRow.Children.Add(new TextBlock { Text = "Verify hash:", VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 8, 0) });
            var expBox = new TextBox { Height = 22, FontFamily = new FontFamily("Consolas"), FontSize = 10.5, VerticalContentAlignment = VerticalAlignment.Center };
            expRow.Children.Add(expBox);
            var matchLbl = new TextBlock { Margin = new Thickness(0, 5, 0, 0), FontWeight = FontWeights.Bold };
            Dictionary<string, string> latest = null;
            expBox.TextChanged += (s, e) =>
            {
                if (latest == null) return;
                string v = expBox.Text.Trim().ToLowerInvariant().Replace(" ", "").Replace("-", "");
                if (v.Length < 32) { matchLbl.Text = ""; return; }
                string hit = null; foreach (var kv in latest) if (kv.Value == v) { hit = kv.Key; break; }
                matchLbl.Text = hit != null ? "✔ MATCH (" + hit + ")" : "✘ MISMATCH";
                matchLbl.Foreground = hit != null ? Brushes.Green : Brushes.Crimson;
            };
            sp.Children.Add(status); sp.Children.Add(pb); sp.Children.Add(grid); sp.Children.Add(expRow); sp.Children.Add(matchLbl);
            dlg.Content = sp;
            dlg.Loaded += (s, e) =>
            {
                Task.Factory.StartNew(() =>
                {
                    try
                    {
                        var h = HardwareEngine.ComputeHashesParallel(filePath, (p, msg, d, t) =>
                            dlg.Dispatcher.BeginInvoke((Action)(() => { pb.Value = p; status.Text = msg; })), cts.Token);
                        latest = h;
                        dlg.Dispatcher.BeginInvoke((Action)(() =>
                        {
                            pb.Value = 100; status.Text = "Done — " + NativeWin32.FormatBytes(new FileInfo(filePath).Length);
                            boxes[0].Text = h["MD5"]; boxes[1].Text = h["SHA-1"]; boxes[2].Text = h["SHA-256"]; boxes[3].Text = h["SHA-512"];
                        }));
                    }
                    catch { }
                });
            };
            dlg.Show();
        }

        public static void ShowLogDialog(Window owner, Func<string> getLog, Action clearLog)
        {
            var dlg = new Window
            {
                Title = "BootForge Log", Width = 620, Height = 420,
                WindowStartupLocation = WindowStartupLocation.CenterOwner, Owner = owner,
                FontFamily = new FontFamily("Segoe UI")
            };
            var dock = new DockPanel();
            var bar = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(8, 6, 8, 6), HorizontalAlignment = HorizontalAlignment.Right };
            var tb = new TextBox { IsReadOnly = true, TextWrapping = TextWrapping.NoWrap, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Auto, FontFamily = new FontFamily("Consolas"), FontSize = 11, Padding = new Thickness(8), Text = getLog() };
            var refB = new Button { Content = "Refresh", Width = 74, Height = 25, Margin = new Thickness(0, 0, 6, 0) }; refB.Click += (s, e) => { tb.Text = getLog(); tb.ScrollToEnd(); };
            var cpB = new Button { Content = "Copy", Width = 68, Height = 25, Margin = new Thickness(0, 0, 6, 0) }; cpB.Click += (s, e) => { try { Clipboard.SetText(tb.Text); } catch { } };
            var svB = new Button { Content = "Save", Width = 68, Height = 25, Margin = new Thickness(0, 0, 6, 0) }; svB.Click += (s, e) =>
            {
                var sd = new Microsoft.Win32.SaveFileDialog { FileName = "bootforge.log", Filter = "Log (*.log)|*.log" };
                if (sd.ShowDialog(dlg) == true) File.WriteAllText(sd.FileName, tb.Text);
            };
            var clB = new Button { Content = "Clear", Width = 68, Height = 25 }; clB.Click += (s, e) => { clearLog(); tb.Text = ""; };
            bar.Children.Add(refB); bar.Children.Add(cpB); bar.Children.Add(svB); bar.Children.Add(clB);
            DockPanel.SetDock(bar, Dock.Bottom); dock.Children.Add(bar); dock.Children.Add(tb);
            dlg.Content = dock; tb.ScrollToEnd(); dlg.Show();
        }

        public static void ShowIconStudioDialog(Window owner, string defaultTarget, string defaultLabel, ExtractedIconResult isoIcon, Action<string, string, ImageSource> onSelectForUsb, Action<string> log)
        {
            var dlg = new Window
            {
                Title = "Official OS Icon Studio (27 Icons • ISO Extractor • Change Later)",
                Width = 650, Height = 510,
                WindowStartupLocation = WindowStartupLocation.CenterOwner, Owner = owner,
                FontFamily = new FontFamily("Segoe UI"), FontSize = 11.5
            };
            string pickedOsId = "windows11";
            string pickedCustomPath = "";
            ImageSource pickedPreview = IconEngine.GetOsPreview("windows11");

            var root = new StackPanel { Margin = new Thickness(12) };
            var top = new DockPanel { Margin = new Thickness(0, 0, 0, 8) };
            var targetBox = new TextBox { Text = defaultTarget ?? "", Height = 25, VerticalContentAlignment = VerticalAlignment.Center };
            var brBtn = new Button { Content = "Browse Drive/Folder...", Height = 25, Padding = new Thickness(8, 0, 8, 0), Margin = new Thickness(6, 0, 0, 0) };
            brBtn.Click += (s, e) => { using (var fd = new System.Windows.Forms.FolderBrowserDialog()) { if (fd.ShowDialog() == System.Windows.Forms.DialogResult.OK) targetBox.Text = fd.SelectedPath; } };
            DockPanel.SetDock(brBtn, Dock.Right);
            top.Children.Add(new TextBlock { Text = "Target:", VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 6, 0) });
            top.Children.Add(brBtn); top.Children.Add(targetBox);
            root.Children.Add(top);

            var lblRow = new DockPanel { Margin = new Thickness(0, 0, 0, 8) };
            var lblBox = new TextBox { Text = defaultLabel ?? "Windows 11", Height = 25, VerticalContentAlignment = VerticalAlignment.Center };
            var extIsoB = new Button { Content = "Extract from ISO...", Height = 25, Padding = new Thickness(8, 0, 8, 0), Margin = new Thickness(6, 0, 0, 0) };
            var impB = new Button { Content = "Import PNG/ICO/EXE...", Height = 25, Padding = new Thickness(8, 0, 8, 0), Margin = new Thickness(6, 0, 0, 0) };
            DockPanel.SetDock(impB, Dock.Right); DockPanel.SetDock(extIsoB, Dock.Right);
            lblRow.Children.Add(new TextBlock { Text = "Label:", VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 12, 0) });
            lblRow.Children.Add(impB); lblRow.Children.Add(extIsoB); lblRow.Children.Add(lblBox);
            root.Children.Add(lblRow);

            var prevRow = new DockPanel { Margin = new Thickness(0, 0, 0, 8) };
            var prevImg = new Image { Width = 44, Height = 44, Source = pickedPreview, Margin = new Thickness(0, 0, 10, 0) };
            var prevTxt = new TextBlock { Text = "Windows 11 — click any icon below", VerticalAlignment = VerticalAlignment.Center, FontWeight = FontWeights.SemiBold };
            var chkReg = new CheckBox { Content = "Also register Windows DriveIcons (instant refresh)", VerticalAlignment = VerticalAlignment.Center };
            DockPanel.SetDock(chkReg, Dock.Right);
            prevRow.Children.Add(prevImg); prevRow.Children.Add(chkReg); prevRow.Children.Add(prevTxt);
            root.Children.Add(prevRow);

            var gal = new WrapPanel();
            Action refreshGal = null;
            refreshGal = () =>
            {
                gal.Children.Clear();
                if (isoIcon != null && isoIcon.Found)
                {
                    var b = new Button { Width = 86, Height = 70, Margin = new Thickness(3), Background = pickedOsId == "__iso__" ? new SolidColorBrush(Color.FromRgb(219, 234, 254)) : Brushes.White };
                    var s2 = new StackPanel { HorizontalAlignment = HorizontalAlignment.Center };
                    s2.Children.Add(new Image { Source = isoIcon.Preview, Width = 34, Height = 34 });
                    s2.Children.Add(new TextBlock { Text = "ISO Official", FontSize = 9.5, TextAlignment = TextAlignment.Center });
                    b.Content = s2;
                    b.Click += (s, e) => { pickedOsId = "__iso__"; pickedCustomPath = isoIcon.IcoPath; pickedPreview = isoIcon.Preview; prevImg.Source = pickedPreview; prevTxt.Text = "ISO: " + isoIcon.SourceLabel; refreshGal(); };
                    gal.Children.Add(b);
                }
                foreach (var os in OsCatalog.All)
                {
                    var cur = os;
                    var b = new Button { Width = 86, Height = 70, Margin = new Thickness(3), Background = pickedOsId == cur.Id ? new SolidColorBrush(Color.FromRgb(219, 234, 254)) : Brushes.White };
                    var s2 = new StackPanel { HorizontalAlignment = HorizontalAlignment.Center };
                    s2.Children.Add(new Image { Source = cur.Preview, Width = 34, Height = 34 });
                    s2.Children.Add(new TextBlock { Text = cur.Name, FontSize = 9.5, TextAlignment = TextAlignment.Center, TextTrimming = TextTrimming.CharacterEllipsis, Width = 76 });
                    b.Content = s2;
                    b.Click += (s, e) => { pickedOsId = cur.Id; pickedCustomPath = ""; pickedPreview = cur.Preview; prevImg.Source = pickedPreview; prevTxt.Text = cur.Name; lblBox.Text = cur.Name; refreshGal(); };
                    gal.Children.Add(b);
                }
            };
            extIsoB.Click += (s, e) =>
            {
                var od = new Microsoft.Win32.OpenFileDialog { Filter = "ISO Images (*.iso)|*.iso|All (*.*)|*.*" };
                if (od.ShowDialog(dlg) != true) return;
                var ex = IconEngine.ExtractFromIso(od.FileName);
                if (ex.Found) { isoIcon = ex; pickedOsId = "__iso__"; pickedCustomPath = ex.IcoPath; pickedPreview = ex.Preview; prevImg.Source = pickedPreview; prevTxt.Text = "ISO: " + ex.SourceLabel; refreshGal(); }
                else MessageBox.Show(dlg, "No embedded icon found inside that ISO.");
            };
            impB.Click += (s, e) =>
            {
                var od = new Microsoft.Win32.OpenFileDialog { Filter = "Icons/Images/EXEs (*.ico;*.png;*.jpg;*.bmp;*.icns;*.exe;*.dll)|*.ico;*.png;*.jpg;*.bmp;*.icns;*.exe;*.dll" };
                if (od.ShowDialog(dlg) != true) return;
                string outIco = Path.Combine(NativeWin32.GetPortableDataDir(), "custom_icons", "custom_" + DateTime.UtcNow.Ticks + ".ico");
                if (IconEngine.ConvertAnyFileToIco(od.FileName, outIco))
                {
                    pickedOsId = "__custom__"; pickedCustomPath = outIco; pickedPreview = IconEngine.LoadPreviewFromFile(outIco);
                    prevImg.Source = pickedPreview; prevTxt.Text = "Custom: " + Path.GetFileName(od.FileName);
                }
            };
            refreshGal();
            root.Children.Add(new Border { Height = 290, BorderBrush = Brushes.LightGray, BorderThickness = new Thickness(1), Child = new ScrollViewer { Content = gal, VerticalScrollBarVisibility = ScrollBarVisibility.Auto } });

            var ftr = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, Margin = new Thickness(0, 10, 0, 0) };
            var useB = new Button { Content = "Use for Next USB", Width = 128, Height = 28, Margin = new Thickness(0, 0, 8, 0) };
            var appB = new Button { Content = "Apply Now (Non-Destructive)", Width = 185, Height = 28, Margin = new Thickness(0, 0, 8, 0) };
            var clsB = new Button { Content = "Close", Width = 78, Height = 28 };
            useB.Click += (s, e) => { onSelectForUsb(pickedOsId.StartsWith("__") ? "bootforge" : pickedOsId, pickedCustomPath, pickedPreview); dlg.Close(); };
            appB.Click += (s, e) =>
            {
                string t = targetBox.Text.Trim();
                if (!Directory.Exists(t)) { MessageBox.Show(dlg, "Select a valid USB root (e.g. J:\\) or folder first."); return; }
                try
                {
                    IconEngine.ApplyIconToDirectory(t, pickedOsId.StartsWith("__") ? "bootforge" : pickedOsId, lblBox.Text, pickedCustomPath, true);
                    if (t.Length >= 2 && t[1] == ':')
                    {
                        NativeWin32.SetVolumeLabelW(t.Substring(0, 2) + "\\", NativeWin32.SanitizeLabel(lblBox.Text, "NTFS"));
                        if (chkReg.IsChecked == true) { string rm; IconEngine.ApplyRegistryDriveIcon(t, Path.Combine(t, "bootforge_os.ico"), lblBox.Text, out rm); log(rm); }
                    }
                    log("Applied OS icon to " + t);
                    MessageBox.Show(dlg, "Official icon applied to " + t, "Success", MessageBoxButton.OK, MessageBoxImage.Information);
                }
                catch (Exception ex) { MessageBox.Show(dlg, ex.Message, "Failed"); }
            };
            clsB.Click += (s, e) => dlg.Close();
            ftr.Children.Add(useB); ftr.Children.Add(appB); ftr.Children.Add(clsB);
            root.Children.Add(ftr);
            dlg.Content = root;
            dlg.ShowDialog();
        }

        public static void ShowOpticalBurnerDialog(Window owner, string defaultIso, Action<string> log)
        {
            var dlg = new Window { Title = "CD / DVD / Blu-ray Burner (Native IMAPI2)", Width = 520, Height = 360, WindowStartupLocation = WindowStartupLocation.CenterOwner, Owner = owner, FontFamily = new FontFamily("Segoe UI"), FontSize = 11.5 };
            var sp = new StackPanel { Margin = new Thickness(14) };
            sp.Children.Add(new TextBlock { Text = "Optical Recorder:", FontWeight = FontWeights.SemiBold });
            var drvCmb = new ComboBox { Height = 25, Margin = new Thickness(0, 3, 0, 8) };
            foreach (var d in OpticalEngine.ListDrives()) drvCmb.Items.Add(d);
            if (drvCmb.Items.Count > 0) drvCmb.SelectedIndex = 0;
            sp.Children.Add(drvCmb);
            if (drvCmb.Items.Count == 0) sp.Children.Add(new TextBlock { Text = "No physical CD/DVD/BD burner detected on this PC.", Foreground = Brushes.DarkOrange, Margin = new Thickness(0, 0, 0, 8) });

            var isoRow = new DockPanel { Margin = new Thickness(0, 0, 0, 6) };
            var isoTxt = new TextBox { Text = defaultIso ?? "", Height = 24, VerticalContentAlignment = VerticalAlignment.Center };
            var bIso = new Button { Content = "Browse ISO...", Height = 24, Padding = new Thickness(8, 0, 8, 0), Margin = new Thickness(6, 0, 0, 0) };
            bIso.Click += (s, e) => { var od = new Microsoft.Win32.OpenFileDialog { Filter = "ISO (*.iso)|*.iso" }; if (od.ShowDialog(dlg) == true) isoTxt.Text = od.FileName; };
            DockPanel.SetDock(bIso, Dock.Right); isoRow.Children.Add(bIso); isoRow.Children.Add(isoTxt);
            sp.Children.Add(new TextBlock { Text = "ISO Image:" }); sp.Children.Add(isoRow);

            var fRow = new DockPanel { Margin = new Thickness(0, 0, 0, 8) };
            var fTxt = new TextBox { Height = 24, VerticalContentAlignment = VerticalAlignment.Center };
            var bF = new Button { Content = "Or Folder...", Height = 24, Padding = new Thickness(8, 0, 8, 0), Margin = new Thickness(6, 0, 0, 0) };
            bF.Click += (s, e) => { using (var fd = new System.Windows.Forms.FolderBrowserDialog()) if (fd.ShowDialog() == System.Windows.Forms.DialogResult.OK) { fTxt.Text = fd.SelectedPath; isoTxt.Text = ""; } };
            DockPanel.SetDock(bF, Dock.Right); fRow.Children.Add(bF); fRow.Children.Add(fTxt);
            sp.Children.Add(fRow);

            var cVer = new CheckBox { Content = "Verify burned sectors", IsChecked = true, Margin = new Thickness(0, 0, 0, 4) };
            var cFin = new CheckBox { Content = "Finalize disc (best boot compatibility)", IsChecked = true, Margin = new Thickness(0, 0, 0, 4) };
            var cEj = new CheckBox { Content = "Eject disc when finished", IsChecked = true, Margin = new Thickness(0, 0, 0, 8) };
            sp.Children.Add(cVer); sp.Children.Add(cFin); sp.Children.Add(cEj);

            var pb = new ProgressBar { Height = 16, Margin = new Thickness(0, 4, 0, 4) };
            var st = new TextBlock { Text = "Ready", Margin = new Thickness(0, 0, 0, 8) };
            sp.Children.Add(pb); sp.Children.Add(st);

            var br = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right };
            var burnB = new Button { Content = "Burn Disc", Width = 100, Height = 26, Margin = new Thickness(0, 0, 8, 0) };
            var erB = new Button { Content = "Quick Erase RW", Width = 110, Height = 26, Margin = new Thickness(0, 0, 8, 0) };
            var ejB = new Button { Content = "Eject", Width = 70, Height = 26 };
            burnB.Click += (s, e) =>
            {
                var d = drvCmb.SelectedItem as OpticalDrive; if (d == null) { MessageBox.Show(dlg, "No optical drive selected."); return; }
                string iso = isoTxt.Text, fold = fTxt.Text; bool v = cVer.IsChecked == true, f = cFin.IsChecked == true, ej = cEj.IsChecked == true;
                Task.Factory.StartNew(() =>
                {
                    try
                    {
                        if (File.Exists(iso)) OpticalEngine.BurnIso(d.Id, iso, 0, v, ej, f, (p, m, a, b) => dlg.Dispatcher.BeginInvoke((Action)(() => { pb.Value = p; st.Text = m; })), log);
                        else if (Directory.Exists(fold)) OpticalEngine.BurnFolder(d.Id, fold, "BOOTFORGE", "hybrid", "", "", 0, v, ej, f, (p, m, a, b) => dlg.Dispatcher.BeginInvoke((Action)(() => { pb.Value = p; st.Text = m; })), log);
                        dlg.Dispatcher.BeginInvoke((Action)(() => { pb.Value = 100; st.Text = "Done!"; }));
                    }
                    catch (Exception ex) { dlg.Dispatcher.BeginInvoke((Action)(() => MessageBox.Show(dlg, ex.Message, "Burn Failed"))); }
                });
            };
            erB.Click += (s, e) => { var d = drvCmb.SelectedItem as OpticalDrive; if (d != null) Task.Factory.StartNew(() => OpticalEngine.EraseDisc(d.Id, false, false, (p, m, a, b) => dlg.Dispatcher.BeginInvoke((Action)(() => { pb.Value = p; st.Text = m; })))); };
            ejB.Click += (s, e) => { var d = drvCmb.SelectedItem as OpticalDrive; if (d != null) try { OpticalEngine.Eject(d.Id); } catch { } };
            br.Children.Add(burnB); br.Children.Add(erB); br.Children.Add(ejB);
            sp.Children.Add(br);
            dlg.Content = sp; dlg.Show();
        }

        public static void ShowIsoBuilderDialog(Window owner, string defaultSrc, Action<string> log)
        {
            var dlg = new Window { Title = "ISO Builder & Clone (Folder / USB / CD-DVD → Bootable ISO)", Width = 540, Height = 360, WindowStartupLocation = WindowStartupLocation.CenterOwner, Owner = owner, FontFamily = new FontFamily("Segoe UI"), FontSize = 11.5 };
            var sp = new StackPanel { Margin = new Thickness(14) };
            sp.Children.Add(new TextBlock { Text = "Source Folder / USB Root / CD-DVD Drive:", FontWeight = FontWeights.SemiBold });
            var sRow = new DockPanel { Margin = new Thickness(0, 3, 0, 8) };
            var sTxt = new TextBox { Text = defaultSrc ?? "", Height = 24, VerticalContentAlignment = VerticalAlignment.Center };
            var bS = new Button { Content = "Browse...", Height = 24, Padding = new Thickness(8, 0, 8, 0), Margin = new Thickness(6, 0, 0, 0) };
            bS.Click += (s, e) => { using (var fd = new System.Windows.Forms.FolderBrowserDialog()) if (fd.ShowDialog() == System.Windows.Forms.DialogResult.OK) sTxt.Text = fd.SelectedPath; };
            DockPanel.SetDock(bS, Dock.Right); sRow.Children.Add(bS); sRow.Children.Add(sTxt); sp.Children.Add(sRow);

            sp.Children.Add(new TextBlock { Text = "Output ISO File:", FontWeight = FontWeights.SemiBold });
            var oRow = new DockPanel { Margin = new Thickness(0, 3, 0, 8) };
            var oTxt = new TextBox { Height = 24, VerticalContentAlignment = VerticalAlignment.Center };
            var bO = new Button { Content = "Save As...", Height = 24, Padding = new Thickness(8, 0, 8, 0), Margin = new Thickness(6, 0, 0, 0) };
            bO.Click += (s, e) => { var sd = new Microsoft.Win32.SaveFileDialog { FileName = "bootforge_image.iso", Filter = "ISO (*.iso)|*.iso" }; if (sd.ShowDialog(dlg) == true) oTxt.Text = sd.FileName; };
            DockPanel.SetDock(bO, Dock.Right); oRow.Children.Add(bO); oRow.Children.Add(oTxt); sp.Children.Add(oRow);

            var lRow = new DockPanel { Margin = new Thickness(0, 0, 0, 8) };
            var lblTxt = new TextBox { Text = "BOOTFORGE", Width = 170, Height = 24, VerticalContentAlignment = VerticalAlignment.Center };
            var osCmb = new ComboBox { Height = 24, Margin = new Thickness(8, 0, 0, 0) };
            foreach (var os in OsCatalog.All) osCmb.Items.Add(os);
            osCmb.SelectedIndex = 0;
            lRow.Children.Add(new TextBlock { Text = "Label:", VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 6, 0) });
            lRow.Children.Add(lblTxt);
            lRow.Children.Add(new TextBlock { Text = "Icon:", VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(12, 0, 0, 0) });
            lRow.Children.Add(osCmb);
            sp.Children.Add(lRow);

            var cIcon = new CheckBox { Content = "Inject official OS icon & autorun.inf (safe temp staging — won't modify source)", IsChecked = true, Margin = new Thickness(0, 0, 0, 10) };
            sp.Children.Add(cIcon);

            var pb = new ProgressBar { Height = 16, Margin = new Thickness(0, 4, 0, 4) };
            var st = new TextBlock { Text = "Ready — auto-detects El Torito BIOS/UEFI boot images.", Margin = new Thickness(0, 0, 0, 10) };
            sp.Children.Add(pb); sp.Children.Add(st);

            var runB = new Button { Content = "Create Bootable ISO", Width = 150, Height = 28, HorizontalAlignment = HorizontalAlignment.Right };
            runB.Click += (s, e) =>
            {
                string src = sTxt.Text, dst = oTxt.Text, lbl = lblTxt.Text; bool inj = cIcon.IsChecked == true;
                var oe = osCmb.SelectedItem as OsIconEntry; string oid = oe != null ? oe.Id : "bootforge";
                if (!Directory.Exists(src) || string.IsNullOrWhiteSpace(dst)) { MessageBox.Show(dlg, "Pick source folder and output ISO."); return; }
                runB.IsEnabled = false;
                Task.Factory.StartNew(() =>
                {
                    try
                    {
                        long sz = Orchestrator.FolderToBootableIso(src, dst, lbl, "hybrid", "", "", inj, oid, "",
                            (p, m, a, b) => dlg.Dispatcher.BeginInvoke((Action)(() => { pb.Value = p; st.Text = m; })), log, CancellationToken.None);
                        dlg.Dispatcher.BeginInvoke((Action)(() => { runB.IsEnabled = true; MessageBox.Show(dlg, "Created bootable ISO (" + NativeWin32.FormatBytes(sz) + "):\n" + dst, "Done"); }));
                    }
                    catch (Exception ex) { dlg.Dispatcher.BeginInvoke((Action)(() => { runB.IsEnabled = true; MessageBox.Show(dlg, ex.Message, "Failed"); })); }
                });
            };
            sp.Children.Add(runB);
            dlg.Content = sp; dlg.Show();
        }

        public static void ShowPartitionDoctorDialog(Window owner, Action<string> log)
        {
            var dlg = new Window { Title = "Disk & Partition Table Doctor (Pendrive • SSD • HDD)", Width = 720, Height = 520, WindowStartupLocation = WindowStartupLocation.CenterOwner, Owner = owner, FontFamily = new FontFamily("Segoe UI"), FontSize = 11.5 };
            var sp = new StackPanel { Margin = new Thickness(12) };
            var top = new DockPanel { Margin = new Thickness(0, 0, 0, 8) };
            var dCmb = new ComboBox { Height = 25 };
            foreach (var d in PartitionDoctor.ListAllDisksWithSmart()) dCmb.Items.Add(new ComboBoxItem { Content = d.DoctorDisplayName + " [" + d.HealthStatus + "]", Tag = d });
            if (dCmb.Items.Count > 0) dCmb.SelectedIndex = 0;
            var inspB = new Button { Content = "Inspect Table", Height = 25, Padding = new Thickness(10, 0, 10, 0), Margin = new Thickness(6, 0, 0, 0) };
            DockPanel.SetDock(inspB, Dock.Right);
            top.Children.Add(inspB); top.Children.Add(dCmb); sp.Children.Add(top);

            var status = new TextBlock { Text = "Select a disk and click Inspect Table (raw MBR/GPT reads require Admin).", TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 0, 0, 8), Foreground = Brushes.DimGray };
            sp.Children.Add(status);

            var grid = new DataGrid { Height = 250, AutoGenerateColumns = false, IsReadOnly = true, CanUserAddRows = false };
            grid.Columns.Add(new DataGridTextColumn { Header = "#", Binding = new Binding("Index"), Width = 34 });
            grid.Columns.Add(new DataGridTextColumn { Header = "Name", Binding = new Binding("Name"), Width = 140 });
            grid.Columns.Add(new DataGridTextColumn { Header = "Scheme", Binding = new Binding("Scheme"), Width = 60 });
            grid.Columns.Add(new DataGridTextColumn { Header = "Type", Binding = new Binding("TypeLabel"), Width = 150 });
            grid.Columns.Add(new DataGridTextColumn { Header = "Start – End LBA", Binding = new Binding("RangeText"), Width = 150 });
            grid.Columns.Add(new DataGridTextColumn { Header = "Size", Binding = new Binding("SizeText"), Width = 80 });
            grid.Columns.Add(new DataGridTextColumn { Header = "Align", Binding = new Binding("AlignText"), Width = 70 });
            sp.Children.Add(grid);

            var act = new WrapPanel { Margin = new Thickness(0, 10, 0, 6) };
            var bScan = new Button { Content = "Scan Lost Partitions", Height = 26, Padding = new Thickness(9, 0, 9, 0), Margin = new Thickness(0, 0, 6, 4) };
            var bBk = new Button { Content = "Backup (.bfpt)", Height = 26, Padding = new Thickness(9, 0, 9, 0), Margin = new Thickness(0, 0, 6, 4) };
            var bRs = new Button { Content = "Restore (.bfpt)", Height = 26, Padding = new Thickness(9, 0, 9, 0), Margin = new Thickness(0, 0, 6, 4) };
            var bCkS = new Button { Content = "chkdsk Scan", Height = 26, Padding = new Thickness(9, 0, 9, 0), Margin = new Thickness(0, 0, 6, 4) };
            var bCkF = new Button { Content = "chkdsk Repair (/f)", Height = 26, Padding = new Thickness(9, 0, 9, 0), Margin = new Thickness(0, 0, 6, 4) };
            var bFixP = new Button { Content = "Restore Primary GPT", Height = 26, Padding = new Thickness(9, 0, 9, 0), Margin = new Thickness(0, 0, 6, 4), Visibility = Visibility.Collapsed };
            var bFixB = new Button { Content = "Sync Backup GPT", Height = 26, Padding = new Thickness(9, 0, 9, 0), Margin = new Thickness(0, 0, 6, 4), Visibility = Visibility.Collapsed };
            var bFixM = new Button { Content = "Fix MBR 0x55AA", Height = 26, Padding = new Thickness(9, 0, 9, 0), Margin = new Thickness(0, 0, 6, 4), Visibility = Visibility.Collapsed };
            foreach (var b in new[] { bScan, bBk, bRs, bCkS, bCkF, bFixP, bFixB, bFixM }) act.Children.Add(b);
            sp.Children.Add(act);

            var outBox = new TextBox { Height = 82, IsReadOnly = true, TextWrapping = TextWrapping.Wrap, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, FontFamily = new FontFamily("Consolas"), FontSize = 10.5 };
            sp.Children.Add(outBox);

            Func<StorageDevice> cur = () => { var ci = dCmb.SelectedItem as ComboBoxItem; return ci != null ? ci.Tag as StorageDevice : null; };
            Action inspect = () =>
            {
                var d = cur(); if (d == null) return;
                try
                {
                    var rep = PartitionDoctor.InspectDisk(d.Index);
                    grid.ItemsSource = rep.Partitions;
                    var lines = new List<string> { "Scheme: " + rep.Scheme + " | MBR 0x55AA: " + (rep.MbrSigOk ? "OK" : "BAD") + " | Primary GPT: " + (rep.PrimaryGptHdrOk ? "CRC OK" : "N/A/BAD") + " | Backup GPT: " + (rep.BackupGptHdrOk ? "CRC OK" : "N/A/BAD") };
                    foreach (var iss in rep.Issues) lines.Add((iss.Severity == "ok" ? "✔ " : "⚠ ") + iss.Message);
                    status.Text = string.Join("\n", lines.ToArray());
                    bFixP.Visibility = rep.RepairActions.Contains("primary-from-backup") ? Visibility.Visible : Visibility.Collapsed;
                    bFixB.Visibility = rep.RepairActions.Contains("backup-from-primary") ? Visibility.Visible : Visibility.Collapsed;
                    bFixM.Visibility = rep.RepairActions.Contains("fix-mbr-sig") ? Visibility.Visible : Visibility.Collapsed;
                }
                catch (Exception ex) { status.Text = "⚠ " + ex.Message; }
            };
            inspB.Click += (s, e) => inspect();
            bScan.Click += (s, e) => { var d = cur(); if (d == null) return; outBox.Text = "Scanning..."; Task.Factory.StartNew(() => { try { var hits = PartitionDoctor.ScanLostPartitions(d.Index, null, 1, null, CancellationToken.None); dlg.Dispatcher.BeginInvoke((Action)(() => { if (hits.Count == 0) outBox.Text = "No lost signatures found."; else { var sb = new List<string>(); foreach (var h in hits) sb.Add(h.FileSystem + " @ LBA " + h.Lba + " (" + NativeWin32.FormatBytes(h.EstimatedBytes) + ") " + h.Label); outBox.Text = string.Join("\r\n", sb.ToArray()); } })); } catch (Exception ex) { dlg.Dispatcher.BeginInvoke((Action)(() => outBox.Text = "ERR: " + ex.Message)); } }); };
            bBk.Click += (s, e) => { var d = cur(); if (d == null) return; var sd = new Microsoft.Win32.SaveFileDialog { FileName = "disk" + d.Index + ".bfpt", Filter = "BFPT (*.bfpt)|*.bfpt" }; if (sd.ShowDialog(dlg) == true) try { PartitionDoctor.BackupTable(d.Index, sd.FileName); outBox.Text = "Backed up -> " + sd.FileName; } catch (Exception ex) { outBox.Text = "ERR: " + ex.Message; } };
            bRs.Click += (s, e) => { var d = cur(); if (d == null) return; var od = new Microsoft.Win32.OpenFileDialog { Filter = "BFPT (*.bfpt)|*.bfpt" }; if (od.ShowDialog(dlg) == true && MessageBox.Show(dlg, "Restore partition table to Disk " + d.Index + "?", "Confirm", MessageBoxButton.YesNo, MessageBoxImage.Warning) == MessageBoxResult.Yes) try { PartitionDoctor.RestoreTable(d, od.FileName); inspect(); outBox.Text = "Restored!"; } catch (Exception ex) { outBox.Text = "ERR: " + ex.Message; } };
            bCkS.Click += (s, e) => { var d = cur(); if (d != null && d.PrimaryLetter.Length > 0) Task.Factory.StartNew(() => { string r = PartitionDoctor.RunChkdsk(d.PrimaryLetter, false, null, log, CancellationToken.None); dlg.Dispatcher.BeginInvoke((Action)(() => outBox.Text = r)); }); };
            bCkF.Click += (s, e) => { var d = cur(); if (d != null && d.PrimaryLetter.Length > 0) Task.Factory.StartNew(() => { string r = PartitionDoctor.RunChkdsk(d.PrimaryLetter, true, null, log, CancellationToken.None); dlg.Dispatcher.BeginInvoke((Action)(() => outBox.Text = r)); }); };
            bFixP.Click += (s, e) => { var d = cur(); if (d != null) try { outBox.Text = "Repaired. Backup: " + PartitionDoctor.RepairTable(d, "primary-from-backup"); inspect(); } catch (Exception ex) { outBox.Text = ex.Message; } };
            bFixB.Click += (s, e) => { var d = cur(); if (d != null) try { outBox.Text = "Synced. Backup: " + PartitionDoctor.RepairTable(d, "backup-from-primary"); inspect(); } catch (Exception ex) { outBox.Text = ex.Message; } };
            bFixM.Click += (s, e) => { var d = cur(); if (d != null) try { outBox.Text = "Fixed MBR sig. Backup: " + PartitionDoctor.RepairTable(d, "fix-mbr-sig"); inspect(); } catch (Exception ex) { outBox.Text = ex.Message; } };
            dlg.Content = sp; dlg.Show();
        }

        public static void ShowDownloadsDialog(Window owner)
        {
            var dlg = new Window { Title = "Official OS Downloads", Width = 520, Height = 440, WindowStartupLocation = WindowStartupLocation.CenterOwner, Owner = owner, FontFamily = new FontFamily("Segoe UI") };
            var wp = new WrapPanel { Margin = new Thickness(12) };
            foreach (var os in OsCatalog.All)
            {
                if (string.IsNullOrEmpty(os.DownloadUrl)) continue;
                string url = os.DownloadUrl;
                var b = new Button { Width = 230, Height = 42, Margin = new Thickness(4), HorizontalContentAlignment = HorizontalAlignment.Left, Padding = new Thickness(8, 4, 8, 4), Background = Brushes.White };
                var st = new StackPanel { Orientation = Orientation.Horizontal };
                st.Children.Add(new Image { Source = os.Preview, Width = 26, Height = 26, Margin = new Thickness(0, 0, 8, 0) });
                st.Children.Add(new TextBlock { Text = os.Name + " (" + os.Family + ") ↗", VerticalAlignment = VerticalAlignment.Center, FontSize = 11.5 });
                b.Content = st; b.Click += (s, e) => { try { Process.Start(new ProcessStartInfo(url) { UseShellExecute = true }); } catch { } };
                wp.Children.Add(b);
            }
            dlg.Content = new ScrollViewer { Content = wp, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
            dlg.ShowDialog();
        }
    }
}
