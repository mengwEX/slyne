"""Exercise the actual Windows companion and an actual MSI. Loopback-only; no trust-store or install operation.
Usage: python tests/windows_https_update.py COMPANION.exe NEWER.msi [--work SCRATCH]
The companion's compiled-in Preview version must be lower than the real MSI's numeric version.
Requires OpenSSL 3 on PATH; one-time TLS/manifest keys are removed on return.
"""
import argparse
import contextlib
import hashlib
import http.server
import json
import os
from pathlib import Path
import re
import shutil
import ssl
import subprocess
import tempfile
import threading


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("installer", type=Path)
    parser.add_argument("--work", type=Path, default=None)
    parser.add_argument("--same-version-cli", type=Path, default=None, help="optional companion from the candidate MSI (rejects installer of its own version)")
    parser.add_argument("--gui", type=Path, default=None, help="optional matching native GUI built with the preview replay feature")
    args = parser.parse_args()
    assert os.name == "nt"
    exe, msi = args.cli.resolve(strict=True), args.installer.resolve(strict=True)
    filename = msi.name
    ver = re.fullmatch(r"relay-rs-(\d+\.\d+\.\d+)-windows-x64-desktop-preview\.msi", filename).group(1)
    def sha(path):
        with open(path,"rb") as f: return hashlib.file_digest(f,"sha256").hexdigest()
    size = msi.stat().st_size
    digest = sha(msi)
    assert 0 < size <= 128*1024*1024
    opened = []
    redirect_hits = []
    state = {"status": "normal","meta_status":"normal"}
    openssl = shutil.which("openssl")
    assert openssl, "OpenSSL 3 required"
    def cmd(a,cwd):
        run=subprocess.run(a,cwd=cwd,stdout=subprocess.PIPE,stderr=subprocess.PIPE,
                           timeout=120,creationflags=subprocess.CREATE_NO_WINDOW)
        if run.returncode: raise RuntimeError("local fixture construction failed: " + run.stderr.decode(errors="replace")[-450:])
        return run.stdout
    report={}
    with tempfile.TemporaryDirectory(dir=args.work,prefix="https-msi-") as temp, contextlib.ExitStack() as cleanup:
        root=Path(temp)
        priv=root/"keys"; priv.mkdir()
        def opens(*a):return cmd([openssl,*a],priv)
        (priv/"root.cnf").write_text("[req]\ndistinguished_name=dn\n[dn]\n[v3]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign\n")
        (priv/"leaf.cnf").write_text("[req]\ndistinguished_name=dn\n[dn]\n[v3]\nbasicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1\n")
        opens("req","-x509","-newkey","rsa:2048","-nodes","-days","1","-keyout","ca.key","-out","ca.pem","-subj","/CN=Slyne disposable test CA","-config","root.cnf","-extensions","v3")
        opens("req","-new","-newkey","rsa:2048","-nodes","-keyout","leaf.key","-out","leaf.csr","-subj","/CN=Slyne loopback test","-config","leaf.cnf")
        opens("x509","-req","-in","leaf.csr","-CA","ca.pem","-CAkey","ca.key","-set_serial","1","-days","1","-extfile","leaf.cnf","-extensions","v3","-out","leaf.pem")
        opens("genpkey","-algorithm","ED25519","-out","manifest.key")
        pub=opens("pkey","-in","manifest.key","-pubout","-outform","DER")
        assert len(pub)==44 and pub[:-32].hex()=="302a300506032b6570032100"
        public=pub[-32:].hex()
        base={"schema":1,"channel":"preview","target":"windows-x64-msi","upgrade_code":"c68b50af-07d5-4cc9-938f-372def61e483","version":ver,
              "installer_name":filename,"installer_size":size,"installer_sha256":digest}
        def signed(doc):
            b=json.dumps(doc,ensure_ascii=False,sort_keys=True,separators=(",",":"))
            (priv/"doc.bin").write_bytes(b.encode())
            sig=opens("pkeyutl","-sign","-rawin","-inkey","manifest.key","-in","doc.bin")
            return json.dumps({"document":b,"signature":sig.hex()},sort_keys=True,separators=(",",":")).encode()
        good=signed(base)
        state["doc"]=good
        class Quiet(http.server.BaseHTTPRequestHandler):
            def log_message(self,*args): pass
        class Trap(Quiet):
            def do_GET(self):
                redirect_hits.append(self.path)
                self.send_error(404)
        class Handler(Quiet):
            def do_GET(self):
                opened.append(self.path)
                if self.path=="/preview/feed.json":
                    if state["meta_status"]=="redirect":
                        self.send_response(302); self.send_header("Location",trap_https+"/unexpected"); self.end_headers()
                        return
                    f=state["doc"]
                    self.send_response(200); self.send_header("Content-Length",str(len(f))); self.end_headers(); self.wfile.write(f)
                    return
                if self.path!="/preview/"+state.get("filename",filename):
                    self.send_error(404); return
                action=state["status"]
                if action in ("cross","http","same"):
                    location={"cross":trap_https+"/other","http":"http://127.0.0.1:"+str(plain.server_port)+"/other","same":"/other"}[action]
                    self.send_response(302);self.send_header("Location",location);self.end_headers();return
                if action=="partial":
                    self.send_response(206);self.send_header("Content-Range",f"bytes 0-7/{size}");self.end_headers();return
                if action=="long-header":
                    self.send_response(200);self.send_header("Content-Length",str(size+1));self.end_headers();return
                if action=="cut":
                    self.send_response(200);self.end_headers();self.wfile.write(b"short");return
                self.send_response(200)
                if action!="extra":self.send_header("Content-Length",str(size))
                self.end_headers()
                try:
                    with msi.open("rb") as f:
                        if action=="bad-bytes":
                            initial=f.read(1);self.wfile.write(bytes([initial[0]^1]))
                        shutil.copyfileobj(f,self.wfile,65536)
                    if action=="extra": self.wfile.write(b"!")
                except (OSError,ssl.SSLError):pass
        def server(cls,secure):
            srv=http.server.ThreadingHTTPServer(("127.0.0.1",0),cls);srv.daemon_threads=True
            if secure:
                ctx=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);ctx.load_cert_chain(priv/"leaf.pem",priv/"leaf.key")
                srv.socket=ctx.wrap_socket(srv.socket,server_side=True)
            t=threading.Thread(target=srv.serve_forever,daemon=True);t.start()
            def stop(): srv.shutdown();srv.server_close();t.join(2)
            cleanup.callback(stop)
            return srv
        plain=server(Trap,False);other=server(Trap,True);trap_https=f"https://127.0.0.1:{other.server_port}"
        srv=server(Handler,True);url=f"https://127.0.0.1:{srv.server_port}/preview/feed.json"
        def settings(name,url_arg=url,key=public,ca=True):
            d=root/name;d.mkdir(exist_ok=True)
            cfg=d/"relay.toml"
            original='port = 20901\n'
            cfg.write_text(original,encoding="ascii")
            text="manifest = "+json.dumps(url_arg)+"\npublisher_public_key = "+json.dumps(key)+"\n"
            if ca:text+="tls_ca_pem = "+json.dumps((priv/"ca.pem").read_text())+"\n"
            (d/"update.toml").write_text(text,encoding="ascii")
            return cfg
        def call(cfg,verb,body=None,ok=True,cli=None):
            proc=subprocess.run([str(cli or exe),"--config",str(cfg),"desktop",verb],
                input=json.dumps(body).encode() if body is not None else b"",
                stdout=subprocess.PIPE,stderr=subprocess.PIPE,cwd=root,timeout=160,creationflags=subprocess.CREATE_NO_WINDOW)
            row=json.loads(proc.stdout)
            assert (proc.returncode==0)==ok and row["ok"]==ok,(verb,row)
            assert cfg.read_text()=="port = 20901\n"
            assert not list(cfg.parent.glob(".slyne-download-*"))
            return row
        def check(cfg):return call(cfg,"update-check")
        def pull(cfg,id,ok=True):return call(cfg,"update-download",{"offer":id},ok)
        def unchanged(cfg):assert not (cfg.parent/"verified-updates").exists()
        gui_checked=False
        if args.gui:
            # Normal native controls, real adjacent companion, an explicit isolated profile.
            bundle=root/"replay-app";bundle.mkdir()
            gui=bundle/"relay-rs-desktop.exe"; shutil.copy2(args.gui.resolve(strict=True),gui)
            shutil.copy2(exe,bundle/"relay-rs.exe")
            ui_cfg=settings("ui")
            def replay(actions,at):
                script=root/"actions.json";tree=root/"tree.json"
                script.write_text(json.dumps([{"t":t,"key":k} for t,k in actions]))
                proc=subprocess.run([str(gui),"--config",str(ui_cfg),"--ui-test-companion","--realtime",
                    "--script",str(script),"--tree",str(tree),"--at",str(at),"--theme","light"],capture_output=True,
                    cwd=bundle,timeout=30,creationflags=subprocess.CREATE_NO_WINDOW)
                assert proc.returncode==0 and tree.is_file(),("native replay failed",proc.returncode)
                return tree.read_text(encoding="utf-8")
            nav=[(0.7,"nav-settings"),(1.5,"settings-updates")]
            first=replay(nav,2.5)
            assert "check-update" in first and "download-update" not in first and not opened
            checked=replay(nav+[(2.2,"check-update")],4.5)
            assert "download-update" in checked and "stage-update" in checked and not (ui_cfg.parent/"verified-updates").exists()
            done=replay(nav+[(2.2,"check-update"),(4.7,"download-update")],8)
            staged=ui_cfg.parent/"verified-updates"/filename
            assert sha(staged)==digest and "download-update" not in done and ("verified-updates" in done or filename in done)
            gui_checked=True
        cfg=settings("positive")
        before=sha(cfg.parent/"update.toml")
        offered=check(cfg); current=offered["current_version"]
        assert offered["update_state"]=="available" and offered["available_version"]==ver and len(offered["download_offer"])==64,offered
        id=offered["download_offer"]; r=pull(cfg,id)
        assert r["update_state"]=="verified" and r["download_offer"]==id and r["auto_install"] is False
        staged=Path(r["staged_installer"])
        assert staged==cfg.parent/"verified-updates"/filename and staged.stat().st_size==size and sha(staged)==digest
        assert pull(cfg,id)["staged_installer"]==str(staged)  # idempotence, no overwrite
        staged.write_bytes(b"existing mismatch must be kept")
        assert not pull(cfg,id,False)["ok"] and staged.read_bytes()==b"existing mismatch must be kept"
        assert sha(cfg.parent/"update.toml")==before
        equal=False
        if args.same_version_cli:
            same_cli=args.same_version_cli.resolve(strict=True)
            cfg=settings("no-same-version")
            now=call(cfg,"update-check",cli=same_cli)
            assert now["current_version"]==ver and now["update_state"]=="current" and not now.get("download_offer")
            refusal=call(cfg,"update-download",{"offer":id},False,cli=same_cli)
            assert refusal["error"]=="installer_is_not_a_newer_version"
            unchanged(cfg)
            equal=True
        failures={}
        for mode in ["cross","http","same","partial","long-header","cut","extra","bad-bytes"]:
            cfg=settings("reject-"+mode);state["status"]=mode
            failures[mode]=pull(cfg,id,False)["error"];unchanged(cfg)
        state["status"]="normal"
        cfg=settings("untrusted-tls",ca=False)
        failures["untrusted TLS"]=call(cfg,"update-check",ok=False)["error"];unchanged(cfg)
        cfg=settings("wrongkey",key="00"*32)
        failures["wrong signing key"]=call(cfg,"update-check",ok=False)["error"];unchanged(cfg)
        cfg=settings("changed")
        wrongdoc={**base,"installer_sha256":"01"*32}; state["doc"]=signed(wrongdoc)
        n=len(opened);failures["offer changed"]=pull(cfg,id,False)["error"]
        assert len(opened)==n+1 and opened[-1].endswith("feed.json");unchanged(cfg)
        cfg=settings("signed-bad-hash"); bad_offer=check(cfg)["download_offer"]
        failures["signed wrong hash"]=pull(cfg,bad_offer,False)["error"];unchanged(cfg)
        # Same genuine MSI and correct hash but a signed newer version/filename inconsistent with MSI properties.
        pieces=list(map(int,ver.split(".")));pieces[2]+=1;other_ver=".".join(map(str,pieces))
        name=filename.replace("-"+ver+"-","-"+other_ver+"-")
        state["doc"]=signed({**base,"version":other_ver,"installer_name":name});state["filename"]=name
        cfg=settings("identity");ident=check(cfg)["download_offer"]
        failures["signed wrong MSI version"]=pull(cfg,ident,False)["error"];unchanged(cfg)
        assert failures["signed wrong MSI version"]=="installer_identity_mismatch"
        if args.same_version_cli:
            cfg=settings("identity-candidate")
            offered=call(cfg,"update-check",cli=same_cli)
            failures["signed wrong MSI version on packaged companion"]=call(
                cfg,"update-download",{"offer":offered["download_offer"]},False,cli=same_cli,
            )["error"]
            assert failures["signed wrong MSI version on packaged companion"]=="installer_identity_mismatch"
            unchanged(cfg)
        state["filename"]=filename
        frame=json.loads(good);frame["signature"]="ab"*64;state["doc"]=json.dumps(frame).encode()
        cfg=settings("badsignature");n=len(opened);failures["tampered signature"]=pull(cfg,id,False)["error"];unchanged(cfg);assert len(opened)==n+1
        state["doc"]=signed({**base,"installer_url":trap_https+"/external.msi"})
        failures["signed external URL"]=call(cfg,"update-check",ok=False)["error"];unchanged(cfg)
        state["doc"]=good;state["meta_status"]="redirect"
        failures["manifest redirect"]=call(cfg,"update-check",ok=False)["error"];unchanged(cfg)
        state["meta_status"]="normal"
        cfg=settings("plain-http",url.replace("https://","http://"),ca=False)
        failures["HTTP config"]=call(cfg,"update-check",ok=False)["error"];unchanged(cfg)
        signed_file=root/"offline.json";signed_file.write_bytes(good)
        cfg=settings("manual",str(signed_file),ca=False);offline=check(cfg)
        assert offline["update_state"]=="available" and not offline.get("download_offer")
        failures["local feed cannot download"]=pull(cfg,id,False)["error"];unchanged(cfg)
        local=call(cfg,"update-stage",{"path":str(msi)})
        manual_stage=Path(local["staged_installer"])
        assert local["update_state"]=="verified" and sha(manual_stage)==digest
        assert call(cfg,"update-stage",{"path":str(msi)})==local
        signed_file.write_bytes(signed({**base,"version":other_ver,"installer_name":name}))
        mismatched=root/name
        assert mismatched!=msi and not mismatched.exists()
        mismatched.write_bytes(msi.read_bytes())
        cfg_bad=settings("manual-identity",str(signed_file),ca=False)
        failures["manual signed wrong MSI version"]=call(
            cfg_bad,"update-stage",{"path":str(mismatched)},False,
        )["error"]
        assert failures["manual signed wrong MSI version"]=="installer_identity_mismatch"
        unchanged(cfg_bad)
        assert sha(manual_stage)==digest
        signed_file.write_bytes(good)
        manual_stage.write_bytes(b"existing mismatch must be kept")
        assert not call(cfg,"update-stage",{"path":str(msi)},False)["ok"]
        assert manual_stage.read_bytes()==b"existing mismatch must be kept"
        assert not list(cfg.parent.glob(".slyne-download-*.msi"))
        assert not redirect_hits
        report={"current":current,"offered":ver,"bytes":size,"sha256":digest,"downloaded_via_companion":True,"native_gui_replay":gui_checked,"candidate_rejects_installing_same_version":equal,
                "signed_verified_staged":True,"manual_verified_staging_preserved":True,
                "overwrite_refused":True,"redirect_trap_requests":len(redirect_hits),"failures":failures,
                "installation_attempted":False,"origins":"loopback only; throwaway signed test feed; not distributor"}
    print(json.dumps(report,ensure_ascii=False,indent=2))


if __name__=="__main__":
    main()
