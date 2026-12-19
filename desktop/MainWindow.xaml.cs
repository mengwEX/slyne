using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using Forms = System.Windows.Forms;
using Microsoft.Win32;

namespace Slyne
{
    public partial class MainWindow : Window
    {
        private readonly string profileFile;
        private Profile profile;
        private readonly Forms.NotifyIcon tray;
        private List<AppRow> rows = new List<AppRow>();
        private List<AppRow> processes = new List<AppRow>();
        private readonly Dictionary<string, int> ports = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);
        private Policy editing;
        private Engine engine;
        private bool ready, stopping, pending, activeLocal;
        private int activeCount;
        private static Visibility ShowIf(bool visible) => visible ? Visibility.Visible : Visibility.Collapsed;

        public MainWindow()
        {
            profileFile = Path.Combine(Profile.Root, "profile.json");
            profile = Profile.Load(profileFile);
            InitializeComponent();
            DrawStreams();
            DataObject.AddPastingHandler(Link, (o,e) => Dispatcher.BeginInvoke(new Action(() => CountNodes(null,null))));
            Version.Text = "Slyne   /   " + typeof(App).Assembly.GetName().Version.ToString(3);
            Home.IsChecked = true;
            LoadPreferences();
            Refresh();

            var menu = new Forms.ContextMenuStrip();
            menu.Items.Add("打开 Slyne", null, (s, e) => Restore());
            menu.Items.Add("停止代理", null, (s, e) => Stop());
            menu.Items.Add("退出", null, (s, e) => { Quit(); Application.Current.Shutdown(); });
            tray = new Forms.NotifyIcon {
                Icon = System.Drawing.Icon.ExtractAssociatedIcon(typeof(App).Assembly.Location),
                Text = "Slyne", ContextMenuStrip = menu, Visible = true
            };
            tray.DoubleClick += (s, e) => Restore();
            Closing += (s, e) => {
                if (tray.Visible) { e.Cancel = true; Hide(); }
            };
            Application.Current.Exit += (s, e) => Quit();
            Application.Current.SessionEnding += (s, e) => Quit();
        }

        private void Quit()
        {
            reapply = false;
            if (tray != null && tray.Visible) { tray.Visible = false; tray.Dispose(); }
            var old = engine;
            engine = null;
            old?.Dispose();
        }

        private void DrawStreams()
        {
            for (int i = 0; i < 34; i++)
            {
                var ink = new LinearGradientBrush(Color.FromArgb(0, 102, 113, 245),
                    Color.FromArgb(0, 162, 119, 255), 0);
                ink.GradientStops.Add(new GradientStop(Color.FromArgb(114, 115, 96, 249), .49));
                ink.GradientStops.Add(new GradientStop(Color.FromArgb(86, 127, 154, 255), .72));
                Streams.Children.Add(new System.Windows.Shapes.Path {
                    Data = Geometry.Parse($"M0,{110-i*2} C160,{130-i*4} 192,{-94+i*5} 320,{42+i*3} S505,{54-i*3} 540,{18-i}"),
                    Stroke = ink, StrokeThickness = 1.1
                });
            }
        }

        private void Restore() { Show(); WindowState = WindowState.Normal; Activate(); }
        private void Minimize(object s, RoutedEventArgs e) => WindowState = WindowState.Minimized;
        private void Maximize(object s, RoutedEventArgs e) =>
            WindowState = WindowState == WindowState.Maximized ? WindowState.Normal : WindowState.Maximized;
        private void ToTray(object s, RoutedEventArgs e) => Hide();
        private void Dismiss(object s, RoutedEventArgs e) => Notice.Visibility = Visibility.Collapsed;
        private void Notify(string text)
        {
            Message.Text = text;
            Notice.Visibility = ShowIf(!string.IsNullOrEmpty(text));
        }

        private void Navigate(object s, RoutedEventArgs e)
        {
            if (AppsPage == null) return;
            Notify("");
            bool home = s == Home, nodes = s == Node, library = s == Library;
            PageHeader.Visibility = ShowIf(!home);
            LibraryPage.Visibility = ShowIf(library || nodes);
            RefreshSets();
            AddLabel.Text = home ? "添加应用" : nodes ? "添加代理商" : "新建规则集";
            PageTitle.Text = home ? "应用代理" : library ? "规则集" : nodes ? "代理商" : "运行设置";
            PageDesc.Text = home ? (profile.Local ? "为选中的应用提供本地端口，需由应用主动使用代理。" :
                "只接管已启用的应用，其余应用保持原有网络路径。") :
                library ? "一套域名规则可以分配给多个应用。未引用它的应用不受影响。" : nodes ? "粘贴订阅链接导入全部节点，再为每个应用独立选用。" : "选择接入方式与内核，Slyne 不会改写系统代理。";
            AppsPage.Visibility = ShowIf(home);
            AddButton.Visibility = ShowIf(home || library || nodes);
            Preferences.Visibility = ShowIf(s == Setup);
            EnginePage.Visibility = ShowIf(s == Setup);
            Preferences.ScrollToTop();
        }

        private void Refresh()
        {
            RefreshSets();
            QuickPick.Visibility = ShowIf(profile.Sets.Count == 0 && profile.Providers.Count == 1);
            int count = profile.Apps.Count(a => a.enabled);
            Count.Text = profile.Apps.Count.ToString();
            string mode = profile.Local ? "轻量模式" : "按应用接管";
            string node = profile.Apps.Where(a => a.enabled).Select(a => a.provider).Distinct().Count() + " 个代理商";
            bool busy = engine != null;
            SideStatus.Text = stopping ? "停止中" : ready ? (activeLocal ? "本地监听中" : "过滤器运行中") : busy ? "启动中" : "未启动";
            if (tray != null) tray.Text = "Slyne · " + SideStatus.Text;
            Lamp.Fill = ready ? (Brush)FindResource("Accent") : Brushes.LightSlateGray;
            Footer.Text = profile.Local ? "仅监听本地端口，应用需主动连接" : "未选中的应用保持原有网络路径";
            StateTitle.Text = ready ? (activeLocal ? "本地代理已启动" : "应用过滤器已启动") :
                busy ? "正在启动代理…" : "代理未启动";
            ApplyNow.Visibility = ShowIf(pending && ready && !stopping);
            StateDetail.Text = pending ? "当前仍按原配置运行，应用更改后生效" :
                $"{mode}    ·    {(ready ? activeCount : count)} 个应用    ·    {node}";
            StateDetail.ToolTip = StateDetail.Text;
            PowerText.Text = stopping ? "停止中…" : busy ? (ready ? "停止代理" : "取消启动") : "启动代理";
            Power.IsEnabled = !stopping;
            var exits = profile.Providers.Select(x => x.Name).ToArray();
            var rules = new[] { "应用全局" }.Concat(profile.Sets.Select(x => x.name)).ToArray();
            rows = profile.Apps.Select(a => new AppRow(a,
                activeLocal && ready && !pending && ports.TryGetValue(a.path, out int p) ? p : 0) { ProviderChoices = exits, RuleChoices = rules, NodeChoices = profile.Providers.First(x => x.Name == a.provider).Choices() }).ToList();
            FilterRows();
        }

        private static bool Matches(AppRow item, string search) =>
            item.Path.IndexOf(search.Trim(), StringComparison.OrdinalIgnoreCase) >= 0;

        private void SearchChanged(object s, TextChangedEventArgs e)
        {
            if (IsInitialized) FilterRows();
        }

        private void FilterRows()
        {
            var visible = rows.Where(a => Matches(a, Search.Text)).ToArray();
            Rows.ItemsSource = visible;
            SearchHint.Visibility = ShowIf(Search.Text.Length == 0);
            Empty.Visibility = ShowIf(visible.Length == 0);
            EmptyTitle.Text = rows.Count == 0 ? "选择第一个应用" : "未找到应用";
            EmptyDesc.Text = rows.Count == 0 ? "默认使用应用全局，也可以分配已有的规则集。" : "试试其他文件名或路径。";
            EmptyActions.Visibility = ShowIf(rows.Count == 0);
            EmptyButton.Content = profile.Providers.Count == 0 ? "导入订阅" : "从运行中选择";
            if (profile.Providers.Count == 0) {
                EmptyTitle.Text = "从一个代理商开始";
                EmptyDesc.Text = "粘贴订阅链接，自动识别节点，再选择要接管的应用。";
            }
            Running.ItemsSource = processes.Where(a => Matches(a, FindProcess.Text)).ToArray();
        }

        private void Commit(Profile next)
        {
            next.Save(profileFile);
            profile = next;
            pending = engine != null;
            if (pending && !next.Apps.Any(a => a.enabled)) Stop();
            Notify("");
            Refresh();
        }

        private async void Add(object s, RoutedEventArgs e)
        {
            if (Home.IsChecked != true) { NewSet(s, e); return; }
            if (profile.Providers.Count == 0) { Node.IsChecked = true; NewSet(null, null); return; }
            AppPath.Text = "";
            Children.IsChecked = true;
            PopulateChoices(null, null);
            PanelTitle.Text = "添加应用";
            PanelError.Text = "正在读取运行中的应用…";
            Editor.Visibility = Visibility.Collapsed;
            Overlay.Visibility = Picker.Visibility = Visibility.Visible;
            FindProcess.Clear();
            FindProcess.Focus();
            processes = await Task.Run(() => {
                var paths = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
                foreach (var proc in Process.GetProcesses())
                {
                    using (proc) {
                        try {
                            string path = proc.MainModule?.FileName;
                            if (!string.IsNullOrEmpty(path) && !Blocked(path) &&
                                !path.StartsWith(Environment.SystemDirectory + "\\", StringComparison.OrdinalIgnoreCase))
                                paths.Add(path);
                        }
                        catch (System.ComponentModel.Win32Exception) { }
                        catch (InvalidOperationException) { }
                        catch (NotSupportedException) { }
                    }
                }
                return paths.Select(p => new AppRow(new Policy {path = p})).OrderBy(a => a.Name).ToList();
            });
            if (Overlay.Visibility != Visibility.Visible || Picker.Visibility != Visibility.Visible) { processes.Clear(); return; }
            PanelError.Text = processes.Count == 0 ? "请浏览本地 EXE 文件。" : "";
            FilterRows();
        }

        private static bool Blocked(string path)
        {
            string name = Path.GetFileName(path).ToLowerInvariant();
            return name == "slyne.exe" || name == "slyne.desktop.exe" || name.StartsWith("mihomo") ||
                name == "proxifyre.exe" || name == "svchost.exe";
        }

        private void PickFile(object s, RoutedEventArgs e)
        {
            if (Overlay.Visibility != Visibility.Visible && (profile.Sets.Count > 0 || profile.Providers.Count != 1)) { Add(s, e); return; }
            var dialog = new OpenFileDialog { Filter = "Windows 应用|*.exe", Multiselect = true };
            if (dialog.ShowDialog(this) == true) AddPaths(dialog.FileNames);
        }

        private void PickProcess(object s, RoutedEventArgs e) => AddPaths(new[] { Row(s).Path });
        private static AppRow Row(object sender) => (AppRow)((FrameworkElement)sender).DataContext;
        private void AddPaths(string[] paths)
        {
            try {
                var next = profile.Clone();
                foreach (string path in paths)
                {
                    if (Blocked(path) || !File.Exists(path) || !path.EndsWith(".exe", StringComparison.OrdinalIgnoreCase)
                        || path.StartsWith(@"\\") || path.Equals(next.Core, StringComparison.OrdinalIgnoreCase))
                        throw new InvalidOperationException("请选择本地应用，不能接管 Slyne、系统共享服务或代理内核。");
                    if (!next.Apps.Any(a => a.path.Equals(path, StringComparison.OrdinalIgnoreCase)))
                        next.Apps.Add(new Policy {path = path,
                           include_children = Overlay.Visibility != Visibility.Visible || Children.IsChecked == true,
                           node = Overlay.Visibility == Visibility.Visible ? SelectedNode : profile.Providers[0].Default, provider = Overlay.Visibility == Visibility.Visible ? (string)ActiveProvider.SelectedItem : profile.Providers[0].Name, rule_set = Overlay.Visibility == Visibility.Visible ? Choice : null});
                }
                if (next.Apps.Count == profile.Apps.Count) throw new InvalidOperationException("该应用已在列表中。");
                Commit(next);
                Search.Clear();
                Cancel(null, null);
            }
            catch (Exception ex) { if (Overlay.Visibility == Visibility.Visible) PanelError.Text = ex.Message; else Notify(ex.Message); }
        }

        private void PickNode(object s, EventArgs e)
        {
            var box = (ComboBox)s;
            if (!(box.DataContext is AppRow row) || !(box.SelectedItem is string choice) || choice == row.Node) return;
            var next = profile.Clone();
            next.Apps.Single(a => a.path == row.Path).node = choice;
            try { Commit(next); }
            catch (Exception ex) { Notify(ex.Message); Refresh(); }
        }
        private void PickProvider(object s, EventArgs e) => ChangeChoice((ComboBox)s, false);
        private void PickPolicy(object s, EventArgs e) => ChangeChoice((ComboBox)s, true);
        private void ChangeChoice(ComboBox box, bool rule)
        {
            if (!(box.DataContext is AppRow row) || !(box.SelectedItem is string choice)) return;
            if ((rule ? row.Mode : row.Provider) == choice) return;
            var next = profile.Clone();
            var app = next.Apps.SingleOrDefault(a => a.path == row.Path);
            if (app == null) return;
            if (rule) app.rule_set = box.SelectedIndex == 0 ? null : choice;
            else {
                app.provider = choice;
                app.node = profile.Providers.Single(x => x.Name == choice).Default;
            }
            try { Commit(next); }
            catch (Exception ex) { Notify(ex.Message); Refresh(); }
        }

        private void Flip(object s, RoutedEventArgs e)
        {
            var row = Row(s);
            var next = profile.Clone();
            next.Apps.Single(a => a.path == row.Path).enabled = !row.Enabled;
            try { Commit(next); }
            catch (Exception ex) { Notify(ex.Message); Refresh(); }
        }

        private void Edit(object s, RoutedEventArgs e)
        {
            var row = Row(s);
            editing = row.Rule;
            PanelTitle.Text = row.Name;
            PanelError.Text = "";
            AppPath.Text = row.Path;
            Overlay.Visibility = Editor.Visibility = Visibility.Visible;
            Picker.Visibility = Visibility.Collapsed;
            PopulateChoices(editing.rule_set, editing.provider);
            Children.IsChecked = editing.include_children;
            if (editing.node != null) ActiveNode.SelectedItem = editing.node;
        }

        private static string[] Domains(string text)
        {
            var set = new HashSet<string>();
            foreach (var line in text.Split(new[] {'\n','\r'}, StringSplitOptions.RemoveEmptyEntries))
            {
                if (string.IsNullOrWhiteSpace(line)) continue;
                string d = line.Trim().ToLowerInvariant();
                if (d.Length > 253 || System.Net.IPAddress.TryParse(d, out _) ||
                    d.Split('.').Any(p => p.Length == 0 || p.Length > 63 || p.StartsWith("-") ||
                        p.EndsWith("-") || p.Any(c => !"abcdefghijklmnopqrstuvwxyz0123456789-".Contains(c))))
                    throw new FormatException("每行请输入一个域名后缀，不含通配符、端口或 URL。");
                set.Add(d);
            }
            return set.ToArray();
        }

        private void SaveApp(object s, RoutedEventArgs e)
        {
            try {
                var next = profile.Clone();
                var a = next.Apps.Single(x => x.path == editing.path);
                a.rule_set = Choice;
                a.provider = (string)ActiveProvider.SelectedItem;
                a.node = SelectedNode;
                a.include_children = Children.IsChecked == true;
                Commit(next);
                Cancel(null, null);
            }
            catch (Exception ex) { PanelError.Text = ex.Message; }
        }

        private void Remove(object s, RoutedEventArgs e)
        {
            try {
                var next = profile.Clone();
                next.Apps.RemoveAll(a => a.path == editing.path);
                Commit(next);
                Cancel(null, null);
            }
            catch (Exception ex) { PanelError.Text = ex.Message; }
        }

        private void Shade(object s, MouseButtonEventArgs e)
        {
            if (e.OriginalSource == Overlay) Cancel(null, null);
        }
        private void Cancel(object s, RoutedEventArgs e)
        {
            Overlay.Visibility = Visibility.Collapsed;
            processes.Clear();
            requestId++;
            Link.Clear();
            Running.ItemsSource = null;
        }
        private void Keys(object s, KeyEventArgs e)
        {
            if (e.Key == Key.Escape) Cancel(null, null);
            if (Keyboard.Modifiers == ModifierKeys.Control && Home.IsChecked == true && !Overlay.IsVisible) {
                if (e.Key == Key.F) Search.Focus();
                if (e.Key == Key.N) Add(null, null);
            }
        }
    }
}
