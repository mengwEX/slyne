#!/usr/bin/env python3
"""Native Windows, loopback-only acceptance for explicit proxy ingress.

Supply the freshly built Slyne CLI and an independently verified Mihomo v1.19.35.
No browser, Windows driver, real subscription, routes, or existing profile.
"""
import argparse
from contextlib import ExitStack, contextmanager
import hashlib
import json
import os
from pathlib import Path
import platform
import secrets
import select
import socket
import socketserver
import struct
import subprocess
import sys
import tempfile
import threading
import time

LOOP = "127.0.0.1"
FLAGS = subprocess.CREATE_NO_WINDOW | subprocess.BELOW_NORMAL_PRIORITY_CLASS if sys.platform == "win32" else 0


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def read_exact(sock, length):
    data = bytearray()
    while len(data) < length:
        piece = sock.recv(length - len(data))
        if not piece:
            raise ConnectionError("closed while receiving the test frame")
        data.extend(piece)
    return bytes(data)


def addr(ip, port):
    return b"\x01" + socket.inet_aton(ip) + struct.pack("!H", port)


def read_address(sock, kind):
    if kind == 1:
        return socket.inet_ntoa(read_exact(sock, 4)), struct.unpack("!H", read_exact(sock, 2))[0]
    if kind == 3:
        n = read_exact(sock, 1)[0]
        return read_exact(sock, n).decode("ascii"), struct.unpack("!H", read_exact(sock, 2))[0]
    if kind == 4:
        return socket.inet_ntop(socket.AF_INET6, read_exact(sock, 16)), struct.unpack("!H", read_exact(sock, 2))[0]
    raise AssertionError("unsupported SOCKS address in test")


def udp_frame(port, data):
    return b"\x00\x00\x00" + addr(LOOP, port) + data


def decode_udp(data):
    assert len(data) >= 10 and data[:4] == b"\x00\x00\x00\x01"
    return (socket.inet_ntoa(data[4:8]), struct.unpack_from("!H", data, 8)[0]), data[10:]


class Captures:
    def __init__(self):
        self.items = []
        self.lock = threading.Lock()
        self.refuse_tcp = False
        self.refuse_udp = False

    def note(self, kind, token=b"", port=0):
        with self.lock:
            self.items.append((kind, token, port))

    def find(self, kind, token=None):
        with self.lock:
            return [x for x in self.items if x[0] == kind and (token is None or x[1] == token)]


class TcpOrigin(socketserver.StreamRequestHandler):
    def handle(self):
        self.connection.settimeout(45)
        while True:
            try:
                line = self.rfile.readline(512)
            except (OSError, TimeoutError):
                return
            if not line:
                return
            assert line.endswith(b"\n")
            self.server.capture.note("origin_tcp", line[:-1], self.client_address[1])
            self.wfile.write(line)


class UdpOrigin(socketserver.BaseRequestHandler):
    def handle(self):
        payload, sock = self.request
        assert len(payload) < 512
        self.server.capture.note("origin_udp", payload, self.client_address[1])
        sock.sendto(payload, self.client_address)


class TcpSocks(socketserver.BaseRequestHandler):
    def handle(self):
        try:
            self.relay()
        except (ConnectionError, TimeoutError):
            pass

    def relay(self):
        cap = self.server.capture
        s = self.request
        s.settimeout(7)
        hello, n = read_exact(s, 2)
        assert hello == 5 and 0 in read_exact(s, n)
        s.sendall(b"\x05\x00")
        version, cmd, reserved, kind = read_exact(s, 4)
        assert (version, reserved) == (5, 0)
        target = read_address(s, kind)
        if cmd == 1:
            assert target == (LOOP, self.server.origin_port), "fixture never dials outside the local origin"
            if cap.refuse_tcp:
                cap.note("refuse_tcp")
                s.sendall(b"\x05\x05\x00" + addr(LOOP, 0))
                return
            with socket.create_connection(target, 5) as origin:
                s.sendall(b"\x05\x00\x00" + addr(LOOP, 0))
                cap.note("gateway_tcp", port=origin.getsockname()[1])
                for _ in range(100):
                    ready, _, _ = select.select((s, origin), (), (), 6)
                    for fr in ready:
                        data = fr.recv(8192)
                        if not data:
                            return
                        if fr is s:
                            origin.sendall(data)
                        else:
                            s.sendall(data)
                    if not ready:
                        return
            return
        assert cmd == 3 and target[0] in ("0.0.0.0", LOOP, "::"), target
        if cap.refuse_udp:
            cap.note("refuse_udp")
            s.sendall(b"\x05\x05\x00" + addr(LOOP, 0))
            return
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as local:
            local.bind((LOOP, 0))
            s.sendall(b"\x05\x00\x00" + addr(LOOP, local.getsockname()[1]))
            limit = time.monotonic() + 12
            while time.monotonic() < limit:
                ready, _, _ = select.select((s, local), (), (), 0.3)
                if s in ready:
                    if not s.recv(64):
                        return
                if local in ready:
                    raw, sender = local.recvfrom(8192)
                    (ip, port), data = decode_udp(raw)
                    assert (ip, port) == (LOOP, self.server.origin_port)
                    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as origin:
                        origin.bind((LOOP, 0))
                        origin.settimeout(1)
                        cap.note("gateway_udp", data, origin.getsockname()[1])
                        origin.sendto(data, (ip, port))
                        echoed, source = origin.recvfrom(8192)
                        assert source == (ip, port) and echoed == data
                        local.sendto(udp_frame(port, data), sender)


class TcpServer(socketserver.ThreadingTCPServer):
    daemon_threads = True

    def handle_error(self, request, client_address):
        self.capture.note("fixture_error", port=client_address[1])
        super().handle_error(request, client_address)


class UdpServer(socketserver.ThreadingUDPServer):
    daemon_threads = True

    def handle_error(self, request, client_address):
        self.capture.note("fixture_error", port=client_address[1])
        super().handle_error(request, client_address)


def serving(stack, server, capture):
    server.capture = capture
    stack.enter_context(server)
    worker = threading.Thread(target=server.serve_forever, daemon=True, kwargs={"poll_interval": .05})
    worker.start()
    stack.callback(server.shutdown)
    return server.server_address[1]


def free_tcp_udp_port(exclude):
    for _ in range(50):
        with socket.socket() as t, socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as u:
            t.bind((LOOP, 0))
            p = t.getsockname()[1]
            if p in exclude:
                continue
            try:
                u.bind((LOOP, p))
                return p
            except OSError:
                pass
    raise AssertionError("no unused both-protocol fixture port")


def reachable(port):
    with socket.socket() as s:
        s.settimeout(.25)
        return s.connect_ex((LOOP, port)) == 0


def udp_available(port):
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        try:
            s.bind((LOOP, port))
        except OSError:
            return False
        return True


@contextmanager
def dial(port, cmd, target):
    with socket.create_connection((LOOP, port), 3) as s:
        s.settimeout(4)
        s.sendall(b"\x05\x01\x00")
        assert read_exact(s, 2) == b"\x05\x00", "owned fixture listener must speak SOCKS5"
        s.sendall(bytes([5, cmd, 0]) + addr(*target))
        version, status, reserved, kind = read_exact(s, 4)
        assert (version, reserved) == (5, 0)
        address = read_address(s, kind)
        yield s, status, address


def token(label):
    return (label + "-" + secrets.token_hex(4)).encode("ascii")


def tcp_echo(sock, data):
    sock.sendall(data + b"\n")
    assert read_exact(sock, len(data) + 1) == data + b"\n"


def positive_tcp(capture, listener, origin, message, via_proxy):
    with dial(listener, 1, (LOOP, origin)) as (s, ok, _):
        assert ok == 0
        tcp_echo(s, message)
    record, = capture.find("origin_tcp", message)
    peer = record[2]
    assert (peer in {x[2] for x in capture.find("gateway_tcp")}) == via_proxy
    return peer


def positive_udp(capture, client, receiver, origin, message, via_proxy):
    assert receiver[0] == LOOP
    client.settimeout(4)
    client.sendto(udp_frame(origin, message), receiver)
    reply, source = client.recvfrom(8192)
    assert source == receiver and decode_udp(reply) == ((LOOP, origin), message)
    record, = capture.find("origin_udp", message)
    gateways = capture.find("gateway_udp", message)
    if via_proxy:
        assert len(gateways) == 1 and gateways[0][2] == record[2]
    else:
        assert not gateways


def wait_until(pred):
    deadline = time.monotonic() + 3
    while not pred() and time.monotonic() < deadline:
        time.sleep(.035)
    assert pred()


def refused_tcp(capture, port, origin, expect_upstream_refusal):
    before = len(capture.find("refuse_tcp"))
    message = token("no-direct-tcp")
    try:
        with dial(port, 1, (LOOP, origin)) as (s, ok, _):
            if ok == 0:
                # SOCKS command success can precede connecting to the upstream.
                s.settimeout(3)
                s.sendall(message + b"\n")
                assert not s.recv(512), "a closed route returned a payload"
    except (ConnectionError, TimeoutError):
        pass
    if expect_upstream_refusal:
        wait_until(lambda: len(capture.find("refuse_tcp")) > before)
    assert not capture.find("origin_tcp", message)


def refused_udp(capture, port, origin, expect_upstream_refusal):
    before = len(capture.find("refuse_udp"))
    message = token("no-direct-udp")
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as client:
        client.bind((LOOP, 0))
        client.settimeout(1.5)
        with dial(port, 3, client.getsockname()) as (_, ok, receiver):
            assert ok == 0 and receiver == (LOOP, port)
            client.sendto(udp_frame(origin, message), receiver)
            try:
                reply, _ = client.recvfrom(8192)
            except (TimeoutError, ConnectionResetError):
                pass
            else:
                raise AssertionError(("closed UDP returned a payload", reply))
    if expect_upstream_refusal:
        wait_until(lambda: len(capture.find("refuse_udp")) > before)
    assert not capture.find("origin_udp", message) and not capture.find("gateway_udp", message)


def scenarios(a, root):
    assert root.parent == a.scratch and root.name.startswith("slyne-ingress-native-")
    capture = Captures()
    home = root / "isolated-home"
    home.mkdir()
    env = {k: v for k, v in os.environ.items() if k.upper() not in {
        "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY",
        "RELAY_SUBSCRIPTION_URL", "RELAY_FOREIGN_GEOSITE",
    }}
    env.update(HOME=str(home), LOCALAPPDATA=str(home), APPDATA=str(home), TMP=str(root), TEMP=str(root),
               NO_PROXY=LOOP, XDG_CONFIG_HOME=str(home))
    # Windows drives all processes from this freshly generated fixture.
    profile = root / "relay.toml"

    def execute(*command, body=None, ok=True, path=profile):
        out = subprocess.run(
            [str(a.cli), "--config", str(path), "desktop", *map(str, command)],
            input=b"" if body is None else json.dumps(body).encode(),
            capture_output=True, env=env, cwd=root, timeout=24, creationflags=FLAGS,
        )
        reply = json.loads(out.stdout)
        assert not out.stderr and reply.get("schema") == 1
        assert (out.returncode == 0) is ok and reply.get("ok") is ok, (command, reply)
        return reply

    def snapshot(kind, path=profile):
        if kind == "general":
            return execute("listener-status", path=path)["local_listener"]
        return execute("proxy-ingress-status", path=path)["proxy_ingress"]

    def stop(kind, path=profile):
        state = snapshot(kind, path)
        if state.get("session"):
            cmd = "listener-stop" if kind == "general" else "proxy-ingress-stop"
            execute(cmd, "--if-session", state["session"], path=path)
        assert not snapshot(kind, path)["running"]

    with ExitStack() as stack:
        tcp_origin = TcpServer((LOOP, free_tcp_udp_port(set())), TcpOrigin)
        origin = serving(stack, tcp_origin, capture)
        serving(stack, UdpServer((LOOP, origin), UdpOrigin), capture)
        upstream_stack = stack.enter_context(ExitStack())
        gateway = TcpServer((LOOP, 0), TcpSocks)
        gateway.origin_port = origin
        upstream = serving(upstream_stack, gateway, capture)
        used = {origin, upstream}
        ports = []
        for _ in range(4):
            new_port = free_tcp_udp_port(used)
            used.add(new_port)
            ports.append(new_port)
        general, ingress, blocked, tcp_only = ports
        profile.write_text(f"port = {general}\ncore = {json.dumps(str(a.engine))}\nforeign_geosite = false\n", encoding="utf8")
        start_bytes = sha(profile)
        fixture = root / "only-synthetic-node.json"
        fixture.write_text(json.dumps({"proxies":[{"type":"socks5","name":"QA only",
            "server":LOOP,"port":upstream,"udp":True}]}), encoding="utf8")
        saved = execute("source-import", body={"source_id":"test-only", "label":"Synthetic only", "source":str(fixture)})
        sole, = saved["sources"]
        node, = sole["nodes"]
        execute("node-select", body={"source_id":sole["id"],"node_id":node["id"]})
        assert sha(profile) == start_bytes
        assert not snapshot("general")["running"] and not snapshot("ingress")["running"]
        stack.callback(stop, "general")
        stack.callback(stop, "ingress")
        ga = execute("listener-start")["local_listener"]
        assert ga["scope"] == "managed_loopback" and ga["port"] == general and ga["running"]
        ga_exit = execute("node-status")
        assert ga_exit["state"] == "active"
        assert execute("proxy-ingress-start", "--port", general, ok=False)["error"] == "proxy_ingress_requires_distinct_port"
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as occupied:
            occupied.bind((LOOP, blocked))
            assert execute("proxy-ingress-start", "--port", blocked, ok=False)["error"] == "proxy_ingress_udp_port_busy"
            assert not reachable(blocked)
        assert snapshot("general") == ga and not snapshot("ingress")["running"]

        no_source = root / "must-not-auto-fetch.toml"
        no_source.write_text(f"port = {general}\ncore = {json.dumps(str(a.engine))}\n",encoding="utf8")
        with socket.socket() as unused:
            unused.bind((LOOP,0))
            unused.listen(1)
            unused.settimeout(.2)
            env["RELAY_SUBSCRIPTION_URL"] = f"https://{LOOP}:{unused.getsockname()[1]}/would-be-download"
            try:
                assert execute("proxy-ingress-start","--port",blocked,ok=False,path=no_source)["error"] == "source_not_ready"
                try:
                    connected,_=unused.accept()
                except TimeoutError:
                    pass
                else:
                    connected.close()
                    raise AssertionError("proxy ingress tried to fetch a runtime subscription")
            finally:
                env.pop("RELAY_SUBSCRIPTION_URL",None)

        with dial(general, 1, (LOOP, origin)) as (held, ok, _):
            assert ok == 0
            before = token("held-general-pre")
            tcp_echo(held, before)
            pa = execute("proxy-ingress-start", "--port", ingress)["proxy_ingress"]
            assert pa["scope"]=="explicit_proxy_ingress" and pa["state"]=="running" and pa["running"]
            assert pa["host"]==LOOP and pa["port"]==ingress and pa["policy_revision"]=="proxy-ingress-v1"
            assert pa["default_route"]=="proxy_or_reject" and not pa["app_capture"] and not pa["tun"]
            assert ga["session"] != pa["session"]
            assert execute("proxy-ingress-start", "--port", ingress)["proxy_ingress"] == pa
            assert execute("proxy-ingress-start", "--port", blocked, ok=False)["error"] == "stop_proxy_ingress_before_changing_port"
            assert execute("proxy-ingress-stop", "--if-session", ga["session"], ok=False)["error"] == "listener_session_changed"
            assert execute("listener-stop", "--if-session", pa["session"], ok=False)["error"] == "listener_session_changed"
            assert snapshot("general") == ga and snapshot("ingress") == pa
            assert execute("status")["mode"] == "unavailable" and not execute("status")["running"]

            positive_tcp(capture, general, origin, token("general-direct"), False)
            positive_tcp(capture, ingress, origin, token("ingress-proxied"), True)
            for order in [(False,True,False),(True,False,True)]:
                with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as shared:
                    shared.bind((LOOP,0))
                    same = shared.getsockname()
                    with dial(general, 3, same) as (_, g_ok, direct_relay), dial(ingress, 3, same) as (_, p_ok, proxy_relay):
                        assert g_ok == p_ok == 0
                        assert direct_relay==(LOOP,general) and proxy_relay==(LOOP,ingress)
                        for proxied in order:
                            positive_udp(capture, shared, proxy_relay if proxied else direct_relay, origin,
                                token("shared-udp-proxy" if proxied else "shared-udp-direct"), proxied)
                            assert shared.getsockname() == same

            capture.refuse_tcp = True
            refused_tcp(capture, ingress, origin, expect_upstream_refusal=True)
            capture.refuse_tcp = False
            capture.refuse_udp = True
            refused_udp(capture, ingress, origin, expect_upstream_refusal=True)
            capture.refuse_udp = False
            positive_tcp(capture, ingress, origin, token("ingress-recovered"), True)
            with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as u:
                u.bind((LOOP,0))
                with dial(ingress,3,u.getsockname()) as (_,rc,receiver):
                    assert rc==0
                    positive_udp(capture,u,receiver,origin,token("ingress-udp-recovered"),True)

            stop("ingress")
            assert not reachable(ingress) and udp_available(ingress)
            assert snapshot("general") == ga and execute("node-status")["session_id"] == ga_exit["session_id"]
            restarted=execute("proxy-ingress-start","--port",ingress)["proxy_ingress"]
            assert restarted["session"] != pa["session"] and restarted["policy_revision"]==pa["policy_revision"]
            assert execute("proxy-ingress-stop","--if-session",pa["session"],ok=False)["error"]=="listener_session_changed"
            assert snapshot("ingress")==restarted

            no_udp = root/"tcp-only-fixture.toml"
            no_udp.write_text(f'port = {blocked}\ncore = {json.dumps(str(a.engine))}\nforeign_geosite = false\n'
               f'[[manual]]\nname = "TCP only synthetic"\ntype = "socks5"\nserver = "{LOOP}"\nport = {upstream}\nudp = false\n',encoding="utf8")
            stack.callback(stop,"ingress",no_udp)
            assert execute("proxy-ingress-start","--port",tcp_only,path=no_udp)["proxy_ingress"]["running"]
            positive_tcp(capture,tcp_only,origin,token("tcp-only-tcp-works"),True)
            count=len(capture.find("refuse_udp"))
            capture.refuse_udp=True
            refused_udp(capture,tcp_only,origin,expect_upstream_refusal=False)
            capture.refuse_udp=False
            assert len(capture.find("refuse_udp"))==count,"UDP-disabled DEV must be rejected before attempting the upstream"
            stop("ingress",no_udp)
            assert not reachable(tcp_only) and udp_available(tcp_only)

            # Lose the actual upstream, without restarting either candidate session.
            upstream_stack.close()
            assert not reachable(upstream)
            refused_tcp(capture, ingress, origin, expect_upstream_refusal=False)
            refused_udp(capture, ingress, origin, expect_upstream_refusal=False)
            positive_tcp(capture, general, origin, token("general-after-loss"), False)
            with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as u:
                u.bind((LOOP,0))
                with dial(general,3,u.getsockname()) as (_,rc,receiver):
                    assert rc==0
                    positive_udp(capture,u,receiver,origin,token("general-udp-after-loss"),False)
            stop("ingress")
            assert not reachable(ingress) and udp_available(ingress)
            assert snapshot("general")==ga and execute("node-status") == ga_exit
            after = token("held-general-post")
            tcp_echo(held, after)
            assert capture.find("origin_tcp", before)[0][2] == capture.find("origin_tcp", after)[0][2]

        # Prove that the second scope does not alter a normally owned PAC session either;
        # no browser needs to be launched for this identity/byte comparison.
        stop("general")
        record=execute("browser-profile-save",body={"id":"same-rules","if_revision":None,"rules":[
            {"kind":"exact","domain":"synthetic.example.test","route":"proxy"}]})["profile"]
        active=execute("listener-start","--browser-profile","same-rules","--if-profile-revision",record["revision"])["local_listener"]
        body={"id":"same-rules","if_revision":record["revision"],"if_session":active["session"]}
        handoff=execute("browser-profile-handoff",body=body)
        op=execute("proxy-ingress-start","--port",ingress)["proxy_ingress"]
        assert execute("browser-profile-handoff",body={**body,"if_session":op["session"]},ok=False)["error"]=="listener_session_changed"
        assert execute("browser-profile-handoff",body=body) == handoff and snapshot("general")==active
        stop("ingress")
        assert execute("browser-profile-handoff",body=body) == handoff and snapshot("general")==active
        stop("general")
        assert not capture.find("fixture_error")
    assert not any(reachable(p) for p in [general,ingress,tcp_only,origin,upstream])
    assert all(udp_available(p) for p in [general,ingress,tcp_only,origin])
    return {"native_windows": True, "windows_version":platform.version(),
        "binary_sha256":sha(a.cli),"engine_sha256":sha(a.engine),
        "expected_mihomo":"1.19.35","synthetic_imported_source":True,"distinct_owned_sessions":True,
        "inherited_runtime_subscription_url_not_fetched":True,
        "general_same_reachable_destination_direct_tcp_udp":True,
        "proxy_ingress_same_reachable_destination_proxied_tcp_udp":True,
        "same_client_udp_source_reused_across_both_ports_and_orders":True,
        "tcp_upstream_refusal_no_direct_origin":True,"udp_upstream_refusal_no_direct_origin":True,
        "upstream_shutdown_neither_transport_falls_back":True,
        "udp_incompatible_node_rejects_not_direct":True,
        "held_general_stream_and_same_controller_survive_ingress_lifecycle":True,
        "general_browser_scope_and_pac_bytes_unchanged":True,
        "stale_or_other_scope_stop_rejected":True,"tcp_udp_ports_released":True,
        "system_proxy_drivers_and_existing_profile_untouched":True,
        "actual_app_capture_or_game_performance_tested":False}


def main():
    assert sys.platform == "win32" and __debug__, "requires native Windows and assertions"
    p=argparse.ArgumentParser(description=__doc__)
    for name in ("cli","engine","scratch"):
        p.add_argument("--"+name,type=lambda s:Path(s).resolve(strict=True),required=True)
    p.add_argument("--expected-engine-sha",required=True)
    p.add_argument("--proof",type=Path)
    a=p.parse_args()
    assert sha(a.engine) == a.expected_engine_sha
    v=subprocess.check_output([str(a.engine),"-v"],timeout=8,creationflags=FLAGS)
    assert b"v1.19.35" in v and b"windows" in v.lower()
    with tempfile.TemporaryDirectory(prefix="slyne-ingress-native-",dir=a.scratch) as tmp:
        root=Path(tmp).resolve(strict=True)
        result=scenarios(a,root)
    assert not root.exists()
    result["temporary_profile_removed"]=True
    body=json.dumps(result,indent=2)+"\n"
    if a.proof:
        a.proof.write_text(body,encoding="utf8")
    print(body)


if __name__ == "__main__":
    main()

