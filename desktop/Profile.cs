using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Web.Script.Serialization;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Interop;
using System.Windows;

namespace Slyne
{
    public sealed class Policy
    {
        public string path { get; set; }
        public bool enabled { get; set; } = true;
        public string node { get; set; }
        public bool include_children { get; set; } = true;
        public string provider { get; set; }
        public string rule_set { get; set; }
        public Policy Clone() => (Policy)MemberwiseClone();
    }

    public sealed class RuleSet
    {
        public string name { get; set; }
        public string fallback { get; set; } = "proxy";
        public string[] proxy { get; set; } = Array.Empty<string>();
        public string[] direct { get; set; } = Array.Empty<string>();

        public RuleSet Clone() => (RuleSet)MemberwiseClone();
    }

    public sealed class Provider
    {
        public string Name { get; set; } = "本地 SOCKS5";
        public string Source { get; set; } = "socks";
        public string Host { get; set; } = "127.0.0.1";
        public int Upstream { get; set; } = 1080;
        public string Catalog { get; set; }
        public string[] Labels { get; set; } = Array.Empty<string>();
        public string Default { get; set; }
        public string[] Choices() => Source == "socks" ? new[]{"SOCKS5"} : Labels;
        public string FileName { get; set; } = "";
        public string Secret { get; set; } = "";
        [ScriptIgnore]
        public string Link
        {
            get => Secret == "" ? "" : Encoding.UTF8.GetString(ProtectedData.Unprotect(
                Convert.FromBase64String(Secret), null, DataProtectionScope.CurrentUser));
            set => Secret = value == "" ? "" : Convert.ToBase64String(ProtectedData.Protect(
                Encoding.UTF8.GetBytes(value), null, DataProtectionScope.CurrentUser));
        }

        public object Config(int i) => new {
            name = Name, catalog = Catalog,
            select_node = Math.Max(1,Array.IndexOf(Labels, Default) + 1),
            subscription_env = Source == "url" && Catalog == null ? "SLYNE_SUBSCRIPTION_" + i : null,
            subscription_file = Source == "file" && Catalog == null ? FileName : null,
            manual = Source == "socks" ? new object[] {
                new { type = "socks5", server = Host, port = Upstream, udp = true }
            } : Array.Empty<object>()
        };
        public string Summary() => Source == "socks" ? $"SOCKS5    /    {Host}:{Upstream}" :
            (Source == "file" ? "本地订阅" : "HTTPS 订阅") + $"    ·    {Labels.Length} 个节点    ·    默认 {Default}";
    }

    public sealed class Profile
    {
#if SLYNE_STABLE
        public static readonly bool Stable = true;
#else
        public static readonly bool Stable = false;
#endif
        public static readonly string Channel = Stable ? "Slyne" : "Slyne.Dev";
        public static readonly string Root = Path.Combine(Environment.GetFolderPath(
            Environment.SpecialFolder.LocalApplicationData), Channel);
        public static readonly string Bin = Path.GetDirectoryName(typeof(Profile).Assembly.Location);
        public List<RuleSet> Sets { get; set; } = new List<RuleSet>();
        public List<Policy> Apps { get; set; } = new List<Policy>();
        public List<Provider> Providers { get; set; } = new List<Provider>();
        public string Core { get; set; } = Path.Combine(Bin, "engines", "mihomo.exe");
        public string Filter { get; set; } = Path.Combine(Bin, "engines", "ProxiFyre", "ProxiFyre.exe");
        public bool Local { get; set; }
        public int Port { get; set; } = Stable ? 17891 : 18891;

        public Profile Clone()
        {
            var result = (Profile)MemberwiseClone();
            result.Providers = Providers.ToList();
            result.Sets = Sets.Select(x => x.Clone()).ToList();
            result.Apps = Apps.Select(x => x.Clone()).ToList();
            return result;
        }

        public string EngineJson() => new JavaScriptSerializer {MaxJsonLength = 33554432}.Serialize(new
        {
            core = Core, proxifyre = Filter, port = Port, apps = Apps, rule_sets = Sets,
            providers = Providers.Select((x,i) => x.Config(i)).ToArray()
        });

        public static Profile Load(string file)
        {
            if (!File.Exists(file)) return new Profile();
            var profile = new JavaScriptSerializer {MaxJsonLength = 33554432}.Deserialize<Profile>(File.ReadAllText(file));
            if (profile?.Apps == null) throw new InvalidDataException();
            return profile;
        }

        public void Save(string file)
        {
            Directory.CreateDirectory(Path.GetDirectoryName(file));
            string tmp = file + "." + Guid.NewGuid().ToString("N");
            try
            {
                File.WriteAllText(tmp, new JavaScriptSerializer {MaxJsonLength = 33554432}.Serialize(this));
                if (File.Exists(file)) File.Replace(tmp, file, null);
                else File.Move(tmp, file);
            }
            finally { File.Delete(tmp); }
        }
    }

    public sealed class AppRow
    {
        public Policy Rule { get; }
        public string Path => Rule.path;
        public string Name {
            get {
                var name = System.IO.Path.GetFileNameWithoutExtension(Path);
                switch (name.ToLowerInvariant()) {
                    case "msedge": return "Microsoft Edge";
                    case "chrome": return "Google Chrome";
                    case "firefox": return "Firefox";
                    default: return name;
                }
            }
        }
        public bool Enabled => Rule.enabled;
        public string Mode => Rule.rule_set ?? "应用全局";
        public string Glyph => Rule.rule_set == null ? "\uE945" : "\uE8FD";
        public string[] NodeChoices { get; set; }
        public string Node => Rule.node ?? NodeChoices?.FirstOrDefault();
        public string[] ProviderChoices { get; set; }
        public string[] RuleChoices { get; set; }
        public Visibility EditVisible => Port == 0 ? Visibility.Visible : Visibility.Collapsed;
        public int Port { get; }
        public string Detail => (Rule.include_children ? "进程树  ·  " : "") + (Port == 0 ? "" : $"127.0.0.1:{Port}   ·   ") + Path;
        public string Provider => Rule.provider;
        public Visibility LaunchVisible => Port > 0 ? Visibility.Visible : Visibility.Collapsed;
        private ImageSource icon;
        public ImageSource Icon
        {
            get
            {
                if (icon != null) return icon;
                try
                {
                    using (var bmp = System.Drawing.Icon.ExtractAssociatedIcon(Path))
                    {
                        icon = Imaging.CreateBitmapSourceFromHIcon(bmp.Handle, Int32Rect.Empty,
                            BitmapSizeOptions.FromEmptyOptions());
                        icon.Freeze();
                    }
                }
                catch { /* Apps can disappear between selection and display. */ }
                return icon;
            }
        }

        public AppRow(Policy policy, int port = 0) { Rule = policy; Port = port; }
    }
}
