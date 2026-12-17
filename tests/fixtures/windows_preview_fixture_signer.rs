// Test helper only. Uses a new ephemeral key per invocation; never writes private key bytes.
use ring::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use std::{env, fs, io::Write, path::Path};

fn main() {
    let args: Vec<_> = env::args_os().skip(1).collect();
    assert!(!args.is_empty() && args.len() % 2 == 0);
    let bytes = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let key = Ed25519KeyPair::from_pkcs8(bytes.as_ref()).unwrap();
    drop(bytes);
    for pair in args.chunks_exact(2) {
        let doc = Path::new(&pair[0]);
        let sig = Path::new(&pair[1]);
        assert!(doc.is_absolute() && sig.is_absolute() && fs::metadata(doc).unwrap().len() <= 64 * 1024);
        let bytes = fs::read(doc).unwrap();
        let signature = key.sign(&bytes);
        let mut file = fs::OpenOptions::new().write(true).create_new(true).open(sig).unwrap();
        file.write_all(signature.as_ref()).unwrap();
    }
    let hex: String = key.public_key().as_ref().iter().map(|b| format!("{b:02x}")).collect();
    println!("{hex}");
}
