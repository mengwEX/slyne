"""Native GUI/CLI + one disposable loopback HTTPS provider. No system trust or personal accounts.

Positive uses an explicitly STANDALONE, non-release test companion built with only a temporary CA
and a hardcoded IPv4 loopback host gate. Release companion must reject the very same certificate.
These tests do not add any trust switch, CA, address or filesystem hook to release binaries.
"""
import argparse,http.server,ssl,threading,tempfile,queue,shutil,os,subprocess,json
from pathlib import Path
SECRET='gui_only_test_token';RAW='test_plan_header_private';G=1024**3

def link(a,b):
    try:os.link(a,b)
    except OSError:shutil.copy2(a,b)

def run(a):
    actions=queue.Queue(); hits=[]
    class Provider(http.server.BaseHTTPRequestHandler):
        def log_message(self,*_):pass
        def do_GET(self):
            assert self.path=='/feed?token='+SECRET
            hits.append(1); status,node,metadata=actions.get_nowait()
            body=json.dumps({'proxies':[{'type':'socks5','server':'127.0.0.1','port':30122,'name':node}]}).encode()
            self.send_response(status)
            if metadata:self.send_header('Subscription-Userinfo',metadata)
            self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body)
    with tempfile.TemporaryDirectory(prefix='slyne-safe-provider-') as tmp,http.server.ThreadingHTTPServer(('127.0.0.1',0),Provider) as srv:
        tls=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);tls.load_cert_chain(a.cert,a.key);srv.socket=tls.wrap_socket(srv.socket,server_side=True)
        t=threading.Thread(target=srv.serve_forever,daemon=True);t.start()
        root=Path(tmp);cfg=root/'relay.toml';cfg.write_text('core="/test-not-launched"\n')
        # Each scene gets a real adjacent companion and GUI, separate from the saved profile.
        accepted=root/'accept';release=root/'release'
        for dir,cli in [(accepted,a.test_cli),(release,a.release_cli)]:
            dir.mkdir();link(a.gui.resolve(),dir/'relay-rs-desktop');link(cli.resolve(),dir/'relay-rs')
        service=f'https://127.0.0.1:{srv.server_port}/feed?token={SECRET}'
        env={**os.environ,'LANGUAGE':'zh_CN','LANG':'C.UTF-8'};env.pop('RELAY_SUBSCRIPTION_URL',None)
        def sources():
            raw=subprocess.check_output([release/'relay-rs','--config',cfg,'desktop','sources'],env=env,text=True);assert SECRET not in raw and RAW not in raw
            d=json.loads(raw);assert d['source_capabilities']=={'https_import':True,'https_refresh':True,'address_stored':False};return d['sources']
        def show(dir,name,events,at):
            steps=root/(name+'.events.json');tree=root/(name+'.tree.json');snap=root/(name+'.png');steps.write_text(json.dumps(events))
            proc=subprocess.run([dir/'relay-rs-desktop','--config',cfg,'--ui-test-companion','--realtime','--script',steps,'--tree',tree,'--snap',snap,'--at',str(at),'--theme','dark','--scale','1.25','--prefer','reduce-motion'],capture_output=True,check=True,timeout=at+15,env=env)
            serialized=tree.read_text();assert all(v not in serialized+proc.stderr.decode(errors='replace') for v in (SECRET,RAW,service)), 'private address/metadata exposed in renderer or logs'
            if a.out:a.out.mkdir(parents=True,exist_ok=True);shutil.copy2(snap,a.out/('https-'+name+'.png'))
            return [e['text'] for e in json.loads(serialized)['elements'] if 'text' in e]
        tap=lambda t,k:{'t':t,'key':k};paste=lambda t,v:{'t':t,'type':'paste','text':v}
        add=[tap(.26,'nav-sources'),tap(.8,'source-label'),paste(1.0,'Studio'),tap(1.38,'source-address'),paste(1.65,service)]
        assert sources()==[]
        masked=show(accepted,'before-submit',add,2.4);assert len(hits)==0 and sources()==[],'a request happened before the actual submit'
        meta=lambda up,down,total:f'upload={up*G}; download={down*G}; total={total*G}; expire=2000000000; private={RAW}'
        actions.put((200,'Central',meta(1,2,10)))
        out=show(accepted,'added',add+[tap(2.45,'source-url-submit')],3.7)
        assert '代理源已更新，未保存订阅地址。' in out and '7.0 GiB / 10.0 GiB' in out,(len(hits),out)
        persisted=sources();assert len(hits)==1 and len(persisted)==1;first=persisted[0];sid=first['id'];store=root/'relay.toml.sources.json'
        assert first['label']=='Studio' and first['allowance']['remaining_bytes']==7*G and first['allowance']['expires_at_unix']==2000000000
        assert first['nodes'][0]['label']=='Central';assert SECRET not in store.read_text() and RAW not in store.read_text()
        edit=[tap(.22,'nav-sources'),tap(.68,'source-'+sid),tap(1.06,'source-update-address'),tap(1.46,'source-address'),paste(1.7,service),tap(2.43,'source-url-submit')]
        actions.put((200,'East',meta(2,4,10))); out=show(accepted,'updated',edit,3.7)
        current=sources()[0];assert '4.0 GiB / 10.0 GiB' in out and current['id']==sid and current['nodes'][0]['label']=='East' and len(hits)==2
        old=store.read_bytes(); actions.put((503,'DO-NOT-IMPORT',None));out=show(accepted,'server-failed',edit,3.7)
        assert '更新失败，原有代理源数据未被替换。' in out and store.read_bytes()==old and len(hits)==3
        failed=show(release,'untrusted-rejected',edit,3.7)
        assert '更新失败，原有代理源数据未被替换。' in failed and store.read_bytes()==old and len(hits)==3,'release unexpectedly accepted fixture CA'
        actions.put((200,'Another',None));out=show(accepted,'missing-quota',edit,3.7); last=sources()[0]
        assert '代理源已更新，未保存订阅地址。' in out and any(x=='未提供' for x in out) and '4.0 GiB / 10.0 GiB' not in out and len(hits)==4
        assert last['nodes'][0]['label']=='Another' and last['allowance']['remaining_bytes'] is None and last['allowance']['state']=='unknown'
        assert SECRET not in store.read_text() and RAW not in store.read_text() and SECRET not in cfg.read_text()
        srv.shutdown();t.join(3)
        print('PASS native HTTPS: no request before submit; add and refresh nodes + reported 7 → 4 GiB on one source; 503 and release/untrusted certificate keep prior data; missing report stays unknown; 4 actual HTTPS GETs. No raw address or provider metadata in output, AX, profile or permanent source database.')
if __name__=='__main__':
    p=argparse.ArgumentParser()
    for x in ['gui','test-cli','release-cli','cert','key','out']:p.add_argument('--'+x,type=Path,required=x!='out')
    run(p.parse_args())
