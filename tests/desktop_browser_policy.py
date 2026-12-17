"""Native GUI save/trace -> real browser with that explicit PAC -> observed route, all loopback.
No user profile, OS proxy, remote subscription or site is ever touched. `--fixture` supplies the
matching backend test's controlled HTTP/SOCKS servers and a fresh Chromium launcher.
"""
import argparse,contextlib,http.server,importlib.util,json,os,shutil,signal,subprocess,tempfile
from pathlib import Path

def load(path):
    spec=importlib.util.spec_from_file_location('browser_fixture',path);m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m);return m

def local_link(src,dst):
    try:os.link(src,dst)
    except OSError:shutil.copy2(src,dst)

def test(a):
    fx=load(a.fixture); env={**os.environ,'LANGUAGE':'en_US','LANG':'C.UTF-8'};env.pop('RELAY_SUBSCRIPTION_URL',None)
    with tempfile.TemporaryDirectory(prefix='slyne-gui-browser-') as td,contextlib.ExitStack() as cleanup:
        root=Path(td); app=root/'relay-rs-desktop';cli=root/'relay-rs';cfg=root/'relay.toml';local_link(a.gui.resolve(),app);local_link(a.cli.resolve(),cli)
        origin=cleanup.enter_context(http.server.ThreadingHTTPServer((fx.LOOP,0),fx.Origin));fx.ORIGIN_PORT=fx.serve(origin);cleanup.callback(origin.shutdown)
        upstream=cleanup.enter_context(fx.ThreadedTCP((fx.LOOP,0),fx.SocksFixture));socks=fx.serve(upstream);cleanup.callback(upstream.shutdown)
        port=fx.free_port();cfg.write_text(f'# preserve-other-config\nport={port}\ncore={json.dumps(str(a.engine.resolve()))}\n[[manual]]\nname="explicit fixture"\ntype="socks5"\nserver="127.0.0.1"\nport={socks}\nudp=false\n')
        def call(op,body=None):
            r=subprocess.run([cli,'--config',cfg,'desktop',op],input=json.dumps(body) if body else None,text=True,capture_output=True,env=env,timeout=6)
            parsed=json.loads(r.stdout); assert parsed['ok'] and not r.stderr, (op,parsed);return parsed
        tap=lambda t,key:{'t':t,'key':key};type_=lambda t,v:{'t':t,'type':'type','text':v}
        page=[tap(.22,'nav-rules'),tap(.65,'rules-domains')]
        def show(tag,actions,at):
            f=root/(tag+'.steps');tree=root/(tag+'.json');shot=root/(tag+'.png');f.write_text(json.dumps(actions))
            subprocess.run([app,'--config',cfg,'--ui-test-companion','--realtime','--script',f,'--tree',tree,'--snap',shot,'--at',str(at),'--scale','1','--theme','light','--prefer','reduce-motion'],check=True,timeout=at+20,stdout=subprocess.DEVNULL,env=env)
            data=json.loads(tree.read_text()); labels=[e.get('text') for e in data['elements'] if e.get('text') is not None];assert all(str(root) not in t for t in labels)
            if a.out:a.out.mkdir(exist_ok=True,parents=True);shutil.copy2(shot,a.out/('browser-'+tag+'.png'))
            return labels
        assert call('browser-profiles')['profiles']==[]
        saved=show('saved',page+[tap(1.00,'browser-id'),type_(1.22,'dev'),tap(1.60,'browser-add-rule'),tap(1.90,'browser-domain'),type_(2.12,'proxy-only.test'),tap(3.37,'browser-rule-done'),tap(3.82,'browser-save')],4.8)
        assert 'Browser rules saved. Not applied to running browsers.' in saved,saved
        record=call('browser-profiles');assert record['applied_live'] is False and record['profiles'][0]['rules']==[{'kind':'exact','domain':'proxy-only.test','route':'proxy'}],record
        assert '# preserve-other-config' in cfg.read_text();assert 'All other domains' in saved
        trace=show('trace',page+[tap(1.15,'browser-host'),type_(1.36,'proxy-only.test'),tap(2.55,'browser-trace')],3.2)
        assert {'Preview, not live','proxy-only.test','Exact','Proxy'}<=set(trace),trace
        direct=show('unmatched',page+[tap(1.15,'browser-host'),type_(1.36,'direct-only.test'),tap(2.55,'browser-trace')],3.2)
        assert {'Preview, not live','direct-only.test','Default','Direct'}<=set(direct),direct
        # Different host names resolve to the same IP. Only the browser using this PAC is in scope.
        fx.PAC=subprocess.check_output([cli,'--config',cfg,'browser','pac','dev'],env=env)
        logs=cleanup.enter_context((root/'local.log').open('w+'))
        proc=subprocess.Popen([cli,'--config',cfg,'run','--browser-profile','dev'],stdout=logs,stderr=logs,env=env)
        def stop():
            if proc.poll() is None:
                proc.send_signal(signal.SIGINT)
                try:proc.wait(8)
                except subprocess.TimeoutExpired:proc.kill();proc.wait()
        cleanup.callback(stop);fx.wait_port(port,proc)
        with fx.browser(f'http://{fx.LOOP}:{fx.ORIGIN_PORT}/relay.pac',fx.ORIGIN_PORT,a.chromium) as go:
            for host,label,wanted,other in [('proxy-only.test','FIXTURE_PROXY',fx.proxied,fx.direct),('direct-only.test','ORIGIN_DIRECT',fx.direct,fx.proxied)]:
                path='/actual-slyne-flow';assert label in go(host,path);assert (host,path) in fx.outcomes(wanted);assert (host,path) not in fx.outcomes(other)
        stop();logs.seek(0); assert 'proxy-only.test' not in logs.read() # default terminal does not emit raw destination metadata
        # Deleting requires a separate affirmative action; toggling a confirmation alone is non-mutating.
        show('not-deleted',page+[tap(1.05,'browser-tools'),tap(1.45,'browser-delete')],1.9);assert len(call('browser-profiles')['profiles'])==1
        removed=show('deleted',page+[tap(1.05,'browser-tools'),tap(1.45,'browser-delete'),tap(1.85,'browser-confirm-delete')],2.6)
        assert 'Browser profile removed.' in removed and call('browser-profiles')['profiles']==[]
        print('PASS: actual desktop creates exact browser rule, durable revision; separate typed previews show matching proxy and default direct; requests from a disposable Chromium confirm same-IP proxy/direct isolation; explicit removal only')
if __name__=='__main__':
    p=argparse.ArgumentParser()
    for a in ['gui','cli','engine','fixture','chromium','out']:p.add_argument('--'+a,type=Path,required=a!='out')
    test(p.parse_args())
