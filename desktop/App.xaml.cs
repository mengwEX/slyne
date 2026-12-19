using System;
using System.Threading;
using System.Windows;

namespace Slyne
{
    public partial class App : Application
    {
        private Mutex instance;
        protected override void OnStartup(StartupEventArgs e)
        {
            base.OnStartup(e);
            instance = new Mutex(true, @"Local\" + Profile.Channel + ".Desktop", out bool first);
            if (!first)
            {
                MessageBox.Show("Slyne 已经在运行。双击通知区域中的图标即可打开。", "Slyne");
                Shutdown();
                return;
            }
            try { new MainWindow().Show(); }
            catch (Exception ex)
            {
                MessageBox.Show("无法打开 Slyne，已保留原配置。\n" + ex.Message, "Slyne");
                Shutdown(1);
            }
        }
        protected override void OnExit(ExitEventArgs e)
        {
            instance?.Dispose();
            base.OnExit(e);
        }
    }
}
