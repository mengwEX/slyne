"""Build a dedicated Linux developer acceptance executable for native GUI -> real local HTTPS.
Usage: python3 tests/build_provider_gui_fixture.py /new/private/temporary/directory
Requires Cargo (same toolchain/locked offline cache) and OpenSSL. Never run on a user's actual system
for acceptance or use/distribute this binary as the product. This script does not edit the checkout.
"""
import json
from pathlib import Path
import os
import shutil
import subprocess
import sys
import tempfile

def main():
    if len(sys.argv)!=2:
        raise SystemExit("supply a NEW, empty, private test directory")
    base=Path(sys.argv[1]).resolve()
    base.mkdir(mode=0o700,parents=False,exist_ok=False)
    root=Path(__file__).resolve().parents[1]
    work=base/"isolated-build"
    work.mkdir(mode=0o700)
    (work/"desktop").mkdir()
    for name in ["Cargo.toml","Cargo.lock","relay.example.toml","desktop/Cargo.toml"]:
        shutil.copyfile(root/name,work/name)
    shutil.copytree(root/"src",work/"src")
    def ssl(*args): subprocess.run(["openssl", *map(str,args)],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,check=True)
    cert=base/"fixture-ca.pem"; server=base/"server.pem"; key=base/"server-key.pem"
    with tempfile.TemporaryDirectory(dir=base) as t:
        t=Path(t); ca_key=t/"private-ca-key"; csr=t/"temporary.csr"; ext=t/"ext"
        ssl("req","-new","-x509","-nodes","-newkey","rsa:2048","-sha256","-days","2",
            "-subj","/CN=Slyne ephemeral test issuer","-addext","basicConstraints=critical,CA:TRUE",
            "-addext","keyUsage=critical,keyCertSign","-keyout",ca_key,"-out",cert)
        ssl("req","-new","-nodes","-newkey","rsa:2048","-subj","/CN=127.0.0.1","-keyout",key,"-out",csr)
        ext.write_text("basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1\n")
        ssl("x509","-req","-in",csr,"-CA",cert,"-CAkey",ca_key,"-CAserial",t/"serial","-CAcreateserial","-days","1","-sha256","-extfile",ext,"-out",server)
    key.chmod(0o600)
    shutil.copyfile(cert,work/"fixture-public-ca.pem")
    def insert(file,anchor,new):
        s=file.read_text()
        if s.count(anchor)!=1: raise SystemExit(f"test seam changed in {file.name}; refusing to build an ambiguous fixture")
        file.write_text(s.replace(anchor,new))
    config=work/"src/config.rs"
    # Fully verify TLS, but trust exactly the short-lived fixture CA, no built-in roots or bootstrap proxy.
    insert(config,"    Ok(builder)",'''    anyhow::ensure!(bootstrap_proxy.is_none(), "fixture_allows_no_download_proxy");
    let ca=reqwest::Certificate::from_pem(include_bytes!("../fixture-public-ca.pem"))?;
    Ok(builder.tls_built_in_root_certs(false).add_root_certificate(ca))''')
    anchor='let url = reqwest::Url::parse(url).map_err(|_| anyhow::anyhow!("invalid_provider_url"))?;'
    insert(config,anchor,anchor+'\n    anyhow::ensure!(url.host_str()==Some("127.0.0.1"), "fixture_only_allows_ipv4_loopback");')
    main_rs=work/"src/main.rs"
    insert(main_rs,'    let args = Args::parse();','''    let args = Args::parse();
    if args.config.is_none() || !matches!(args.cmd, Cmd::Desktop { .. }) {
        eprintln!("test-only companion; explicit desktop test profile required");
        std::process::exit(2);
    }''')
    env=dict(os.environ,CARGO_TARGET_DIR=str(work/"isolated-target"))
    subprocess.run(["cargo","build","--offline","--locked","--quiet"],cwd=work,env=env,check=True)
    exe=base/"slyne-loopback-provider-acceptance-only"
    shutil.copy2(work/"isolated-target/debug/relay-rs",exe)
    print(json.dumps({"production":False,"endpoint":"127.0.0.1","companion":str(exe),"server_cert":str(server),"server_key":str(key),"ca":str(cert)}))

if __name__=="__main__":
    main()
