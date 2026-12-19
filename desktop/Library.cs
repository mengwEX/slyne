using System;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Slyne
{
    public partial class MainWindow
    {
        private string original;
        private int requestId;
        private Provider imported;
        private string SelectedNode => ActiveNode.SelectedItem as string == "SOCKS5" &&
            profile.Providers.First(x => x.Name == (string)ActiveProvider.SelectedItem).Source == "socks"
            ? null : (string)ActiveNode.SelectedItem;

        private void SelectProvider(object s, SelectionChangedEventArgs e)
        {
            var item = profile.Providers.FirstOrDefault(x => x.Name == (string)ActiveProvider.SelectedItem);
            if (item == null) return;
            ActiveNode.ItemsSource = item.Choices();
            ActiveNode.SelectedItem = item.Default ?? item.Choices().FirstOrDefault();
        }
        private string Choice => ActivePolicy.SelectedIndex <= 0 ? null : (string)ActivePolicy.SelectedItem;
        private bool IsProvider => Node.IsChecked == true;

        private void PopulateChoices(string rule, string exit)
        {
            ChooseSet.Visibility = Visibility.Visible;
            SourcePage.Visibility = SetEditor.Visibility = Visibility.Collapsed;
            ActiveProvider.ItemsSource = profile.Providers.Select(x => x.Name).ToList();
            ActiveProvider.SelectedItem = exit ?? profile.Providers.First().Name;
            ActivePolicy.ItemsSource = new[] { "应用全局" }.Concat(profile.Sets.Select(x => x.name)).ToList();
            ActivePolicy.SelectedItem = rule ?? "应用全局";
        }

        private static string Summary(RuleSet set) => $"{set.proxy.Length} 个代理域名    /    {set.direct.Length} 个直连域名    /    其余" +
            (set.fallback == "direct" ? "直连" : "走代理");

        private void PolicyChanged(object s, SelectionChangedEventArgs e)
        {
            if (PolicyNote == null) return;
            PolicyNote.Text = Choice == null ? "所有接入的连接都走所选节点。" :
                Summary(profile.Sets.Single(x => x.name == Choice));
        }

        private string[] References(string name) => profile.Apps
            .Where(a => name != null && (IsProvider ? a.provider : a.rule_set) == name)
            .Select(a => Path.GetFileNameWithoutExtension(a.path)).ToArray();

        private void RefreshSets()
        {
            bool exits = IsProvider;
            NoSetsTitle.Text = exits ? "添加一个代理商" : "创建一套可复用的域名规则";
            NoSetsDesc.Text = exits ? "支持 SOCKS5 地址、本地文件和订阅链接。" : "给多个浏览器分配相同的规则集，之后只需更新一次。";
            NoSetsAdd.Content = exits ? "添加代理商" : "新建规则集";
            var list = exits
                ? profile.Providers.Select(x => new { Name = x.Name, Summary = x.Summary() })
                : profile.Sets.Select(x => new { Name = x.name, Summary = Summary(x) });
            SetList.ItemsSource = list.Select(x => new {
                x.Name, x.Summary, Used = References(x.Name).Length + " 个应用"
            }).ToList();
            NoSets.Visibility = ShowIf(SetList.Items.Count == 0);
        }

        private void NewSet(object s, RoutedEventArgs e) => OpenLibrary(null);
        private void EditSet(object s, RoutedEventArgs e)
        {
            int i = SetList.Items.IndexOf(((Button)s).DataContext);
            OpenLibrary(IsProvider ? profile.Providers[i].Name : profile.Sets[i].name);
        }

        private void OpenLibrary(string name)
        {
            original = name;
            PanelTitle.Text = (name == null ? "新建" : "编辑") + (IsProvider ? "代理商" : "规则集");
            PanelError.Text = "";
            Overlay.Visibility = Visibility.Visible;
            ChooseSet.Visibility = Picker.Visibility = Editor.Visibility = Visibility.Collapsed;
            SourcePage.Visibility = ShowIf(IsProvider);
            SetEditor.Visibility = ShowIf(!IsProvider);
            var users = References(name);
            string impact = users.Length == 0 ? "尚未分配给应用" : "应用于 " + string.Join("、", users);
            if (IsProvider) {
                var item = profile.Providers.FirstOrDefault(x => x.Name == name) ?? new Provider { Name = "", Source = "url" };
                ProviderImpact.Text = impact;
                ProviderName.Text = item.Name;
                HostName.Text = item.Host;
                ServerPort.Text = item.Upstream.ToString();
                imported = item;
                Subscription.Text = item.FileName;
                NodeInfo.Text = "";
                Link.Clear();
                try { Link.Password = item.Link; }
                catch (System.Security.Cryptography.CryptographicException) {
                    PanelError.Text = "无法在此账户解密链接，请重新输入。";
                }
                (item.Source == "file" ? FileSource : item.Source == "url" ? LinkSource : Socks).IsChecked = true;
                DeleteProvider.Visibility = ShowIf(name != null);
                requestId++;
                ReadNodes.IsEnabled = SaveSource.IsEnabled = true;
                DisplayNodes(item, 0);
                if (name == null) Link.Focus(); else ProviderName.Focus();
            } else {
                var set = profile.Sets.FirstOrDefault(x => x.name == name) ?? new RuleSet();
                Impact.Text = impact;
                SetName.Text = set.name ?? "";
                (set.fallback == "proxy" ? FallbackProxy : FallbackDirect).IsChecked = true;
                Via.Text = string.Join(Environment.NewLine, set.proxy);
                Bypass.Text = string.Join(Environment.NewLine, set.direct);
                DeleteSet.Visibility = ShowIf(name != null);
                SetName.Focus();
            }
        }

        private void CheckName(string name)
        {
            var names = IsProvider ? profile.Providers.Select(x => x.Name) : profile.Sets.Select(x => x.name);
            if (name.Length == 0 || name.Any(char.IsControl) || name == "应用全局" ||
                names.Any(n => n != original && n.Equals(name, StringComparison.OrdinalIgnoreCase)))
                throw new FormatException("请填写有效且不重复的名称。");
        }

        private void SaveSet(object s, RoutedEventArgs e)
        {
            try {
                var next = profile.Clone();
                var set = new RuleSet {
                    name = SetName.Text.Trim(), fallback = FallbackDirect.IsChecked == true ? "direct" : "proxy",
                    proxy = Domains(Via.Text), direct = Domains(Bypass.Text)
                };
                CheckName(set.name);
                if (set.proxy.Intersect(set.direct).Any()) throw new FormatException("同一个域名不能同时走代理和直连。");
                if (original == null) next.Sets.Add(set);
                else {
                    next.Sets[next.Sets.FindIndex(x => x.name == original)] = set;
                    foreach (var a in next.Apps.Where(a => a.rule_set == original)) a.rule_set = set.name;
                }
                Commit(next);
                Cancel(null, null);
            }
            catch (Exception ex) { PanelError.Text = ex.Message; }
        }

        private void SelectSource(object s, RoutedEventArgs e)
        {
            SocksFields.Visibility = ShowIf(s == Socks);
            FileFields.Visibility = ShowIf(s == FileSource);
            LinkFields.Visibility = ShowIf(s == LinkSource);
            IndexFields.Visibility = ShowIf(s != Socks);
            NodeInfo.Text = "";
        }

        private Provider ReadProvider()
        {
            var item = new Provider {Name = ProviderName.Text.Trim()};
            if (Socks.IsChecked == true) {
                item.Host = HostName.Text.Trim();
                if (Uri.CheckHostName(item.Host) == UriHostNameType.Unknown)
                    throw new FormatException("请填写主机名或 IP 地址。");
                item.Upstream = ParseNumber(ServerPort.Text, 1, 65535);
            } else {

                if (FileSource.IsChecked == true) {
                    item.Source = "file";
                    item.FileName = Subscription.Text.Trim();
                    if (item.FileName.Length == 0) throw new FormatException("请选择本地订阅文件。");
                    if (item.Name == "") item.Name = Path.GetFileNameWithoutExtension(item.FileName);
                } else {
                    item.Source = "url";
                    if (!Uri.TryCreate(Link.Password.Trim(), UriKind.Absolute, out var uri) ||
                        uri.Scheme != "https" || uri.UserInfo != "") throw new FormatException("需要有效的 HTTPS 订阅地址。");
                    item.Link = Link.Password.Trim();
                    if (item.Name == "") item.Name = uri.IdnHost;
                }
            }
            return item;
        }

        private void DisplayNodes(Provider item, int skipped)
        {
            DefaultNode.ItemsSource = item.Labels;
            DefaultNode.SelectedItem = item.Default ?? item.Labels.FirstOrDefault();
            NodeInfo.Text = item.Labels.Length == 0 ? "等待导入" : item.Labels.Length + " 个节点" +
                (skipped > 0 ? $"，跳过 {skipped} 个未支持或字段不完整的节点" : "");
        }

        private void Paste(object sender, RoutedEventArgs e)
        {
            try {
                if (!Clipboard.ContainsText()) throw new FormatException("剪贴板中没有订阅链接。");
                Link.Password = Clipboard.GetText().Trim();
                CountNodes(null,null);
            }
            catch (Exception ex) { PanelError.Text = ex.Message; }
        }

        private async System.Threading.Tasks.Task<bool> Import(Provider item)
        {
            int id = ++requestId;
            ReadNodes.IsEnabled = SaveSource.IsEnabled = false;
            PanelError.Text = "";
            NodeInfo.Text = "正在导入订阅…";
            try {
                var temp = new Profile();
                temp.Providers.Add(item);
                using (var check = new Engine(temp, true)) {
                    var report = await check.Ready();
                    if (id != requestId) return false;
                    item.Catalog = report.catalog;
                    item.Labels = report.labels;
                    item.Default = report.labels.Contains(imported?.Default) ? imported.Default : report.labels.First();
                    imported = item;
                    if (ProviderName.Text.Trim() == "") ProviderName.Text = item.Name;
                    DisplayNodes(item, report.skipped);
                    return true;
                }
            }
            catch (Exception ex) {
                if (id == requestId) {
                    NodeInfo.Text = "导入失败，未更改已保存的节点";
                    PanelError.Text = ex.Message;
                }
                return false;
            }
            finally {
                if (id == requestId) ReadNodes.IsEnabled = SaveSource.IsEnabled = true;
            }
        }

        private async void CountNodes(object s, RoutedEventArgs e)
        {
            try { await Import(ReadProvider()); }
            catch (Exception ex) { PanelError.Text = ex.Message; }
        }

        private async void SaveProvider(object s, RoutedEventArgs e)
        {
            try {
                var item = ReadProvider();
                if (item.Source == "socks" && item.Name == "") item.Name = item.Host + ":" + item.Upstream;
                CheckName(item.Name);
                if (item.Source != "socks") {
                    if (imported?.Catalog == null || imported.Source != item.Source ||
                        imported.FileName != item.FileName || imported.Link != item.Link) {
                        if (!await Import(item)) return;
                    }
                    item.Catalog = imported.Catalog;
                    item.Labels = imported.Labels;
                    item.Default = (string)DefaultNode.SelectedItem ?? item.Labels.First();
                }
                var next = profile.Clone();
                if (original == null) next.Providers.Add(item);
                else {
                    next.Providers[next.Providers.FindIndex(x => x.Name == original)] = item;
                    foreach (var a in next.Apps.Where(a => a.provider == original)) {
                        if (a.node != null && !item.Labels.Contains(a.node))
                            throw new FormatException($"更新后将缺少 {a.node}，请先为 {Path.GetFileName(a.path)} 更换节点。");
                        a.provider = item.Name;
                        a.node = a.node ?? item.Default;
                    }
                }
                Commit(next);
                Cancel(null, null);
            }
            catch (Exception ex) { PanelError.Text = ex.Message; }
        }

        private void RemoveSet(object s, RoutedEventArgs e)
        {
            if (References(original).Length > 0) {
                PanelError.Text = "仍有应用使用此项，请先在应用列表中更换策略或代理商。";
                return;
            }
            try {
                var next = profile.Clone();
                if (IsProvider) next.Providers.RemoveAll(x => x.Name == original);
                else next.Sets.RemoveAll(x => x.name == original);
                Commit(next);
                Cancel(null, null);
            }
            catch (Exception ex) { PanelError.Text = ex.Message; }
        }
    }
}
