using System;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Http;
using System.Runtime.InteropServices;
using System.Text;
using System.Security.Cryptography;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using System.Web.Script.Serialization;

namespace Slyne
{
    internal static class GitHubUpdates
    {
        private const string Api = "https://api.github.com/repos/mengwEX/slyne/releases/";
        public static readonly Version Current = new Version(typeof(App).Assembly.GetName().Version.ToString(3));
        private static readonly HttpClient Client = new HttpClient(new HttpClientHandler {
            AllowAutoRedirect = false, UseCookies = false
        }) { Timeout = TimeSpan.FromSeconds(30), MaxResponseContentBufferSize = 2 * 1024 * 1024 };

        public sealed class Release
        {
            public string tag_name { get; set; }
            public bool draft { get; set; }
            public bool prerelease { get; set; }
            public Asset[] assets { get; set; }
        }

        public sealed class Asset
        {
            public long id { get; set; }
            public string name { get; set; }
            public string state { get; set; }
            public long size { get; set; }
            public string digest { get; set; }
        }

        public sealed class Update
        {
            public Version Version { get; }
            public Asset Installer { get; }
            public Update(Version version, Asset installer) { Version = version; Installer = installer; }
        }

        private static async Task<HttpResponseMessage> Get(string relativePath, bool download, CancellationToken ct)
        {
            var url = new Uri(Api + relativePath);
            for (int hop = 0; hop <= 3; ++hop) {
                using (var request = new HttpRequestMessage(HttpMethod.Get, url)) {
                    request.Headers.UserAgent.ParseAdd("Slyne/" + Current);
                    request.Headers.Accept.ParseAdd(download ? "application/octet-stream" : "application/vnd.github+json");
                    var response = await Client.SendAsync(request, download ? HttpCompletionOption.ResponseHeadersRead :
                        HttpCompletionOption.ResponseContentRead, ct);
                    if (response.StatusCode == HttpStatusCode.OK) return response;
                    using (response) {
                        int code = (int)response.StatusCode;
                        if (download && (code == 301 || code == 302 || code == 303 || code == 307 || code == 308)) {
                            url = response.Headers.Location;
                            if (url != null && url.IsAbsoluteUri && url.Scheme == "https" && url.IsDefaultPort &&
                                url.UserInfo == "" && (url.Host == "github.com" ||
                                url.Host.EndsWith(".githubusercontent.com", StringComparison.OrdinalIgnoreCase))) continue;
                            throw new InvalidDataException("安装包来源异常，已停止下载。");
                        }
                        if (code == 401 || code == 403 || code == 404)
                            throw new InvalidDataException($"无法读取正式版（{code}）。请稍后重试，或查看 GitHub 发布状态。");
                        throw new InvalidDataException($"GitHub 暂时不可用（{code}），请稍后重试。");
                    }
                }
            }
            throw new InvalidDataException("安装包重定向次数过多。");
        }

        public static async Task<Update> Latest(CancellationToken ct)
        {
            using (var response = await Get("latest", false, ct)) {
                var json = await response.Content.ReadAsStringAsync();
                var release = new JavaScriptSerializer().Deserialize<Release>(json);
                if (release == null || release.draft || release.prerelease ||
                    !Regex.IsMatch(release.tag_name ?? "", @"\Av[0-9]+\.[0-9]+\.[0-9]+\z") ||
                    !Version.TryParse(release.tag_name.Substring(1), out var version) || release.tag_name != "v" + version)
                    throw new InvalidDataException("暂时没有可用的正式版本。");
                if (version <= Current) return null;
                var msi = release.assets?.SingleOrDefault(a => a.name == $"slyne-{version}-windows-x64.msi");
                if (msi == null || msi.state != "uploaded" || msi.id <= 0 || msi.size <= 0 ||
                    msi.size > 64 * 1024 * 1024 || !Regex.IsMatch(msi.digest ?? "", @"\Asha256:[a-fA-F0-9]{64}\z"))
                    throw new InvalidDataException($"v{version} 尚未提供完整的 Windows 安装包和校验信息。");
                return new Update(version, msi);
            }
        }

        private static void VerifyHash(Stream file, Asset asset)
        {
            file.Position = 0;
            using (var sha = SHA256.Create()) {
                var digest = "sha256:" + BitConverter.ToString(sha.ComputeHash(file)).Replace("-", "");
                if (file.Length != asset.size || !digest.Equals(asset.digest, StringComparison.OrdinalIgnoreCase))
                    throw new InvalidDataException("安装包校验失败，已取消本次更新。");
            }
        }

        [DllImport("msi.dll", CharSet = CharSet.Unicode)]
        private static extern uint MsiOpenDatabase(string path, IntPtr mode, out uint db);
        [DllImport("msi.dll", CharSet = CharSet.Unicode)]
        private static extern uint MsiDatabaseOpenView(uint db, string sql, out uint view);
        [DllImport("msi.dll")]
        private static extern uint MsiViewExecute(uint view, uint record);
        [DllImport("msi.dll")]
        private static extern uint MsiViewFetch(uint view, out uint record);
        [DllImport("msi.dll", CharSet = CharSet.Unicode)]
        private static extern uint MsiRecordGetString(uint record, uint field, StringBuilder value, ref uint length);
        [DllImport("msi.dll")]
        private static extern uint MsiCloseHandle(uint handle);

        // Inspect the read-only property table without running any installer actions.
        private static string Property(uint db, string name)
        {
            uint view = 0, record = 0, length = 256;
            var value = new StringBuilder((int)length);
            try {
                if (MsiDatabaseOpenView(db, $"SELECT `Value` FROM `Property` WHERE `Property` = '{name}'", out view) != 0 ||
                    MsiViewExecute(view, 0) != 0 || MsiViewFetch(view, out record) != 0 ||
                    MsiRecordGetString(record, 1, value, ref length) != 0)
                    throw new InvalidDataException("无法确认安装包信息。");
                return value.ToString();
            }
            finally {
                if (record != 0) MsiCloseHandle(record);
                if (view != 0) MsiCloseHandle(view);
            }
        }

        public static void VerifyInstaller(FileStream file, Update update)
        {
            VerifyHash(file, update.Installer);
            if (MsiOpenDatabase(file.Name, IntPtr.Zero, out var db) != 0)
                throw new InvalidDataException("无法读取 Windows 安装包。");
            try {
                if (Property(db, "ProductName") != "Slyne" ||
                    Property(db, "ProductVersion") != update.Version.ToString() ||
                    !Property(db, "UpgradeCode").Equals("{BAA7BA5B-8E28-4F8B-89E4-CC9293212F0F}", StringComparison.OrdinalIgnoreCase))
                    throw new InvalidDataException("安装包与当前产品或目标版本不匹配。");
            }
            finally { MsiCloseHandle(db); }
        }

        public static async Task<string> Download(Update update, IProgress<int> progress, CancellationToken ct)
        {
            var asset = update.Installer;
            var dir = Directory.CreateDirectory(Path.Combine(Profile.Root, "Updates")).FullName;
            var file = Path.Combine(dir, asset.name);
            var part = file + "." + Guid.NewGuid().ToString("N") + ".part";
            try {
                using (var timeout = CancellationTokenSource.CreateLinkedTokenSource(ct)) {
                    timeout.CancelAfter(TimeSpan.FromMinutes(5));
                    using (var response = await Get("assets/" + asset.id, true, timeout.Token))
                    using (var input = await response.Content.ReadAsStreamAsync())
                    using (var output = new FileStream(part, FileMode.CreateNew, FileAccess.ReadWrite, FileShare.None)) {
                        using (timeout.Token.Register(input.Dispose)) {
                            var buffer = new byte[81920];
                            int n, previous = -1;
                            while ((n = await input.ReadAsync(buffer, 0, buffer.Length, timeout.Token)) > 0) {
                                if (output.Length + n > asset.size) throw new InvalidDataException("安装包大小异常。");
                                output.Write(buffer, 0, n);
                                int percent = (int)(output.Length * 100 / asset.size);
                                if (percent != previous) progress.Report(previous = percent);
                            }
                        }
                        VerifyHash(output, asset);
                    }
                }
                ct.ThrowIfCancellationRequested();
                if (File.Exists(file)) File.Replace(part, file, null);
                else File.Move(part, file);
                return file;
            }
            finally { File.Delete(part); }
        }
    }
}
