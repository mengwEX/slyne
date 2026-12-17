"""Real desktop CLI -> controlled HTTPS. Positive uses the separately named single-CA fixture,
negative uses the unmodified production executable. Never changes OS/browser trust or networking.
Usage: python3 tests/provider_https_flow.py /path/to/production-cli /new/private/fixture-dir
"""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import json
import ssl
import subprocess
import sys
import tempfile
import threading

class Endpoint(BaseHTTPRequestHandler):
    def log_message(self, *_): pass
    def do_GET(self):
        assert self.path == "/feed?token=synthetic-provider-secret"
        state = self.server.state
        state["requests"] += 1
        status, balance = state["response"]
        self.send_response(status)
        if status == 302:
            self.send_header("Location", "/should-not-follow")
        if balance:
            self.send_header("Subscription-Userinfo", "upload=20; download=10; total=100; expire=2000000000; hidden=synthetic-header-secret")
        body = b'{"proxies":[{"type":"socks5","name":"Twin","server":"127.0.0.1","port":8000}]}'
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

def main():
    prod, folder = [Path(p).resolve() for p in sys.argv[1:]]
    fixture = folder/"slyne-loopback-provider-acceptance-only"
    with ThreadingHTTPServer(("127.0.0.1",0),Endpoint) as server,tempfile.TemporaryDirectory() as tmp:
        ctx=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.load_cert_chain(folder/"server.pem",folder/"server-key.pem")
        server.socket=ctx.wrap_socket(server.socket,server_side=True)
        server.state={"requests":0,"response":(200,True)}
        thread=threading.Thread(target=server.serve_forever,daemon=True);thread.start()
        url=f"https://127.0.0.1:{server.server_port}/feed?token=synthetic-provider-secret"
        cfg=Path(tmp)/"explicit-test.toml"
        def call(bin,action,body=None,ok=True):
            result=subprocess.run([str(bin),"--config",str(cfg),"desktop",action],
                      text=True,input=None if body is None else json.dumps(body),capture_output=True,timeout=10)
            assert (result.returncode==0) == ok and not result.stderr, (action,result.returncode)
            for needle in (url,"synthetic-provider-secret","synthetic-header-secret",str(cfg)):
                assert needle not in result.stdout
            return json.loads(result.stdout)
        try:
            capabilities=call(prod,"sources")["source_capabilities"]
            assert capabilities=={"https_import":True,"https_refresh":True,"address_stored":False}
            first=call(fixture,"source-import",{"source_id":"dev","label":"Development","source":url})
            assert first["sources"][0]["allowance"]["remaining_bytes"]==70 and not first["address_stored"]
            source=first["sources"][0];node=source["nodes"][0]["id"]
            call(fixture,"node-select",{"source_id":"dev","node_id":node})
            refresh={"source_id":"dev","source":url}
            server.state["response"]=(200,False)
            second=call(fixture,"source-refresh",refresh)
            assert second["sources"][0]["allowance"]["state"]=="unknown"
            assert second["selection"]=={"source_id":"dev","node_id":node,"state":"available"}
            server.state["response"]=(200,True)
            third=call(fixture,"source-refresh",refresh)
            assert third["sources"][0]["allowance"]["remaining_bytes"]==70
            before=call(prod,"sources")
            counter=server.state["requests"]
            no_trust=call(prod,"source-refresh",refresh,False)
            assert no_trust["error"]=="provider_request_failed" and counter==server.state["requests"]
            assert call(prod,"sources")==before
            server.state["response"]=(302,False)
            assert call(fixture,"source-refresh",refresh,False)["error"]=="provider_http_error_302"
            assert call(prod,"sources")==before and server.state["requests"]==4
            whole=cfg.with_name(cfg.name+".sources.json").read_text()
            assert "synthetic-provider-secret" not in whole and "synthetic-header-secret" not in whole
            print(json.dumps({"fixture_trust":"isolated_single_ca","reported_bytes":70,"missing":"unknown",
                      "same_node":True,"production_rejected_fixture_ca":True,"redirect_preserved":True,
                      "http_requests":server.state["requests"],"credentials_saved":False}))
        finally:
            server.shutdown();thread.join()

if __name__=="__main__":main()
