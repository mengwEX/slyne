"""Check Win32 GUI-style subprocess pipes while an exact short-lived fixture stays listening.

Usage: python tests/windows_listener_pipe.py --cli BIN --core VERIFIED_MIHOMO --work SCRATCH
No installs, TUN, app capture, browser or clipboard. Only ephemeral 127.0.0.1 listeners.
"""
from pathlib import Path
import argparse, contextlib, hashlib, json, os, queue, socket, subprocess, tempfile, threading, time

FLAGS=subprocess.CREATE_NO_WINDOW | subprocess.BELOW_NORMAL_PRIORITY_CLASS

def verify(cli, core, work):
    assert os.name=="nt" and cli.is_file() and core.is_file()
    with tempfile.TemporaryDirectory(prefix="win-listener-pipes-",dir=work) as tmp, contextlib.ExitStack() as cleanup:
        root=Path(tmp).resolve(strict=True)
        cfg=root/"relay.toml"
        env={k:v for k,v in os.environ.items() if k.upper() not in {"HTTP_PROXY","HTTPS_PROXY","ALL_PROXY","NO_PROXY"}}
        env.update(TEMP=str(root),TMP=str(root),NO_PROXY="127.0.0.1,localhost")
        def command(*a):
            return [str(cli),"--config",str(cfg),"desktop",*a]
        def direct(*a,body=None,ok=True):
            # Use regular files here so the control path can stop the scope even if EOF leaks.
            with tempfile.TemporaryFile(dir=root) as out, tempfile.TemporaryFile(dir=root) as err:
                p=subprocess.run(command(*a),input=None if body is None else json.dumps(body).encode(),cwd=root,
                    stdout=out,stderr=err,env=env,creationflags=FLAGS,timeout=25)
                out.seek(0);err.seek(0); r=json.load(out)
                assert r["schema"]==1 and r["ok"] is ok and (p.returncode==0)==ok and not err.read(),(a[0],r.get("error"))
                return r
        def status():
            return direct("listener-status")["local_listener"]
        fixture=cleanup.enter_context(socket.socket())
        fixture.bind(("127.0.0.1",0))
        fixture.listen(2)
        up=fixture.getsockname()[1]
        reservation=cleanup.enter_context(socket.socket())
        reservation.bind(("127.0.0.1",0))
        port=reservation.getsockname()[1]
        config=(f'port={port}\ncore={json.dumps(str(core))}\nforeign_geosite=false\n'
                '[[manual]]\nname="local fixture"\ntype="socks5"\nserver="127.0.0.1"\n'
                f'port={up}\nudp=false\n')
        cfg.write_text(config,encoding="utf8")
        key="pipe-fixture"
        saved=direct("browser-profile-save",body={"id":key,"if_revision":None,"rules":[
            {"kind":"exact","domain":"dev.example.test","route":"proxy"},
        ]})
        rev=saved["profile"]["revision"]
        proc=None
        def cleanup_listener():
            try:
                v=status()
                if v["running"]:
                    assert v["scope"]=="managed_loopback" and v["browser_profile"]==key and v["port"]==port
                    stopped=direct("listener-stop","--if-session",v["session"])["local_listener"]
                    assert stopped["running"] is False
            finally:
                if proc is not None and proc.poll() is None:
                    proc.terminate()
                    proc.wait(5)
        cleanup.callback(cleanup_listener)
        assert status()["state"]=="stopped"
        reservation.close()
        before=time.monotonic()
        proc=subprocess.Popen(command("listener-start","--browser-profile",key,"--if-profile-revision",rev),
            cwd=root,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,
            env=env,creationflags=FLAGS)
        lines=queue.Queue()
        tail=queue.Queue()
        def read():
            try:
                lines.put(proc.stdout.readline())
                tail.put(proc.stdout.read())
            finally:
                proc.stdout.close()
        reader=threading.Thread(target=read,daemon=True);reader.start()
        first=lines.get(timeout=22); first_ms=round((time.monotonic()-before)*1000)
        response=json.loads(first)
        assert response.get("ok"), response.get("error")
        row=response["local_listener"]
        assert proc.wait(timeout=4)==0
        exit_ms=round((time.monotonic()-before)*1000)
        sid=row["session"]
        assert row["running"] and row["host"]=="127.0.0.1" and row["port"]==port and row["browser_revision"]==rev
        assert not row["app_capture"] and not row["tun"]
        live=status()
        assert live["running"] and live["session"]==sid, "launcher must exit without ending its listener"
        try:
            extra=tail.get(timeout=2)
            eof=True
            assert extra==b""
        except queue.Empty:
            eof=False
        real_working=direct("browser-profile-handoff",body={"id":key,"if_revision":rev,"if_session":sid})
        assert real_working["applied_live"] is False and real_working["handoff"]["listener_session"]==sid
        def piped(args, ok):
            result=subprocess.run(command(*args),cwd=root,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,env=env,creationflags=FLAGS,timeout=22)
            row=json.loads(result.stdout)
            assert (result.returncode==0)==ok and row["ok"] is ok and not result.stderr
            return row
        incorrect="0"*32 if sid!="0"*32 else "f"*32
        assert piped(["listener-stop","--if-session",incorrect],False)["error"]=="listener_session_changed"
        assert piped(["listener-start","--browser-profile",key,"--if-profile-revision","0"*64],False)["error"]=="browser_profile_changed"
        repeated=piped(["listener-start","--browser-profile",key,"--if-profile-revision",rev],True)
        assert repeated["local_listener"]["session"]==sid and status()["session"]==sid

        stop=direct("listener-stop","--if-session",sid)["local_listener"]
        assert stop["running"] is False
        with socket.socket() as s:
            s.settimeout(.4)
            assert s.connect_ex(("127.0.0.1",port))!=0
        reader.join(4)
        assert not reader.is_alive(), "reader did not finish even after exact fixture stop"
        if not eof: assert tail.get_nowait()==b""
        # No already-live session: this deliberately fails inside the started host.
        # Use a valid but nonexistent fixture path, no real installation/configuration.
        missing=root/"nonexistent-slyne-fixture-core.exe"
        assert not missing.exists()
        cfg.write_text(cfg.read_text("utf8").replace(json.dumps(str(core)),json.dumps(str(missing))),encoding="utf8")
        bad=piped(["listener-start","--browser-profile",key,"--if-profile-revision",rev],False)
        assert bad["error"] and "local_listener" not in bad
        assert status()["running"] is False
        # Structured operational errors use stdout; command syntax diagnostics still use stderr.
        syntax=subprocess.run(command("listener-start","--unknown-fixture-flag"),cwd=root,stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,stderr=subprocess.PIPE,env=env,creationflags=FLAGS,timeout=5)
        assert syntax.returncode!=0 and b"--unknown-fixture-flag" in syntax.stderr
        return {"launcher_real_exit_code":proc.returncode,"first_json_ms":first_ms,"launcher_exit_ms":exit_ms,
            "stdout_eof_before_stop_while_session_live":eof,"stdout_closed_after_exact_stop":True,
            "session_and_revision_verified_using_actual_cli":True,"reported_localhost_scope":True,"listener_released":True,
            "produced_handoff_while_active":True,"gui_pipe_shape":"stdin/stderr devnull, piped stdout, CREATE_NO_WINDOW",
            "wrong_stop_and_wrong_revision_preserve_live_session":True,"duplicate_start_returns_same_session":True,
            "failed_host_exits_and_releases_both_pipes":True,"failed_host_structured_error":bad["error"],
            "stderr_argument_diagnostics_retained":True,
            "runtime_endpoints":"127.0.0.1 only","system_proxy_browser_clipboard_changed":False}

if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--cli",type=Path,required=True)
    p.add_argument("--core",type=Path,required=True)
    p.add_argument("--work",type=Path,required=True)
    a=p.parse_args()
    record=verify(a.cli.resolve(strict=True),a.core.resolve(strict=True),a.work.resolve(strict=True))
    with a.cli.open("rb") as f:record["cli_sha256"]=hashlib.file_digest(f,"sha256").hexdigest()
    with a.core.open("rb") as f:record["fixture_core_sha256"]=hashlib.file_digest(f,"sha256").hexdigest()
    print(json.dumps(record,indent=2))
    if not record["stdout_eof_before_stop_while_session_live"]:
        raise SystemExit(1)

