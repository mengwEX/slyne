"""Validate per-source plan import, unknown states and exact GUI -> adjacent CLI persistence.
Usage: python3 tests/desktop_allowance.py --gui <preview> --cli <allowance-enabled CLI> [--out <directory>]
All files, nodes and metadata are local synthetic data; this test does not contact providers.
"""
import argparse,json,os,shutil,subprocess,tempfile
from pathlib import Path

def local_link(path,link):
    try:os.link(path,link)
    except OSError:shutil.copy2(path,link)

def run(a):
    with tempfile.TemporaryDirectory(prefix="slyne-plan-replay-") as tmp:
        root=Path(tmp);cli,app,config=root/"relay-rs",root/"relay-rs-desktop",root/"relay.toml"
        local_link(a.cli.resolve(),cli);local_link(a.gui.resolve(),app)
        config.write_text('core="/never-started-test-engine"\n')
        def cli_call(action,body=None):
            result=subprocess.run([cli,"--config",config,"desktop",action],input=json.dumps(body) if body else None,
                stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,timeout=5,check=True)
            assert not result.stderr and "RAW_SENTINEL" not in result.stdout
            out=json.loads(result.stdout);assert out["ok"];return out
        def source(name,port):
            f=root/(name+".json");f.write_text(json.dumps({"proxies":[{"name":"Central","type":"socks5","server":"127.0.0.1","port":port,"udp":False}]}))
            cli_call("source-import",{"source_id":name.lower(),"label":name,"source":str(f)})
        source("Studio",30100);source("Home",30200)
        meta=root/"provider.txt";meta.write_text("Subscription-Userinfo: total=10737418240; upload=1073741824; download=2147483648; expire=2000000000; secret=RAW_SENTINEL")
        def replay(label,events,at):
            data=root/(label+".json");tree=root/(label+".tree.json");png=root/(label+".png")
            data.write_text(json.dumps(events))
            subprocess.run([app,"--config",config,"--ui-test-companion","--realtime","--script",data,"--tree",tree,
                            "--snap",png,"--at",str(at),"--scale","1.25"],check=True,timeout=20,stdout=subprocess.DEVNULL,
                            env={**os.environ,"LANGUAGE":"zh_CN","LANG":"C.UTF-8"})
            raw=tree.read_text();assert "RAW_SENTINEL" not in raw and str(root) not in raw
            value=json.loads(raw)
            if a.out:
                a.out.mkdir(parents=True,exist_ok=True);shutil.copy2(png,a.out/(label+".png"))
            return [e["text"] for e in value["elements"] if "text" in e]
        tap=lambda t,key:{"t":t,"key":key}
        click=[tap(.25,"nav-sources"),tap(.80,"source-studio"),tap(1.10,"plan-details")]
        before=replay("plan-missing",click,1.6)
        assert "未提供" in before and "7.0 GiB" not in before,before
        load=click+[tap(1.45,"import-plan"),{"t":1.8,"type":"file-dialog","path":str(meta)}]
        observed=replay("plan-reported",load,2.6)
        assert {"剩余流量","7.0 GiB","10.0 GiB","2033-05-18 03:33 UTC","套餐信息已导入。","剩余流量由服务方报告的套餐总量减去已用量计算。"} <= set(observed),observed
        separately=replay("plan-other", [tap(.25,"nav-sources"),tap(.7,"source-home"),tap(1.1,"plan-details")],1.6)
        assert "未提供" in separately and "7.0 GiB" not in separately,separately
        restored=replay("plan-reopened",click,1.6)
        assert "7.0 GiB" in restored and "2033-05-18 03:33 UTC" in restored
        sources={s["id"]:s for s in cli_call("sources")["sources"]}
        assert sources["studio"]["allowance"]["remaining_bytes"]==7*1024**3
        assert sources["home"]["allowance"]["remaining_bytes"] is None
        assert "RAW_SENTINEL" not in (root/"relay.toml.sources.json").read_text()
        print("PASS desktop plan: independently imported provider metadata, two distinct sources, persisted 7/10 GiB and expiry, absent vs 0, localized labels, private raw metadata omitted")
if __name__=="__main__":
    ap=argparse.ArgumentParser()
    for key in ["gui","cli","out"]:ap.add_argument("--"+key,type=Path,required=key!="out")
    run(ap.parse_args())
