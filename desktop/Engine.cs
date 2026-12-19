using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Text;
using System.Threading.Tasks;
using System.Web.Script.Serialization;

namespace Slyne
{
    public sealed class Listener
    {
        public string[] apps { get; set; }
        public int port { get; set; }
    }

    public sealed class Report
    {
        public bool ok { get; set; }
        public string catalog { get; set; }
        public string[] labels { get; set; }
        public int nodes { get; set; }
        public int skipped { get; set; }
        public Listener[] listeners { get; set; }
    }

    // The desktop holds only a control pipe. The Rust process owns all workers.
    public sealed class Engine : IDisposable
    {
        private readonly string config;
        private readonly Process child;
        private readonly Task<string> errors;

        public Engine(Profile profile, bool inspect = false)
        {
            string exe = Path.Combine(Profile.Bin, "slyne.exe");
            if (!File.Exists(exe)) throw new FileNotFoundException("缺少配套的 slyne.exe，请检查安装目录。");
            if (!inspect)
            {
                if (!profile.Local && profile.Apps.Exists(a=>a.enabled && a.include_children) &&
                    !new System.Security.Principal.WindowsPrincipal(System.Security.Principal.WindowsIdentity.GetCurrent())
                        .IsInRole(System.Security.Principal.WindowsBuiltInRole.Administrator))
                    throw new InvalidOperationException("包含子进程需要管理员权限。请先从托盘退出 Slyne，再以管理员身份运行。");
                if (!File.Exists(profile.Core)) throw new FileNotFoundException("请先在运行设置中选择 Mihomo 内核。");
                if (!profile.Local && !File.Exists(profile.Filter))
                    throw new FileNotFoundException("自动接管需要 ProxiFyre 和 Windows Packet Filter。请检查运行设置。");
            }
            config = Path.Combine(Path.GetTempPath(), "slyne-" + Guid.NewGuid().ToString("N") + ".json");
            string action = inspect ? "nodes --import" : "run --stdio" + (profile.Local ? " --local" : "");
            var info = new ProcessStartInfo(exe, $"--config \"{config}\" {action}") {
                CreateNoWindow = true, UseShellExecute = false, RedirectStandardInput = true,
                RedirectStandardError = true, RedirectStandardOutput = true,
                StandardErrorEncoding = Encoding.UTF8, StandardOutputEncoding = Encoding.UTF8
            };
            info.EnvironmentVariables.Remove("SLYNE_SUBSCRIPTION_URL");
            for (int i = 0; i < profile.Providers.Count; ++i)
                if (inspect && profile.Providers[i].Source == "url")
                    info.EnvironmentVariables["SLYNE_SUBSCRIPTION_" + i] = profile.Providers[i].Link;
            try
            {
                File.WriteAllText(config, profile.EngineJson());
                child = Process.Start(info);
                errors = child.StandardError.ReadToEndAsync();
            }
            catch { File.Delete(config); throw; }
        }

        public async Task<Report> Ready()
        {
            var read = child.StandardOutput.ReadLineAsync();
            if (await Task.WhenAny(read, Task.Delay(52000)) != read)
                throw new TimeoutException("等待内核超时，请检查订阅或内核。");
            var line = await read;
            File.Delete(config);
            if (line == null) throw new InvalidOperationException(await Failure());
            var report = new JavaScriptSerializer {MaxJsonLength = 33554432}.Deserialize<Report>(line);
            if (report?.ok != true) throw new InvalidDataException("无法读取节点，请检查订阅来源与网络。");
            return report;
        }

        public async Task<string> Failure()
        {
            var message = (await errors).Trim();
            return message.Length > 0 ? message : "代理进程已结束。";
        }

        public void Stop()
        {
            try { child.StandardInput.Close(); } catch (IOException) { }
        }

        public void Dispose()
        {
            Stop();
            if (!child.WaitForExit(4000)) {
                try { child.Kill(); } catch (InvalidOperationException) { }
            }
            child.Dispose();
            File.Delete(config);
        }
    }
}
