"""Use only synthetic localhost direct and SOCKS exits; run authentic Mihomo diagnostics."""
import contextlib
import http.client
import json
import os
from pathlib import Path
import queue
import signal
import socket
import socketserver
import ssl
import subprocess
import sys
import tempfile
import threading
import time

LOOP = "127.0.0.1"
MESSAGE = b"known-observation-payload" * 128
hits = queue.Queue()


def exact(f, n):
    data = f.read(n)
    assert len(data) == n, (len(data), n)
    return data


class Echo(socketserver.StreamRequestHandler):
    def handle(self):
        hits.put("direct")
        while data := self.rfile.read1(16_384):
            self.wfile.write(data)


class Socks(socketserver.StreamRequestHandler):
    def handle(self):
        ver, methods = exact(self.rfile, 2)
        assert ver == 5 and 0 in exact(self.rfile, methods)
        self.wfile.write(b"\x05\x00")
        assert exact(self.rfile, 4) == b"\x05\x01\x00\x03"
        assert exact(self.rfile, exact(self.rfile, 1)[0]) == b"telemetry-proxy.test"
        assert exact(self.rfile, 2) == b"\x1f\x90"
        self.wfile.write(b"\x05\x00\x00\x01\x7f\x00\x00\x01\x00\x00")
        hits.put("upstream")
        while data := self.rfile.read1(16_384):
            self.wfile.write(data)


class Server(socketserver.ThreadingTCPServer):
    daemon_threads=True


def serve(stack, handler):
    s=stack.enter_context(Server((LOOP, 0), handler))
    threading.Thread(target=s.serve_forever, daemon=True).start()
    stack.callback(s.shutdown)
    return s.server_address[1]


@contextlib.contextmanager
def tunnel(port, authority, route):
    with socket.create_connection((LOOP,port),timeout=3) as conn, conn.makefile("rb") as f:
        conn.sendall(f"CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n\r\n".encode())
        status=f.readline()
        assert b"200" in status, status
        while f.readline().strip(): pass
        conn.sendall(MESSAGE)
        assert exact(f,len(MESSAGE)) == MESSAGE
        assert hits.get(timeout=4) == route
        yield conn,f


def main():
    relay,engine = (str(Path(p).resolve()) for p in sys.argv[1:])
    os.environ.pop("RELAY_SUBSCRIPTION_URL",None)
    with tempfile.TemporaryDirectory() as td, contextlib.ExitStack() as cleanup:
        root=Path(td)
        origin=serve(cleanup,Echo)
        node=serve(cleanup,Socks)
        with socket.socket() as listener:
            listener.bind((LOOP,0))
            port=listener.getsockname()[1]
        file=root/"relay.toml"
        state=root/"relay.toml.observations.json"
        file.write_text(f'''
port={port}
core={json.dumps(engine)}
proxy_domains=["telemetry-proxy.test"]
[[manual]]
name="fixture"
type="socks5"
server="{LOOP}"
port={node}
udp=false
''')
        cmd=[relay,"--config",str(file)]
        def desk(action):
            result=subprocess.run(cmd+["desktop",action],capture_output=True,text=True,timeout=6)
            assert result.returncode==0 and not result.stderr, result
            for token in [LOOP,"telemetry-proxy.test",str(root),"BEGIN CERTIFICATE","bearer"]:
                assert token not in result.stdout, (token,result.stdout)
            return json.loads(result.stdout)
        quiet=desk("diagnostics")
        assert quiet["state"]=="not_enabled" and quiet["totals"] is None and quiet["rate"] is None
        assert not state.exists()
        with (root/"diagnostic-boot.log").open("w+") as output:
            child=subprocess.Popen(cmd+["run","--diagnostics"],stdout=output,stderr=output)
            try:
                until=time.monotonic()+12
                while not state.is_file():
                    if child.poll() is not None or time.monotonic()>until:
                        output.seek(0)
                        raise RuntimeError(output.read())
                    time.sleep(.05)
                active=json.loads(state.read_text())["endpoint"]
                assert active is not None
                if sys.platform!="win32":
                    assert (state.stat().st_mode & 0o077)==0
                context=ssl.create_default_context(cadata=active["certificate"])
                con=http.client.HTTPSConnection(LOOP,active["port"],context=context,timeout=3)
                con.request("GET","/connections")  # no token must never work
                assert con.getresponse().status == 401
                con.close()
                with socket.create_connection((LOOP,origin),timeout=3) as outside:
                    outside.sendall(MESSAGE)
                    assert outside.recv(len(MESSAGE))  # not passed through Relay
                assert hits.get(timeout=4)=="direct"
                before=desk("diagnostics")
                assert before["state"]=="observed" and before["totals"]=={"upload_bytes":0,"download_bytes":0},before
                assert before["rate"] is not None
                quiet_logs=desk("diagnostic-logs")
                assert quiet_logs["state"]=="observed" and not quiet_logs["events"], quiet_logs
                sample=subprocess.Popen(cmd+["desktop","diagnostic-logs"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
                time.sleep(.3)
                with tunnel(port,f"{LOOP}:{origin}","direct") as direct, tunnel(port,"telemetry-proxy.test:8080","upstream") as proxy:
                    stop=threading.Event()
                    def traffic():
                        while not stop.wait(.04):
                            for conn, f in [direct,proxy]:
                                conn.sendall(MESSAGE)
                                assert exact(f,len(MESSAGE))==MESSAGE
                    feeder=threading.Thread(target=traffic,daemon=True)
                    feeder.start()
                    try: observed=desk("diagnostics")
                    finally: stop.set(); feeder.join(timeout=4)
                    assert observed["state"]=="observed" and observed["connection_count"]>=2, observed
                    assert observed["totals"]["upload_bytes"]>=2*len(MESSAGE),observed
                    assert observed["totals"]["download_bytes"]>=2*len(MESSAGE),observed
                    assert observed["rate"] and observed["rate"]["download_bps"]>0,observed
                    routes={c["route"]:c for c in observed["connections"]}
                    assert routes["direct"]["rule"]=="cidr" and routes["direct"]["download_bytes"]>=len(MESSAGE),observed
                    assert routes["upstream"]["rule"]=="domain_suffix" and routes["upstream"]["upload_bytes"]>=len(MESSAGE),observed
                    log_text, errors=sample.communicate(timeout=6)
                    redacted=json.loads(log_text)
                    assert sample.returncode==0 and not errors, errors
                    assert redacted["state"]=="observed" and not redacted["retained"],redacted
                    assert any(e["kind"]=="tcp_route_observed" for e in redacted["events"]),redacted
                    for token in [LOOP,"telemetry-proxy.test",active["bearer"]]:
                        assert token not in log_text and token not in json.dumps(observed)
                    print("observed snapshot:", json.dumps(observed),flush=True)
                    print("redacted events:", json.dumps(redacted),flush=True)
            finally:
                if child.poll() is None:
                    child.send_signal(signal.SIGINT)
                    try: child.wait(8)
                    except subprocess.TimeoutExpired:
                        child.kill(); child.wait()
            assert desk("diagnostics")["state"]=="stopped"
            assert json.loads(state.read_text())["endpoint"] is None
            # A stale or corrupted metadata record must never yield guessed metrics.
            state.write_text('{"schema":1,"endpoint":{"port":6,"bearer":"bad","certificate":"bad"}}')
            final=desk("diagnostics")
            assert final["state"]=="unavailable" and final["totals"] is None,final

if __name__=="__main__": main()
