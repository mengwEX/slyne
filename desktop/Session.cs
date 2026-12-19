using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using Microsoft.Win32;

namespace Slyne
{
    public partial class MainWindow
    {
        private void LoadPreferences()
        {
            Core.Text = profile.Core;
            Filter.Text = profile.Filter;
            BasePort.Text = profile.Port.ToString();
            (profile.Local ? Local : Auto).IsChecked = true;
        }

        private void SelectEngine(object s, RoutedEventArgs e)
        {
            FilterFields.Visibility = ShowIf(s == Auto);
            EngineNote.Text = s == Auto ?
                "需要 Windows Packet Filter 驱动。仅转发能识别所属应用的新 TCP 和 UDP 连接。系统 DNS 保持原样。过滤器可能增加网络开销。" :
                "不启用驱动。启动后请用列表中的启动按钮，或给应用手动填写本地代理端口。不支持代理的应用不会被接管。";
        }

        private static int ParseNumber(string value, int min, int max)
        {
            if (!int.TryParse(value, out int n) || n < min || n > max)
                throw new FormatException($"请输入 {min} 至 {max} 之间的整数。");
            return n;
        }

        private void Browse(object s, RoutedEventArgs e)
        {
            var field = (TextBox)FindName((string)((Button)s).Tag);
            var picker = new OpenFileDialog { Filter = field == Subscription ?
                "节点配置|*.yml;*.yaml;*.json;*.conf;*.txt|所有文件|*.*" : "可执行文件|*.exe" };
            if (picker.ShowDialog(this) == true) {
                field.Text = picker.FileName;
                if (field == Subscription) CountNodes(null, null);
            }
        }

        private void SavePreferences(object s, RoutedEventArgs e)
        {
            try {
                var next = profile.Clone();
                next.Port = ParseNumber(BasePort.Text, 1024, 65535);
                next.Core = Core.Text.Trim();
                next.Filter = Filter.Text.Trim();
                next.Local = Local.IsChecked == true;
                Commit(next);
                Home.IsChecked = true;
            }
            catch (Exception ex) { Notify(ex.Message); }
        }

        private bool reapply;
        private void ApplyChanges(object s, RoutedEventArgs e)
        {
            reapply = true;
            Stop();
        }

        private void Stop()
        {
            if (engine == null || stopping) return;
            stopping = true;
            engine.Stop();
            Refresh();
        }

        private async void Toggle(object s, RoutedEventArgs e)
        {
            if (engine != null) { Stop(); return; }
            if (!profile.Apps.Any(a => a.enabled)) { Notify("请先添加并启用至少一个应用。"); return; }
            Notify("");
            System.Threading.Mutex filterLock = null;
            try {
                if (!profile.Local) {
                    filterLock = new System.Threading.Mutex(false, @"Local\Slyne.PacketFilter", out bool acquired);
                    if (!acquired)
                        throw new InvalidOperationException("另一个 Slyne 实例正在接管应用。请先停止该实例的代理，或使用轻量模式。");
                }
                activeLocal = profile.Local;
                engine = new Engine(profile);
                Refresh();
                var report = await engine.Ready();
                if (engine == null || stopping) return;
                foreach (var listener in report.listeners)
                    foreach (var app in listener.apps) ports.Add(app, listener.port);
                activeCount = ports.Count;
                ready = true;
                Refresh();
                var error = await engine.Failure();
                if (!stopping && engine != null) Notify(error);
            }
            catch (Exception ex) { if (!stopping) Notify(ex.Message); }
            finally {
                var old = engine;
                engine = null;
                old?.Dispose();
                filterLock?.Dispose();
                ready = stopping = pending = false;
                ports.Clear();
                Refresh();
                if (reapply) { reapply = false; Toggle(null, null); }
            }
        }

        private void Launch(object s, RoutedEventArgs e)
        {
            var row = Row(s);
            if (!ready || stopping || !activeLocal || pending || row.Port == 0) return;
            try {
                string proxy = $"http://127.0.0.1:{row.Port}";
                var info = new ProcessStartInfo(row.Path) {
                    WorkingDirectory = Path.GetDirectoryName(row.Path), UseShellExecute = false
                };
                if (new[] {"chrome","msedge","brave","vivaldi"}.Contains(Path.GetFileNameWithoutExtension(row.Path).ToLowerInvariant())) {
                    string dir = Path.Combine(Profile.Root, "Browsers", row.Name + "-" + row.Port);
                    info.Arguments = $"--user-data-dir=\"{dir}\" --proxy-server={proxy} --disable-quic";
                } else {
                    foreach (var key in new[] {"HTTP_PROXY","HTTPS_PROXY","ALL_PROXY"})
                        info.EnvironmentVariables[key] = proxy;
                    info.EnvironmentVariables["NO_PROXY"] = "localhost,127.0.0.1,::1";
                }
                Process.Start(info)?.Dispose();
            }
            catch (Exception ex) { Notify(ex.Message); }
        }
    }
}
