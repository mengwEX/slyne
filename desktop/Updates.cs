using System;
using System.Diagnostics;
using System.IO;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Media;
using System.Windows.Threading;
using Forms = System.Windows.Forms;

namespace Slyne
{
    public partial class MainWindow
    {
        private readonly DispatcherTimer updateTimer = new DispatcherTimer { Interval = TimeSpan.FromHours(6) };
        private readonly CancellationTokenSource updateLifetime = new CancellationTokenSource();
        private readonly string manualChecks = Path.Combine(Profile.Root, "manual-updates");
        private GitHubUpdates.Update available;
        private Forms.ToolStripMenuItem updateMenu;
        private bool checking;

        private void InitializeUpdates(Forms.ContextMenuStrip menu)
        {
            if (!Profile.Stable) {
                Version.Text = "Slyne   /   开发版";
                ChannelVersion.Text = "开发版";
                UpdateStatus.Text = "使用独立的开发配置，不接收正式版更新。";
                UpdateActions.Visibility = Visibility.Collapsed;
                return;
            }

            ChannelVersion.Text = $"正式版   v{GitHubUpdates.Current}";
            updateMenu = new Forms.ToolStripMenuItem("软件更新", null, (s,e) => OpenUpdates(null, null));
            menu.Items.Insert(1, updateMenu);
            RefreshUpdateBadge();
            AutoCheck.IsChecked = !File.Exists(manualChecks);
            UpdateStatus.Text = AutoCheck.IsChecked == true ? "启动时和每 6 小时检查一次" : "自动检查已关闭";
            updateTimer.Tick += CheckNow;
            Loaded += (s,e) => {
                if (AutoCheck.IsChecked == true && !updateTimer.IsEnabled) {
                    updateTimer.Start();
                    CheckNow(null, null);
                }
            };
        }

        private void StopUpdates()
        {
            updateTimer.Stop();
            if (!updateLifetime.IsCancellationRequested) updateLifetime.Cancel();
        }

        private void OpenUpdates(object s, RoutedEventArgs e)
        {
            Restore();
            Setup.IsChecked = true;
            Preferences.ScrollToTop();
        }

        private void RefreshTray()
        {
            tray.Text = Profile.Channel + " · " + SideStatus.Text + (available == null ? "" : $" · 新版 v{available.Version}");
        }

        private void RefreshUpdateBadge()
        {
            Version.Text = available == null ? $"Slyne   /   {GitHubUpdates.Current}" : $"↑   发现新版 v{available.Version}";
            Version.Foreground = (Brush)FindResource(available == null ? "Muted" : "Accent");
            updateMenu.Text = available == null ? "软件更新" : $"查看新版 v{available.Version}";
            InstallButton.Visibility = ShowIf(available != null);
            RefreshTray();
        }

        private void ToggleChecks(object sender, RoutedEventArgs e)
        {
            try {
                if (AutoCheck.IsChecked == true) {
                    File.Delete(manualChecks);
                    updateTimer.Start();
                    CheckNow(null, null);
                } else {
                    Directory.CreateDirectory(Profile.Root);
                    File.WriteAllText(manualChecks, "");
                    updateTimer.Stop();
                    if (available == null) UpdateStatus.Text = "自动检查已关闭";
                }
            }
            catch (Exception) {
                AutoCheck.IsChecked = updateTimer.IsEnabled;
                UpdateStatus.Text = "无法保存更新偏好，请检查配置目录权限。";
            }
        }

        private void BusyUpdating(bool busy)
        {
            checking = busy;
            UpdateActions.IsEnabled = !busy;
        }

        private async void CheckNow(object sender, EventArgs e)
        {
            if (checking || updateLifetime.IsCancellationRequested || !Profile.Stable) return;
            BusyUpdating(true);
            UpdateStatus.Text = "正在检查 GitHub 正式版…";
            try {
                available = await Task.Run(() => GitHubUpdates.Latest(updateLifetime.Token));
                if (updateLifetime.IsCancellationRequested) return;
                RefreshUpdateBadge();
                UpdateStatus.Text = available == null ? $"已是最新版本   ·   {DateTime.Now:MM/dd HH:mm} 检查" :
                    $"发现 v{available.Version}   ·   Windows x64   ·   {available.Installer.size / 1048576.0:F1} MB";
            }
            catch (InvalidDataException ex) { UpdateStatus.Text = ex.Message; }
            catch (Exception) { UpdateStatus.Text = "检查失败，请确认能访问 GitHub 后重试。"; }
            finally { BusyUpdating(false); }
        }

        private async void DownloadUpdate(object sender, RoutedEventArgs e)
        {
            if (checking || available == null) return;
            BusyUpdating(true);
            var update = available;
            UpdateStatus.Text = "正在连接 GitHub…";
            try {
                var progress = new Progress<int>(n => UpdateStatus.Text = $"正在下载 v{update.Version}   ·   {n}%");
                string file = await Task.Run(() => GitHubUpdates.Download(update, progress, updateLifetime.Token));
                if (updateLifetime.IsCancellationRequested) return;
                UpdateStatus.Text = $"v{update.Version} 已下载并校验";
                var answer = MessageBox.Show(this,
                    $"现在退出 Slyne 并安装 v{update.Version}？\n\n" +
                    (engine == null ? "" : "当前代理连接将中断。\n") +
                    "保留应用、规则集和代理商。安装后可从开始菜单重新打开 Slyne。",
                    "安装更新", MessageBoxButton.YesNo, MessageBoxImage.Question, MessageBoxResult.No);
                if (answer != MessageBoxResult.Yes) return;
                using (var installer = File.Open(file, FileMode.Open, FileAccess.Read, FileShare.Read)) {
                    GitHubUpdates.VerifyInstaller(installer, update);
                    Process.Start(new ProcessStartInfo(Path.Combine(Environment.SystemDirectory, "msiexec.exe"),
                        "/i \"" + file + "\" /norestart") { UseShellExecute = false, WorkingDirectory = Environment.SystemDirectory })?.Dispose();
                }
                Quit();
                Application.Current.Shutdown();
            }
            catch (InvalidDataException ex) { UpdateStatus.Text = ex.Message; }
            catch (Exception) { UpdateStatus.Text = "更新未完成，请检查网络、磁盘空间和安装权限后重试。"; }
            finally { BusyUpdating(false); }
        }
    }
}
