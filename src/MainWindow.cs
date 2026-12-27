// BootForge v4 — Iconic Compact Rufus-Style Native Windows 11 C# WPF UI
// Features:
//   - Exact clean single-column Rufus 4.2 layout (Drive Properties, Format Options, Status, bottom icon bar)
//   - Pops up exact "Windows User Experience" modal when clicking START on Windows 10/11 ISOs!
//   - Native Windows File Manager (OpenFileDialog / SaveFileDialog / FolderBrowserDialog)
//   - Real full-window Drag & Drop (ISO, IMG, DMG, Folder, Icon/EXE, .bfpt)
//   - WM_DEVICECHANGE instant USB hot-plug detection!
//   - High-speed 64-bit native C# engine (8 MB double-buffered DD + 16T FastCopy + parallel Hash)
//   - All pro tools accessible cleanly via bottom toolbar & split SELECT arrow
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Shell;

namespace BootForge
{
    public sealed class MainWindow : Window
    {
        private const int WM_DEVICECHANGE = 0x0219;

        private readonly string _initialIso;
        private List<StorageDevice> _usbDevices = new List<StorageDevice>();
        private ImageInfo _inspected;
        private ExtractedIconResult _isoIcon = new ExtractedIconResult { Found = false };
        private string _activeOsId = "windows11";
        private string _activeCustomIconPath = "";
        private ImageSource _activePreviewIcon;
        private WueOptions _wue = new WueOptions();
        private bool _registerLocalDriveIcon = false;
        private bool _busy = false;
        private CancellationTokenSource _cts;
        private readonly Stopwatch _jobSw = new Stopwatch();
        private string _logText = "";

        // Controls
        private ComboBox _deviceCmb, _bootSelCmb, _imgOptCmb, _partSchemeCmb, _targetSysCmb, _biosIdCmb, _fsCmb, _clusterCmb, _badPassCmb;
        private TextBox _volLabelTxt;
        private CheckBox _chkShowUsbHdd, _chkOldBios, _chkRufusMbr, _chkDualEfi, _chkQuick, _chkExtIcon, _chkBadBlocks;
        private Button _saveUsbBtn, _hashBtn, _selectBtn, _selectArrowBtn, _startBtn, _cancelBtn, _advDriveToggle, _advFmtToggle;
        private StackPanel _advDrivePanel, _advFmtPanel, _persistRow;
        private Slider _persistSlider;
        private TextBlock _persistLbl, _statusText, _footerText, _iconLabelHint;
        private Image _miniIcon;
        private ProgressBar _progressBar;
        private Border _dropOverlay;
        private string _currentIsoPath = "";

        public MainWindow(string initialIsoPath)
        {
            _initialIso = initialIsoPath;
            IconEngine.Initialize();
            _activePreviewIcon = IconEngine.GetOsPreview("windows11");

            Title = "BootForge 4.0 — Native x64";
            Width = 458;
            SizeToContent = SizeToContent.Height;
            ResizeMode = ResizeMode.CanMinimize;
            WindowStartupLocation = WindowStartupLocation.CenterScreen;
            AllowDrop = true;
            Background = new SolidColorBrush(Color.FromRgb(243, 243, 243));
            FontFamily = new FontFamily("Segoe UI");
            FontSize = 12;
            TaskbarItemInfo = new TaskbarItemInfo();

            try { byte[] ic = IconEngine.GetEmbeddedIcoBytes("bootforge"); if (ic != null) Icon = IconEngine.LoadPreviewFromIcoBytes(ic); } catch { }

            SourceInitialized += (s, e) =>
            {
                var src = HwndSource.FromHwnd(new WindowInteropHelper(this).Handle);
                if (src != null) src.AddHook(WndProc);
            };
            PreviewKeyDown += OnKey;
            DragEnter += OnDrag; DragOver += OnDrag;
            DragLeave += (s, e) => _dropOverlay.Visibility = Visibility.Collapsed;
            Drop += OnDrop;

            BuildRufusLayout();
            Loaded += (s, e) =>
            {
                RefreshDevices();
                if (!string.IsNullOrEmpty(_initialIso) && File.Exists(_initialIso)) LoadImageAsync(_initialIso);
            };
        }

        private IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
        {
            if (msg == WM_DEVICECHANGE && !_busy)
            {
                int evt = wParam.ToInt32();
                if (evt == 0x8000 || evt == 0x8004) // DBT_DEVICEARRIVAL / DBT_DEVICEREMOVECOMPLETE
                {
                    Dispatcher.BeginInvoke((Action)(() => RefreshDevices()));
                }
            }
            return IntPtr.Zero;
        }

        private void OnKey(object sender, KeyEventArgs e)
        {
            if (e.Key == Key.F && Keyboard.Modifiers == (ModifierKeys.Control | ModifierKeys.Alt))
            {
                _chkShowUsbHdd.IsChecked = !(_chkShowUsbHdd.IsChecked == true);
                RefreshDevices();
            }
            else if (e.Key == Key.L && Keyboard.Modifiers == ModifierKeys.Control)
            {
                ToolDialogs.ShowLogDialog(this, () => _logText, () => _logText = "");
            }
            else if (e.Key == Key.H && Keyboard.Modifiers == ModifierKeys.Alt && File.Exists(_currentIsoPath))
            {
                ToolDialogs.ShowHashDialog(this, _currentIsoPath);
            }
        }

        private void OnDrag(object sender, DragEventArgs e)
        {
            if (e.Data.GetDataPresent(DataFormats.FileDrop)) { e.Effects = DragDropEffects.Copy; _dropOverlay.Visibility = Visibility.Visible; }
            else e.Effects = DragDropEffects.None;
            e.Handled = true;
        }

        private void OnDrop(object sender, DragEventArgs e)
        {
            _dropOverlay.Visibility = Visibility.Collapsed;
            if (!e.Data.GetDataPresent(DataFormats.FileDrop)) return;
            string[] files = e.Data.GetData(DataFormats.FileDrop) as string[];
            if (files == null || files.Length == 0) return;
            string p = files[0];
            if (Directory.Exists(p)) { ToolDialogs.ShowIsoBuilderDialog(this, p, Log); return; }
            string ext = Path.GetExtension(p).ToLowerInvariant();
            if (ext == ".ico" || ext == ".png" || ext == ".jpg" || ext == ".bmp" || ext == ".icns" || ext == ".exe" || ext == ".dll")
            {
                string outIco = Path.Combine(NativeWin32.GetPortableDataDir(), "custom_icons", "drop_" + DateTime.UtcNow.Ticks + ".ico");
                if (IconEngine.ConvertAnyFileToIco(p, outIco))
                {
                    _activeCustomIconPath = outIco; _activePreviewIcon = IconEngine.LoadPreviewFromFile(outIco);
                    _miniIcon.Source = _activePreviewIcon; _iconLabelHint.Text = "Custom: " + Path.GetFileName(p);
                    Log("Imported dropped custom icon: " + p);
                }
                return;
            }
            if (ext == ".bfpt") { ToolDialogs.ShowPartitionDoctorDialog(this, Log); return; }
            LoadImageAsync(p);
        }

        // ── Build Exact Compact Rufus 4.2 Layout ─────────────────────────────────────
        private void BuildRufusLayout()
        {
            var outerGrid = new Grid();
            var dock = new DockPanel();

            // Classic Status Bar at very bottom
            var statusBar = new Border { Background = new SolidColorBrush(Color.FromRgb(238, 238, 238)), BorderBrush = new SolidColorBrush(Color.FromRgb(220, 220, 220)), BorderThickness = new Thickness(0, 1, 0, 0), Padding = new Thickness(10, 3, 10, 4) };
            var sbRow = new DockPanel();
            _footerText = new TextBlock { Text = "0 devices found", FontSize = 11.2, Foreground = new SolidColorBrush(Color.FromRgb(45, 45, 45)) };
            var admLbl = new TextBlock { Text = NativeWin32.IsAdmin() ? "Admin • x64" : "Standard • x64", FontSize = 10.5, Foreground = Brushes.Gray };
            DockPanel.SetDock(admLbl, Dock.Right);
            sbRow.Children.Add(admLbl); sbRow.Children.Add(_footerText);
            statusBar.Child = sbRow;
            DockPanel.SetDock(statusBar, Dock.Bottom);
            dock.Children.Add(statusBar);

            var body = new StackPanel { Margin = new Thickness(14, 10, 14, 10) };

            // ═══ SECTION 1: Drive Properties ═══
            body.Children.Add(MakeSectionHeader("Drive Properties"));

            // Device row
            body.Children.Add(MakeFieldLabel("Device"));
            var devRow = new Grid { Margin = new Thickness(0, 2, 0, 7) };
            devRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            devRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(6) });
            devRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(28) });
            _deviceCmb = new ComboBox { Height = 24, VerticalContentAlignment = VerticalAlignment.Center };
            _deviceCmb.SelectionChanged += (s, e) => UpdateSaveBtnState();
            _saveUsbBtn = new Button { Content = "💾", Height = 24, Padding = new Thickness(0), ToolTip = "Save selected USB drive to ISO / IMG image", Background = Brushes.Transparent, BorderThickness = new Thickness(1), BorderBrush = new SolidColorBrush(Color.FromRgb(210, 210, 210)), Cursor = Cursors.Hand };
            _saveUsbBtn.Click += (s, e) => SaveUsbToImage();
            Grid.SetColumn(_deviceCmb, 0); Grid.SetColumn(_saveUsbBtn, 2);
            devRow.Children.Add(_deviceCmb); devRow.Children.Add(_saveUsbBtn);
            body.Children.Add(devRow);

            // Boot selection row
            body.Children.Add(MakeFieldLabel("Boot selection"));
            var bootRow = new Grid { Margin = new Thickness(0, 2, 0, 7) };
            bootRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            bootRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(6) });
            bootRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(24) });
            bootRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(6) });
            bootRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(82) });
            bootRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(18) });

            _bootSelCmb = new ComboBox { Height = 24, VerticalContentAlignment = VerticalAlignment.Center };
            _bootSelCmb.Items.Add("Disk or ISO image (Please select)");
            _bootSelCmb.Items.Add("FreeDOS");
            _bootSelCmb.Items.Add("Non bootable");
            _bootSelCmb.SelectedIndex = 0;
            _bootSelCmb.SelectionChanged += (s, e) => UpdateControlStates();

            _hashBtn = new Button { Content = "✓", Height = 24, FontWeight = FontWeights.Bold, IsEnabled = false, ToolTip = "Compute MD5, SHA-1, SHA-256 & SHA-512 checksums (Alt+H)", Background = Brushes.Transparent, BorderBrush = new SolidColorBrush(Color.FromRgb(200, 200, 200)), Cursor = Cursors.Hand };
            _hashBtn.Click += (s, e) => { if (File.Exists(_currentIsoPath)) ToolDialogs.ShowHashDialog(this, _currentIsoPath); };

            _selectBtn = new Button { Content = "SELECT", Height = 24, FontSize = 11.2, Cursor = Cursors.Hand };
            _selectBtn.Click += (s, e) => OpenIsoFileManager();

            _selectArrowBtn = new Button { Content = "▾", Height = 24, FontSize = 10, Padding = new Thickness(0), ToolTip = "More sources & tools", Cursor = Cursors.Hand };
            _selectArrowBtn.Click += (s, e) => ShowSelectMenu();

            Grid.SetColumn(_bootSelCmb, 0);
            Grid.SetColumn(_hashBtn, 2);
            Grid.SetColumn(_selectBtn, 4);
            Grid.SetColumn(_selectArrowBtn, 5);
            bootRow.Children.Add(_bootSelCmb); bootRow.Children.Add(_hashBtn); bootRow.Children.Add(_selectBtn); bootRow.Children.Add(_selectArrowBtn);
            body.Children.Add(bootRow);

            // Image option row
            body.Children.Add(MakeFieldLabel("Image option"));
            _imgOptCmb = new ComboBox { Height = 24, Margin = new Thickness(0, 2, 0, 7), VerticalContentAlignment = VerticalAlignment.Center };
            _imgOptCmb.Items.Add("Standard Windows installation");
            _imgOptCmb.Items.Add("Windows To Go");
            _imgOptCmb.SelectedIndex = 0;
            body.Children.Add(_imgOptCmb);

            // Partition scheme + Target system row
            var ptRow = new Grid { Margin = new Thickness(0, 0, 0, 6) };
            ptRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            ptRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(12) });
            ptRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            ptRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(18) });

            var pCol = new StackPanel(); pCol.Children.Add(MakeFieldLabel("Partition scheme"));
            _partSchemeCmb = new ComboBox { Height = 24, Margin = new Thickness(0, 2, 0, 0), VerticalContentAlignment = VerticalAlignment.Center };
            _partSchemeCmb.Items.Add("GPT"); _partSchemeCmb.Items.Add("MBR"); _partSchemeCmb.SelectedIndex = 0;
            _partSchemeCmb.SelectionChanged += (s, e) => UpdateTargetForScheme();
            pCol.Children.Add(_partSchemeCmb); Grid.SetColumn(pCol, 0); ptRow.Children.Add(pCol);

            var tCol = new StackPanel(); tCol.Children.Add(MakeFieldLabel("Target system"));
            _targetSysCmb = new ComboBox { Height = 24, Margin = new Thickness(0, 2, 0, 0), VerticalContentAlignment = VerticalAlignment.Center };
            _targetSysCmb.Items.Add("UEFI (non CSM)"); _targetSysCmb.Items.Add("BIOS or UEFI"); _targetSysCmb.Items.Add("BIOS (or UEFI-CSM)"); _targetSysCmb.SelectedIndex = 0;
            tCol.Children.Add(_targetSysCmb); Grid.SetColumn(tCol, 2); ptRow.Children.Add(tCol);

            var qMark = new TextBlock { Text = "?", FontSize = 12, Foreground = Brushes.DimGray, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Bottom, Margin = new Thickness(0, 0, 0, 4), Cursor = Cursors.Help, ToolTip = "GPT + UEFI (non CSM) is recommended for Windows 11 & modern PCs.\nDual UEFI:NTFS supports >4 GB install.wim/esd on strict FAT32-only UEFI firmware." };
            Grid.SetColumn(qMark, 3); ptRow.Children.Add(qMark);
            body.Children.Add(ptRow);

            // Persistent partition slider (Linux ISOs)
            _persistRow = new StackPanel { Visibility = Visibility.Collapsed, Margin = new Thickness(0, 0, 0, 5) };
            var ph = new DockPanel();
            ph.Children.Add(MakeFieldLabel("Persistent partition size"));
            _persistLbl = new TextBlock { Text = "0 MB", FontSize = 11, Foreground = Brushes.DimGray };
            DockPanel.SetDock(_persistLbl, Dock.Right); ph.Children.Add(_persistLbl);
            _persistRow.Children.Add(ph);
            _persistSlider = new Slider { Minimum = 0, Maximum = 16384, TickFrequency = 256, IsSnapToTickEnabled = true, Value = 0 };
            _persistSlider.ValueChanged += (s, e) => _persistLbl.Text = _persistSlider.Value == 0 ? "0 MB" : string.Format("{0:F0} MB ({1:F1} GB)", _persistSlider.Value, _persistSlider.Value / 1024.0);
            _persistRow.Children.Add(_persistSlider);
            body.Children.Add(_persistRow);

            // Collapsible: Show/Hide advanced drive properties
            _advDriveToggle = MakeExpanderLink("⌄ Show advanced drive properties");
            _advDrivePanel = new StackPanel { Visibility = Visibility.Collapsed, Margin = new Thickness(2, 2, 0, 6) };
            _chkShowUsbHdd = new CheckBox { Content = "List USB Hard Drives", Margin = new Thickness(0, 2, 0, 5) };
            _chkShowUsbHdd.Click += (s, e) => RefreshDevices();
            _chkOldBios = new CheckBox { Content = "Add fixes for old BIOSes (extra partition, align, etc.)", Margin = new Thickness(0, 0, 0, 5) };
            var mbrRow = new Grid { Margin = new Thickness(0, 0, 0, 5) };
            mbrRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.1, GridUnitType.Star) });
            mbrRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            _chkRufusMbr = new CheckBox { Content = "Use BootForge MBR with BIOS ID", VerticalAlignment = VerticalAlignment.Center };
            _biosIdCmb = new ComboBox { Height = 23 }; _biosIdCmb.Items.Add("0x80 (Default)"); _biosIdCmb.Items.Add("0x81 (Secondary)"); _biosIdCmb.SelectedIndex = 0;
            Grid.SetColumn(_chkRufusMbr, 0); Grid.SetColumn(_biosIdCmb, 1); mbrRow.Children.Add(_chkRufusMbr); mbrRow.Children.Add(_biosIdCmb);
            _chkDualEfi = new CheckBox { Content = "Dual UEFI:NTFS partition (best for >4 GB Windows ISOs)", IsChecked = false, Margin = new Thickness(0, 0, 0, 2) };
            _advDrivePanel.Children.Add(_chkShowUsbHdd); _advDrivePanel.Children.Add(_chkOldBios); _advDrivePanel.Children.Add(mbrRow); _advDrivePanel.Children.Add(_chkDualEfi);
            _advDriveToggle.Click += (s, e) =>
            {
                bool show = _advDrivePanel.Visibility != Visibility.Visible;
                _advDrivePanel.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
                _advDriveToggle.Content = show ? "⌃ Hide advanced drive properties" : "⌄ Show advanced drive properties";
            };
            body.Children.Add(_advDriveToggle);
            body.Children.Add(_advDrivePanel);

            // ═══ SECTION 2: Format Options ═══
            body.Children.Add(MakeSectionHeader("Format Options"));

            body.Children.Add(MakeFieldLabel("Volume label"));
            _volLabelTxt = new TextBox { Height = 24, Margin = new Thickness(0, 2, 0, 7), VerticalContentAlignment = VerticalAlignment.Center, Padding = new Thickness(5, 0, 5, 0), Text = "BOOTFORGE" };
            body.Children.Add(_volLabelTxt);

            var fcRow = new Grid { Margin = new Thickness(0, 0, 0, 6) };
            fcRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            fcRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(12) });
            fcRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            var fsCol = new StackPanel(); fsCol.Children.Add(MakeFieldLabel("File system"));
            _fsCmb = new ComboBox { Height = 24, Margin = new Thickness(0, 2, 0, 0), VerticalContentAlignment = VerticalAlignment.Center };
            foreach (var f in new[] { "NTFS", "FAT32", "exFAT", "UDF", "ReFS" }) _fsCmb.Items.Add(f);
            _fsCmb.SelectedIndex = 0;
            fsCol.Children.Add(_fsCmb); Grid.SetColumn(fsCol, 0); fcRow.Children.Add(fsCol);

            var clCol = new StackPanel(); clCol.Children.Add(MakeFieldLabel("Cluster size"));
            _clusterCmb = new ComboBox { Height = 24, Margin = new Thickness(0, 2, 0, 0), VerticalContentAlignment = VerticalAlignment.Center };
            foreach (var c in new[] { "4096 bytes (Default)", "8192 bytes", "16 kilobytes", "32 kilobytes", "64 kilobytes" }) _clusterCmb.Items.Add(c);
            _clusterCmb.SelectedIndex = 0;
            clCol.Children.Add(_clusterCmb); Grid.SetColumn(clCol, 2); fcRow.Children.Add(clCol);
            body.Children.Add(fcRow);

            // Collapsible: Show/Hide advanced format options (expanded by default like Rufus!)
            _advFmtToggle = MakeExpanderLink("⌃ Hide advanced format options");
            _advFmtPanel = new StackPanel { Visibility = Visibility.Visible, Margin = new Thickness(2, 2, 0, 6) };
            _chkQuick = new CheckBox { Content = "Quick format", IsChecked = true, Margin = new Thickness(0, 2, 0, 5) };

            var icoRow = new DockPanel { Margin = new Thickness(0, 0, 0, 5) };
            _chkExtIcon = new CheckBox { Content = "Create extended label and icon files", IsChecked = true, VerticalAlignment = VerticalAlignment.Center };
            var chIcoBtn = new Button { Content = "Change Icon...", Height = 21, FontSize = 10.5, Padding = new Thickness(6, 0, 6, 0), Margin = new Thickness(6, 0, 0, 0), Cursor = Cursors.Hand };
            chIcoBtn.Click += (s, e) => OpenIconStudio();
            _miniIcon = new Image { Width = 20, Height = 20, Source = _activePreviewIcon, Margin = new Thickness(6, 0, 0, 0) };
            _iconLabelHint = new TextBlock { Text = "", FontSize = 10, Foreground = Brushes.DimGray, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(4, 0, 0, 0) };
            DockPanel.SetDock(chIcoBtn, Dock.Right);
            DockPanel.SetDock(_miniIcon, Dock.Right);
            icoRow.Children.Add(chIcoBtn); icoRow.Children.Add(_miniIcon); icoRow.Children.Add(_chkExtIcon);

            var bbRow = new Grid { Margin = new Thickness(0, 0, 0, 2) };
            bbRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.1, GridUnitType.Star) });
            bbRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            _chkBadBlocks = new CheckBox { Content = "Check device for bad blocks", VerticalAlignment = VerticalAlignment.Center };
            _badPassCmb = new ComboBox { Height = 23 };
            foreach (var p in new[] { "1 pass", "2 passes", "3 passes", "4 passes" }) _badPassCmb.Items.Add(p);
            _badPassCmb.SelectedIndex = 0;
            Grid.SetColumn(_chkBadBlocks, 0); Grid.SetColumn(_badPassCmb, 1);
            bbRow.Children.Add(_chkBadBlocks); bbRow.Children.Add(_badPassCmb);

            _advFmtPanel.Children.Add(_chkQuick);
            _advFmtPanel.Children.Add(icoRow);
            _advFmtPanel.Children.Add(bbRow);
            _advFmtPanel.Children.Add(_iconLabelHint);
            _advFmtToggle.Click += (s, e) =>
            {
                bool show = _advFmtPanel.Visibility != Visibility.Visible;
                _advFmtPanel.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
                _advFmtToggle.Content = show ? "⌃ Hide advanced format options" : "⌄ Show advanced format options";
            };
            body.Children.Add(_advFmtToggle);
            body.Children.Add(_advFmtPanel);

            // ═══ SECTION 3: Status ═══
            body.Children.Add(MakeSectionHeader("Status"));
            var statusHost = new Grid { Height = 24, Margin = new Thickness(0, 2, 0, 12) };
            _progressBar = new ProgressBar { Minimum = 0, Maximum = 100, Value = 0, Background = new SolidColorBrush(Color.FromRgb(230, 230, 230)), Foreground = new SolidColorBrush(Color.FromRgb(6, 176, 37)), BorderBrush = new SolidColorBrush(Color.FromRgb(188, 188, 188)), BorderThickness = new Thickness(1) };
            _statusText = new TextBlock { Text = "READY", FontSize = 11.2, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, Foreground = new SolidColorBrush(Color.FromRgb(30, 30, 30)) };
            statusHost.Children.Add(_progressBar);
            statusHost.Children.Add(_statusText);
            body.Children.Add(statusHost);

            // ═══ Bottom Rufus Toolbar (🌐 ℹ️ ⚙️ 📋  [START] [CLOSE]) ═══
            var toolRow = new DockPanel();
            var icons = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
            icons.Children.Add(MakeToolbarBtn("🌐", "Tools: CD/DVD Burner, ISO Builder, Partition Doctor, OS Icon Studio, Downloads", (s, e) => ShowToolsMenu()));
            icons.Children.Add(MakeToolbarBtn("ℹ", "About BootForge / Selected ISO & USB Info", (s, e) => ShowAboutInfo()));
            icons.Children.Add(MakeToolbarBtn("⚙", "Settings (Run as Admin, Local DriveIcons Registry, Portable Info)", (s, e) => ShowSettingsMenu()));
            icons.Children.Add(MakeToolbarBtn("📋", "Open Live Log Window (Ctrl+L)", (s, e) => ToolDialogs.ShowLogDialog(this, () => _logText, () => _logText = "")));
            toolRow.Children.Add(icons);

            var rBtns = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right };
            _startBtn = new Button { Content = "START", Width = 92, Height = 26, Margin = new Thickness(0, 0, 8, 0), FontWeight = FontWeights.SemiBold, Cursor = Cursors.Hand };
            _startBtn.Click += (s, e) => OnStartClicked();
            _cancelBtn = new Button { Content = "CLOSE", Width = 92, Height = 26, Cursor = Cursors.Hand };
            _cancelBtn.Click += (s, e) => { if (_busy && _cts != null) { _cts.Cancel(); Log("Cancellation requested..."); } else Close(); };
            rBtns.Children.Add(_startBtn); rBtns.Children.Add(_cancelBtn);
            DockPanel.SetDock(rBtns, Dock.Right);
            toolRow.Children.Add(rBtns);
            body.Children.Add(toolRow);

            dock.Children.Add(body);
            outerGrid.Children.Add(dock);

            // Full-Window Drag-and-Drop Overlay
            _dropOverlay = new Border
            {
                Background = new SolidColorBrush(Color.FromArgb(225, 22, 60, 130)),
                BorderBrush = new SolidColorBrush(Color.FromRgb(96, 165, 250)),
                BorderThickness = new Thickness(3), Margin = new Thickness(6), CornerRadius = new CornerRadius(8),
                Visibility = Visibility.Collapsed, IsHitTestVisible = false
            };
            var ds = new StackPanel { VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Center };
            ds.Children.Add(new TextBlock { Text = "Drop ISO / IMG / Folder / Icon", FontSize = 18, FontWeight = FontWeights.Bold, Foreground = Brushes.White, HorizontalAlignment = HorizontalAlignment.Center });
            ds.Children.Add(new TextBlock { Text = "BootForge detects BIOS/UEFI, OS & embedded icon automatically", FontSize = 11.5, Foreground = new SolidColorBrush(Color.FromRgb(219, 234, 254)), Margin = new Thickness(0, 6, 0, 0), HorizontalAlignment = HorizontalAlignment.Center });
            _dropOverlay.Child = ds;
            outerGrid.Children.Add(_dropOverlay);

            Content = outerGrid;
        }

        // ── Native File Manager ──────────────────────────────────────────────────────
        private void OpenIsoFileManager()
        {
            var dlg = new Microsoft.Win32.OpenFileDialog
            {
                Title = "Select Bootable ISO or Disk Image",
                Filter = "ISO / Disk Images (*.iso;*.img;*.dd;*.raw;*.dmg;*.vhd;*.vhdx;*.gz;*.bz2;*.xz;*.zip)|*.iso;*.img;*.dd;*.raw;*.dmg;*.vhd;*.vhdx;*.gz;*.bz2;*.xz;*.zip|All files (*.*)|*.*",
                CheckFileExists = true
            };
            if (dlg.ShowDialog(this) == true) LoadImageAsync(dlg.FileName);
        }

        private void ShowSelectMenu()
        {
            var cm = new ContextMenu();
            cm.Items.Add(MkMenu("Select ISO / Disk Image...", (s, e) => OpenIsoFileManager()));
            cm.Items.Add(MkMenu("Download Official OS Images...", (s, e) => ToolDialogs.ShowDownloadsDialog(this)));
            cm.Items.Add(new Separator());
            cm.Items.Add(MkMenu("Folder → Bootable ISO...", (s, e) => ToolDialogs.ShowIsoBuilderDialog(this, "", Log)));
            cm.Items.Add(MkMenu("CD / DVD → Burn ISO or Folder...", (s, e) => ToolDialogs.ShowOpticalBurnerDialog(this, _currentIsoPath, Log)));
            cm.Items.Add(MkMenu("Save USB → ISO / IMG...", (s, e) => SaveUsbToImage()));
            cm.PlacementTarget = _selectArrowBtn;
            cm.IsOpen = true;
        }

        private void ShowToolsMenu()
        {
            var cm = new ContextMenu();
            cm.Items.Add(MkMenu("Official OS Downloads...", (s, e) => ToolDialogs.ShowDownloadsDialog(this)));
            cm.Items.Add(new Separator());
            cm.Items.Add(MkMenu("CD / DVD / Blu-ray Burner (IMAPI2)...", (s, e) => ToolDialogs.ShowOpticalBurnerDialog(this, _currentIsoPath, Log)));
            cm.Items.Add(MkMenu("Folder / USB / Disc → Bootable ISO...", (s, e) => ToolDialogs.ShowIsoBuilderDialog(this, "", Log)));
            cm.Items.Add(MkMenu("Save Selected USB → ISO / IMG...", (s, e) => SaveUsbToImage()));
            cm.Items.Add(new Separator());
            cm.Items.Add(MkMenu("Disk & Partition Table Doctor (USB / SSD / HDD)...", (s, e) => ToolDialogs.ShowPartitionDoctorDialog(this, Log)));
            cm.Items.Add(MkMenu("OS Icon Studio (27 Icons & Change Later)...", (s, e) => OpenIconStudio()));
            cm.Placement = System.Windows.Controls.Primitives.PlacementMode.Top;
            cm.PlacementTarget = this;
            cm.IsOpen = true;
        }

        private void ShowSettingsMenu()
        {
            var cm = new ContextMenu();
            if (!NativeWin32.IsAdmin())
                cm.Items.Add(MkMenu("Restart as Administrator (keeps loaded ISO)...", (s, e) => RelaunchAdmin()));
            var regItem = new MenuItem { Header = "Also register local Windows DriveIcons key", IsCheckable = true, IsChecked = _registerLocalDriveIcon };
            regItem.Click += (s, e) => _registerLocalDriveIcon = regItem.IsChecked;
            cm.Items.Add(regItem);
            cm.Items.Add(new Separator());
            cm.Items.Add(MkMenu("Open Portable Data Folder", (s, e) => { try { Process.Start("explorer.exe", NativeWin32.GetPortableDataDir()); } catch { } }));
            cm.Items.Add(MkMenu("Check Checksums of Loaded ISO...", (s, e) => { if (File.Exists(_currentIsoPath)) ToolDialogs.ShowHashDialog(this, _currentIsoPath); }));
            cm.Placement = System.Windows.Controls.Primitives.PlacementMode.Top;
            cm.PlacementTarget = this;
            cm.IsOpen = true;
        }

        private void ShowAboutInfo()
        {
            string info = "BootForge 4.0 (Pure Native 64-bit C# WPF)\nPortable Data: " + NativeWin32.GetPortableDataDir()
                + "\nIMAPI2 Optical Engine: " + (OpticalEngine.IsImapiAvailable() ? "Ready" : "Unavailable")
                + "\nPrivileges: " + (NativeWin32.IsAdmin() ? "Administrator" : "Standard User");
            if (_inspected != null)
            {
                info += "\n\nLoaded Image: " + _inspected.Name
                    + "\nOS Detected: " + _inspected.OsName
                    + "\nSize: " + NativeWin32.FormatBytes(_inspected.Size)
                    + "\nBoot: " + (_inspected.BootBios ? "BIOS " : "") + (_inspected.BootUefi ? "UEFI " : "") + (_inspected.HasElTorito ? "(El Torito)" : "")
                    + "\n>4GB WIM/ESD: " + (_inspected.HasLargeWim ? "YES (NTFS recommended)" : "No")
                    + "\nEmbedded Icon: " + (_isoIcon.Found ? _isoIcon.SourceLabel : "None (using OS library)");
            }
            MessageBox.Show(this, info, "BootForge Info", MessageBoxButton.OK, MessageBoxImage.Information);
        }

        private void OpenIconStudio()
        {
            var dev = _deviceCmb.SelectedItem as StorageDevice;
            string defTarget = (dev != null && dev.PrimaryLetter.Length > 0) ? (dev.PrimaryLetter + "\\") : "";
            ToolDialogs.ShowIconStudioDialog(this, defTarget, _volLabelTxt.Text, _isoIcon, (osId, custPath, prev) =>
            {
                _activeOsId = osId; _activeCustomIconPath = custPath; _activePreviewIcon = prev ?? IconEngine.GetOsPreview(osId);
                _miniIcon.Source = _activePreviewIcon;
                _iconLabelHint.Text = !string.IsNullOrEmpty(custPath) ? "Icon: custom/ISO selected" : "Icon: " + osId;
            }, Log);
        }

        // ── Device Refresh & ISO Inspection ──────────────────────────────────────────
        private void RefreshDevices()
        {
            bool showHdd = _chkShowUsbHdd != null && _chkShowUsbHdd.IsChecked == true;
            var devs = HardwareEngine.ListStorageDevices(false, showHdd);
            _usbDevices = devs;
            _deviceCmb.Items.Clear();
            foreach (var d in devs)
            {
                _deviceCmb.Items.Add(d);
            }
            if (devs.Count > 0) _deviceCmb.SelectedIndex = 0;
            _footerText.Text = devs.Count == 1 ? "1 device found" : (devs.Count + " devices found");
            UpdateSaveBtnState();
        }

        private void UpdateSaveBtnState()
        {
            if (_saveUsbBtn != null) _saveUsbBtn.IsEnabled = _deviceCmb.SelectedItem is StorageDevice;
        }

        private void UpdateControlStates()
        {
            bool isIso = _bootSelCmb.SelectedIndex == 0;
            _hashBtn.IsEnabled = isIso && File.Exists(_currentIsoPath);
            _imgOptCmb.IsEnabled = isIso && _inspected != null && _inspected.SupportsWue;
        }

        private void UpdateTargetForScheme()
        {
            if (_partSchemeCmb.SelectedIndex == 0) // GPT
            {
                _targetSysCmb.SelectedIndex = 0; // UEFI (non CSM)
            }
            else if (_targetSysCmb.SelectedIndex == 0)
            {
                _targetSysCmb.SelectedIndex = 1; // BIOS or UEFI
            }
        }

        private void LoadImageAsync(string path)
        {
            _currentIsoPath = path;
            string name = Path.GetFileName(path);
            _bootSelCmb.Items[0] = name;
            _bootSelCmb.SelectedIndex = 0;
            _statusText.Text = "Inspecting " + name + "...";
            _progressBar.IsIndeterminate = true;
            Log("Inspecting image: " + path);

            Task.Factory.StartNew(() =>
            {
                try
                {
                    var info = IsoInspector.InspectFile(path, true);
                    Dispatcher.BeginInvoke((Action)(() =>
                    {
                        _progressBar.IsIndeterminate = false;
                        _inspected = info;
                        _hashBtn.IsEnabled = true;
                        _imgOptCmb.IsEnabled = info.SupportsWue;
                        _partSchemeCmb.SelectedIndex = info.RecommendedScheme == "MBR" ? 1 : 0;
                        _targetSysCmb.SelectedIndex = info.RecommendedTarget == "UEFI" ? 0 : (info.RecommendedTarget == "BIOS" ? 2 : 1);
                        _fsCmb.SelectedItem = info.RecommendedFs == "EXFAT" ? "exFAT" : info.RecommendedFs;
                        _volLabelTxt.Text = info.RecommendedLabel;
                        _persistRow.Visibility = info.SupportsPersistence ? Visibility.Visible : Visibility.Collapsed;
                        _chkDualEfi.IsChecked = info.HasLargeWim && info.RecommendedFs == "NTFS";

                        _activeOsId = info.OsId;
                        if (info.EmbeddedIcon != null && info.EmbeddedIcon.Found)
                        {
                            _isoIcon = info.EmbeddedIcon;
                            _activeCustomIconPath = info.EmbeddedIcon.IcoPath;
                            _activePreviewIcon = info.EmbeddedIcon.Preview;
                            _iconLabelHint.Text = "Official icon extracted from ISO (" + info.EmbeddedIcon.SourceLabel + ")";
                        }
                        else
                        {
                            _isoIcon = new ExtractedIconResult { Found = false };
                            _activeCustomIconPath = "";
                            _activePreviewIcon = IconEngine.GetOsPreview(info.OsId);
                            _iconLabelHint.Text = "Using built-in " + info.OsName + " icon";
                        }
                        _miniIcon.Source = _activePreviewIcon;
                        _statusText.Text = "READY";
                        Log(string.Format("Loaded: {0} ({1}, {2}, Bootable={3}, LargeWimOrEsd={4}, Icon={5})",
                            info.Name, info.OsName, NativeWin32.FormatBytes(info.Size), info.IsBootable, info.HasLargeWim,
                            _isoIcon.Found ? _isoIcon.SourceLabel : info.OsId));
                    }));
                }
                catch (Exception ex)
                {
                    Dispatcher.BeginInvoke((Action)(() =>
                    {
                        _progressBar.IsIndeterminate = false;
                        _statusText.Text = "READY";
                        Log("Inspect error: " + ex.Message);
                        MessageBox.Show(this, ex.Message, "Image Inspection Error", MessageBoxButton.OK, MessageBoxImage.Error);
                    }));
                }
            });
        }

        // ── START Execution (Pops up EXACT Rufus Windows User Experience Dialog!) ────
        private void OnStartClicked()
        {
            if (_busy) return;
            var target = _deviceCmb.SelectedItem as StorageDevice;
            if (target == null)
            {
                MessageBox.Show(this, "Please insert and select a target USB device first.", "BootForge", MessageBoxButton.OK, MessageBoxImage.Warning);
                return;
            }
            string bootSel = _bootSelCmb.SelectedIndex == 0 ? "iso" : (_bootSelCmb.SelectedIndex == 1 ? "freedos" : "none");
            if (bootSel == "iso" && !File.Exists(_currentIsoPath))
            {
                OpenIsoFileManager();
                return;
            }

            if (!NativeWin32.IsAdmin())
            {
                var r = MessageBox.Show(this,
                    "BootForge needs Administrator privileges to format and write to:\n" + target.DisplayName + "\n\nRestart as Administrator now (your selected ISO will stay loaded)?",
                    "Administrator Privileges Required", MessageBoxButton.YesNo, MessageBoxImage.Question);
                if (r == MessageBoxResult.Yes) RelaunchAdmin();
                return;
            }

            // Show iconic Rufus "Windows User Experience" dialog for Windows ISOs!
            WueOptions wueToApply = null;
            if (bootSel == "iso" && _inspected != null && _inspected.SupportsWue)
            {
                bool isoHasUnattend = _inspected.Warnings != null && _inspected.Name.ToLowerInvariant().Contains("tiny11");
                if (!ToolDialogs.ShowWueDialog(this, _wue, isoHasUnattend)) return;
                wueToApply = _wue;
            }

            // Safety Warning (exactly like Rufus)
            var warn = MessageBox.Show(this,
                "WARNING: ALL DATA ON DEVICE '" + target.DisplayName + "' WILL BE DESTROYED.\nTo continue with this operation, click OK. To quit click CANCEL.",
                "BootForge", MessageBoxButton.OKCancel, MessageBoxImage.Warning);
            if (warn != MessageBoxResult.OK) return;

            string scheme = _partSchemeCmb.SelectedIndex == 1 ? "MBR" : "GPT";
            string targetSys = _targetSysCmb.SelectedIndex == 0 ? "UEFI" : (_targetSysCmb.SelectedIndex == 2 ? "BIOS" : "BIOS_UEFI");
            string fsRaw = Convert.ToString(_fsCmb.SelectedItem ?? "NTFS");
            string fs = fsRaw.Equals("exFAT", StringComparison.OrdinalIgnoreCase) ? "EXFAT" : fsRaw.ToUpperInvariant();
            int cluster = _clusterCmb.SelectedIndex == 0 ? 0 : (4096 << (_clusterCmb.SelectedIndex - 1));
            string label = _volLabelTxt.Text;
            bool quick = _chkQuick.IsChecked == true;
            bool extIco = _chkExtIcon.IsChecked == true;
            bool badChk = _chkBadBlocks.IsChecked == true;
            int badPasses = _badPassCmb.SelectedIndex + 1;
            bool dualEfi = _chkDualEfi.IsChecked == true;
            bool wtg = _imgOptCmb.SelectedIndex == 1;
            int persistMb = _persistRow.Visibility == Visibility.Visible ? (int)_persistSlider.Value : 0;
            string wm = (_inspected != null && _inspected.RecommendedWriteMode == "DD") ? "DD" : "ISO";
            string iso = _currentIsoPath, oid = _activeOsId, custIco = _activeCustomIconPath;
            bool regIco = _registerLocalDriveIcon;

            _busy = true; _cts = new CancellationTokenSource(); _jobSw.Restart();
            _startBtn.IsEnabled = false; _cancelBtn.Content = "CANCEL";
            _progressBar.Foreground = new SolidColorBrush(Color.FromRgb(6, 176, 37));
            _progressBar.Value = 0; _statusText.Text = "Starting...";
            Log("Starting USB creation on " + target.DisplayName + " (" + scheme + " / " + targetSys + " / " + fs + (dualEfi ? " + Dual UEFI:NTFS" : "") + ")");

            Task.Factory.StartNew(() =>
            {
                try
                {
                    Orchestrator.CreateBootableUsb(target, bootSel, iso, wm, scheme, targetSys, fs, label, cluster, quick, dualEfi, extIco, regIco, true, badChk, badPasses, persistMb, wtg, 1, wueToApply, oid, custIco, SetProgress, Log, _cts.Token);
                    Dispatcher.BeginInvoke((Action)(() =>
                    {
                        _progressBar.Value = 100; _statusText.Text = "READY";
                        TaskbarItemInfo.ProgressState = TaskbarItemProgressState.None;
                        RefreshDevices();
                        MessageBox.Show(this, "Bootable USB created successfully!\nDrive: " + target.Model, "BootForge — Complete", MessageBoxButton.OK, MessageBoxImage.Information);
                    }));
                }
                catch (OperationCanceledException)
                {
                    Log("Operation cancelled by user.");
                    Dispatcher.BeginInvoke((Action)(() => { _progressBar.Value = 0; _statusText.Text = "CANCELLED"; }));
                }
                catch (Exception ex)
                {
                    Log("ERROR: " + ex.Message);
                    Dispatcher.BeginInvoke((Action)(() =>
                    {
                        _progressBar.Foreground = Brushes.Crimson; _statusText.Text = "FAILED";
                        MessageBox.Show(this, ex.Message, "BootForge — Error", MessageBoxButton.OK, MessageBoxImage.Error);
                    }));
                }
                finally
                {
                    _busy = false; _jobSw.Stop();
                    Dispatcher.BeginInvoke((Action)(() =>
                    {
                        _startBtn.IsEnabled = true; _cancelBtn.Content = "CLOSE";
                        TaskbarItemInfo.ProgressState = TaskbarItemProgressState.None;
                    }));
                }
            });
        }

        private void SaveUsbToImage()
        {
            var d = _deviceCmb.SelectedItem as StorageDevice;
            if (d == null) { MessageBox.Show(this, "Select a USB drive first."); return; }
            var sd = new Microsoft.Win32.SaveFileDialog { FileName = "usb_backup.iso", Filter = "Bootable ISO (*.iso)|*.iso|Raw Disk Image (*.img)|*.img|Compressed Raw (*.img.gz)|*.img.gz" };
            if (sd.ShowDialog(this) != true) return;
            string outP = sd.FileName; bool isRaw = outP.EndsWith(".img", StringComparison.OrdinalIgnoreCase) || outP.EndsWith(".gz", StringComparison.OrdinalIgnoreCase);
            _busy = true; _cts = new CancellationTokenSource(); _jobSw.Restart(); _startBtn.IsEnabled = false; _cancelBtn.Content = "CANCEL";
            Task.Factory.StartNew(() =>
            {
                try
                {
                    if (isRaw) HardwareEngine.DdRead("\\\\.\\PhysicalDrive" + d.Index, outP, d.Size, outP.EndsWith(".gz", StringComparison.OrdinalIgnoreCase), SetProgress, _cts.Token);
                    else Orchestrator.FolderToBootableIso(d.PrimaryLetter + "\\", outP, d.Label.Length > 0 ? d.Label : "USB_BOOT", "hybrid", "", "", _chkExtIcon.IsChecked == true, _activeOsId, _activeCustomIconPath, SetProgress, Log, _cts.Token);
                    Dispatcher.BeginInvoke((Action)(() => { _statusText.Text = "READY"; _progressBar.Value = 100; MessageBox.Show(this, "Saved USB image:\n" + outP, "Complete"); }));
                }
                catch (Exception ex) { Dispatcher.BeginInvoke((Action)(() => MessageBox.Show(this, ex.Message, "Save Failed"))); }
                finally { _busy = false; _jobSw.Stop(); Dispatcher.BeginInvoke((Action)(() => { _startBtn.IsEnabled = true; _cancelBtn.Content = "CLOSE"; })); }
            });
        }

        private void SetProgress(double pct, string stage, long done, long total)
        {
            double clamped = Math.Max(0, Math.Min(100, pct));
            double el = Math.Max(0.001, _jobSw.Elapsed.TotalSeconds);
            double spd = done > 0 ? (done / 1048576.0) / el : 0;
            Dispatcher.BeginInvoke((Action)(() =>
            {
                _progressBar.Value = clamped;
                _statusText.Text = spd > 0.1 ? string.Format("{0:F1}%  ({1:F1} MB/s) — {2}", clamped, spd, stage) : string.Format("{0:F1}% — {1}", clamped, stage);
                TaskbarItemInfo.ProgressState = TaskbarItemProgressState.Normal;
                TaskbarItemInfo.ProgressValue = clamped / 100.0;
            }));
        }

        private void Log(string msg) { _logText += string.Format("[{0:HH:mm:ss}] {1}\r\n", DateTime.Now, msg); }

        private void RelaunchAdmin()
        {
            try
            {
                string exe = Process.GetCurrentProcess().MainModule.FileName;
                string args = File.Exists(_currentIsoPath) ? ("\"" + _currentIsoPath + "\"") : "";
                Process.Start(new ProcessStartInfo(exe, args) { UseShellExecute = true, Verb = "runas" });
                Application.Current.Shutdown();
            }
            catch { }
        }

        // ── Micro Helpers ────────────────────────────────────────────────────────────
        private static Grid MakeSectionHeader(string title)
        {
            var g = new Grid { Margin = new Thickness(0, 4, 0, 5) };
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(8) });
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            g.Children.Add(new TextBlock { Text = title, FontSize = 14.5, FontWeight = FontWeights.SemiBold, Foreground = new SolidColorBrush(Color.FromRgb(20, 20, 20)) });
            var line = new Border { Height = 1.5, Background = new SolidColorBrush(Color.FromRgb(40, 40, 40)), VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 2, 0, 0) };
            Grid.SetColumn(line, 2); g.Children.Add(line);
            return g;
        }
        private static TextBlock MakeFieldLabel(string text) { return new TextBlock { Text = text, FontSize = 11.5, Foreground = new SolidColorBrush(Color.FromRgb(30, 30, 30)) }; }
        private static Button MakeExpanderLink(string text) { return new Button { Content = text, Background = Brushes.Transparent, BorderThickness = new Thickness(0), HorizontalAlignment = HorizontalAlignment.Left, Padding = new Thickness(0, 2, 0, 2), FontSize = 11.2, Foreground = new SolidColorBrush(Color.FromRgb(70, 70, 70)), Cursor = Cursors.Hand }; }
        private static Button MakeToolbarBtn(string glyph, string tip, RoutedEventHandler h)
        {
            var b = new Button { Content = glyph, Width = 28, Height = 26, Margin = new Thickness(0, 0, 2, 0), Background = Brushes.Transparent, BorderThickness = new Thickness(0), FontSize = 14, ToolTip = tip, Cursor = Cursors.Hand };
            b.Click += h; return b;
        }
        private static MenuItem MkMenu(string text, RoutedEventHandler h) { var m = new MenuItem { Header = text }; m.Click += h; return m; }
    }
}
