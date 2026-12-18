"""Exercise the actual Rune preview window, companion CLI and owned localhost engine.

Usage: python3 tests/desktop_observed.py --gui <preview> --cli <diagnostics CLI>
       --engine <verified Mihomo> --fixture tests/diagnostic_scope.py --out <scratch>
No system proxy, TAP, TUN, external DNS, real URLs, or personal profile. Writes only
redacted screenshots when --out is given. All transient profiles are removed on exit.
"""
import argparse, contextlib, importlib.util, json, os, re, shutil, signal, socket
import subprocess, tempfile, threading, time
from pathlib import Path

def load_fixture(p):
    spec = importlib.util.spec_from_file_location("observed_fixture", p)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod

def attach(src, dst):
    try: os.link(src, dst)
    except OSError: shutil.copy2(src, dst)

def render(gui, cfg, directory, events, name, seconds, out):
    script,tree,snap = (directory/(name+ext) for ext in [".script.json",".tree.json",".png"])
    script.write_text(json.dumps(events))
    subprocess.run([gui, "--config", cfg, "--ui-test-companion", "--realtime", "--script", script,
        "--tree",tree,"--snap",snap,"--at",str(seconds),"--scale","1.25"],check=True,timeout=seconds+15,
        env={**os.environ,"LANGUAGE":"en_US","LANG":"C.UTF-8"},stdout=subprocess.DEVNULL)
    data=json.loads(tree.read_text())
    text=[e.get("text") for e in data["elements"] if e.get("text") is not None]
    for hidden in ("telemetry-proxy.test","127.0.0.1",str(directory),"BEGIN CERTIFICATE","bearer"):
        assert all(hidden not in t for t in text), "unexpected unredacted fixture value"
    if out:
        out.mkdir(parents=True,exist_ok=True)
        shutil.copy2(snap,out/(name+".png"))
    return text

def run(a):
    fx=load_fixture(a.fixture)
    with tempfile.TemporaryDirectory(prefix="relay-owned-desktop-") as tmp, contextlib.ExitStack() as stack:
        root=Path(tmp)
        gui,cli,cfg=root/"relay-rs-desktop",root/"relay-rs",root/"relay.toml"
        attach(a.gui.resolve(),gui);attach(a.cli.resolve(),cli)
        direct_port=fx.serve(stack,fx.Echo)
        node=fx.serve(stack,fx.Socks)
        with socket.socket() as ls:
            ls.bind((fx.LOOP,0));port=ls.getsockname()[1]
        cfg.write_text(f'port={port}\ncore={json.dumps(str(a.engine.resolve()))}\nproxy_domains=["telemetry-proxy.test"]\n[[manual]]\nname="synthetic"\ntype="socks5"\nserver="127.0.0.1"\nport={node}\nudp=false\n')
        tap=lambda t,key: {"t":t,"key":key}
        show=lambda events,name,t:render(gui,cfg,root,events,name,t,a.out)
        activity=[tap(.15,"nav-activity")]
        disabled=show(activity,"activity-not-enabled",1.2)
        assert "Engine diagnostics are not enabled." in disabled,disabled
        env={**os.environ};env.pop("RELAY_SUBSCRIPTION_URL",None)
        with (root/"engine.log").open("w") as log:
            proc=subprocess.Popen([cli,"--config",cfg,"run","--diagnostics"],env=env,stdout=log,stderr=log)
        try:
            end=time.monotonic()+10
            descriptor=root/"relay.toml.observations.json"
            while not descriptor.is_file() and time.monotonic()<end and proc.poll() is None:time.sleep(.05)
            assert proc.poll() is None and descriptor.is_file(),"local engine did not start"
            with fx.tunnel(port,f"{fx.LOOP}:{direct_port}","direct") as direct,fx.tunnel(port,"telemetry-proxy.test:8080","upstream") as upstream:
                stop=threading.Event()
                def generate():
                    while not stop.wait(.05):
                        for conn,f in [direct,upstream]:
                            conn.sendall(fx.MESSAGE)
                            assert fx.exact(f,len(fx.MESSAGE))==fx.MESSAGE
                ten=threading.Thread(target=generate,daemon=True);ten.start()
                try:
                    overview=show(activity,"local-traffic-history",a.history_seconds)
                    rates=[x for x in overview if re.fullmatch(r"[0-9.]+ (?:[KMGT]i)?B/s",x)]
                    assert len(rates)==2 and all(float(r.split()[0])>0 for r in rates),overview
                    assert {"Local listener observed","Now","−60 s"}<=set(overview),overview
                    connections=show(activity,"activity-observed",2.4)
                    assert {"Direct","IP range","Proxy","Domain suffix","Local Slyne listener only"} <= set(connections),connections
                    values=[x for x in connections if re.fullmatch(r"[0-9.]+ (?:[KMGT]i)?B",x)]
                    assert len(values)>=4 and all(float(r.split()[0])>0 for r in values),connections
                finally: stop.set();ten.join(timeout=4)
            stop=threading.Event()
            def short_connections():
                while not stop.wait(.24):
                    with fx.tunnel(port,f"{fx.LOOP}:{direct_port}","direct"): pass
            thread=threading.Thread(target=short_connections,daemon=True);thread.start()
            try:
                logs=show(activity+[tap(.35,"activity-logs")],"activity-redacted-logs",8.5)
                assert "TCP route observed" in logs and "Engine samples" in logs,logs
            finally: stop.set();thread.join(timeout=4)
        finally:
            if proc.poll() is None:
                proc.send_signal(signal.SIGINT)
                try:proc.wait(8)
                except subprocess.TimeoutExpired:proc.kill();proc.wait()
        ended=show(activity,"activity-stopped",1.3)
        assert "The local Slyne listener has stopped." in ended and "Domain suffix" not in ended,ended
        print("PASS: GUI -> installed-layout companion -> owned Mihomo: rate",rates,"route bytes",values,"redacted TCP event and stopped/not-enabled contrast")
if __name__=="__main__":
    p=argparse.ArgumentParser()
    for flag in ["gui","cli","engine","fixture","out"]:p.add_argument("--"+flag,type=Path,required=flag!="out")
    p.add_argument("--history-seconds", type=float, default=7., help="Use 65 to fill the complete one-minute observation window.")
    args=p.parse_args();assert 7<=args.history_seconds<=120
    run(args)
