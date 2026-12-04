//! ML-DSA-65 (FIPS 204) helper for signed policies.
//!
//! Commands:
//!   keygen             -> writes `<base64-pkcs8-privkey> <base64-raw-pubkey>` to stdout (keep private)
//!   pubkey < private-key.b64 -> prints `<base64-raw-pubkey>`
//!   sign <in.json> <out.mldsa65.sig> < private-key.b64
//!   verify <b64-pub[,pub...]> <in.json> <in.mldsa65.sig>
//!   validkeys <b64-pub>...

use std::env;
use std::fs;
use std::io::{self, Read};
use std::process::ExitCode;

use aws_lc_rs::signature::{
    KeyPair as _, ML_DSA_65, ML_DSA_65_SIGNING, PqdsaKeyPair, UnparsedPublicKey,
};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

const ML_DSA_65_PUBKEY_LEN: usize = 1952;
const ML_DSA_65_SIG_LEN: usize = 3309;

fn die(msg: &str) -> ExitCode {
    eprintln!("policy_pqc_tool: {msg}");
    ExitCode::from(1)
}

fn load_kp() -> Result<PqdsaKeyPair, String> {
    let mut b64_pkcs8 = String::new();
    io::stdin()
        .lock()
        .read_to_string(&mut b64_pkcs8)
        .map_err(|e| format!("cannot read private key from stdin: {e}"))?;
    let der = STANDARD
        .decode(b64_pkcs8.trim())
        .map_err(|e| format!("invalid base64 private key: {e}"))?;
    PqdsaKeyPair::from_pkcs8(&ML_DSA_65_SIGNING, &der)
        .map_err(|e| format!("invalid ML-DSA-65 PKCS#8 key: {e}"))
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match (args.first().map(String::as_str), args.len()) {
        (Some("keygen"), 1) => {
            let Ok(kp) = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING) else {
                return die("ML-DSA-65 key generation failed");
            };
            let Ok(pkcs8) = kp.to_pkcs8v1() else {
                return die("ML-DSA-65 PKCS#8 export failed");
            };
            let priv_b64 = STANDARD.encode(pkcs8.as_ref());
            let pub_b64 = STANDARD.encode(kp.public_key().as_ref());
            println!("{priv_b64} {pub_b64}");
            ExitCode::SUCCESS
        }
        (Some("pubkey"), 1) => match load_kp() {
            Ok(kp) => {
                println!("{}", STANDARD.encode(kp.public_key().as_ref()));
                ExitCode::SUCCESS
            }
            Err(e) => die(&e),
        },
        (Some("sign"), 3) => {
            let kp = match load_kp() {
                Ok(k) => k,
                Err(e) => return die(&e),
            };
            let Ok(payload) = fs::read(&args[1]) else {
                return die(&format!("cannot read {}", args[1]));
            };
            let mut sig = vec![0u8; ML_DSA_65_SIG_LEN];
            let Ok(len) = kp.sign(&payload, &mut sig) else {
                return die("ML-DSA-65 signing failed");
            };
            sig.truncate(len);
            if UnparsedPublicKey::new(&ML_DSA_65, kp.public_key().as_ref())
                .verify(&payload, &sig)
                .is_err()
            {
                return die("ML-DSA-65 self-verification failed");
            }
            if let Err(e) = fs::write(&args[2], &sig) {
                return die(&format!("cannot write {}: {e}", args[2]));
            }
            ExitCode::SUCCESS
        }
        (Some("verify"), 4) => {
            let keys: Vec<Vec<u8>> = args[1]
                .split(',')
                .filter_map(|k| STANDARD.decode(k.trim()).ok())
                .filter(|b| b.len() == ML_DSA_65_PUBKEY_LEN)
                .collect();
            if keys.is_empty() {
                return die("no valid ML-DSA-65 public key given");
            }
            let Ok(payload) = fs::read(&args[2]) else {
                return die(&format!("cannot read {}", args[2]));
            };
            let Ok(sig) = fs::read(&args[3]) else {
                return die(&format!("cannot read {}", args[3]));
            };
            if sig.len() != ML_DSA_65_SIG_LEN {
                return die("INVALID ML-DSA-65 signature length");
            }
            let ok = keys.iter().any(|k| {
                UnparsedPublicKey::new(&ML_DSA_65, k)
                    .verify(&payload, &sig)
                    .is_ok()
            });
            if !ok {
                return die(&format!("INVALID ML-DSA-65 signature for {}", args[2]));
            }
            println!("ok");
            ExitCode::SUCCESS
        }
        (Some("validkeys"), _) => {
            for k in args.iter().skip(1) {
                if let Ok(b) = STANDARD.decode(k.trim())
                    && b.len() == ML_DSA_65_PUBKEY_LEN
                {
                    println!("{}", k.trim());
                }
            }
            ExitCode::SUCCESS
        }
        _ => die(
            "usage: keygen | pubkey | sign <json> <sig> (both read the base64 private key from stdin) | verify <keys> <json> <sig> | validkeys <key...>",
        ),
    }
}
