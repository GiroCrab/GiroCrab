//! Hybrid signature verification (Ed25519 + ML-DSA-65 / FIPS 204) for
//! `banking-policy.json` and `announcements.json`.
//!
//! Security invariants:
//! 1. At least one compiled-in Ed25519 public key (32 bytes raw, base64) MUST
//!    verify `ed25519_sig` (64 bytes).
//! 2. Once at least one valid ML-DSA-65 public key (1952 bytes raw, base64) is
//!    present in `mldsa65_pubkeys_b64`, `mldsa65_sig` (3309 bytes) MUST ALSO
//!    verify. A missing or invalid PQC signature is rejected (no downgrade to
//!    classical-only verification).
//! 3. While `mldsa65_pubkeys_b64` contains no valid ML-DSA-65 key (pre-activation
//!    transition), classical Ed25519 verification remains authoritative so
//!    existing `policy/*.json.sig` files keep working seamlessly.

use aws_lc_rs::signature::{ED25519, ML_DSA_65, UnparsedPublicKey};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

const ED25519_PUBKEY_LEN: usize = 32;
const ED25519_SIG_LEN: usize = 64;
const ML_DSA_65_PUBKEY_LEN: usize = 1952;
const ML_DSA_65_SIG_LEN: usize = 3309;

fn decode_fixed_keys(keys_b64: &[&str], expected_len: usize) -> Vec<Vec<u8>> {
    keys_b64
        .iter()
        .filter_map(|k| STANDARD.decode(k.trim()).ok())
        .filter(|b| b.len() == expected_len)
        .collect()
}

/// Verifies `payload` against a mandatory Ed25519 signature and (as soon as at
/// least one ML-DSA-65 public key is configured) a mandatory ML-DSA-65 signature.
pub fn verify_hybrid_policy(
    payload: &[u8],
    ed25519_sig: &[u8],
    ed25519_pubkeys_b64: &[&str],
    mldsa65_sig: Option<&[u8]>,
    mldsa65_pubkeys_b64: &[&str],
) -> bool {
    if ed25519_sig.len() != ED25519_SIG_LEN {
        return false;
    }
    let ed_keys = decode_fixed_keys(ed25519_pubkeys_b64, ED25519_PUBKEY_LEN);
    if ed_keys.is_empty() {
        return false;
    }
    let ed_ok = ed_keys.iter().any(|k| {
        UnparsedPublicKey::new(&ED25519, k)
            .verify(payload, ed25519_sig)
            .is_ok()
    });
    if !ed_ok {
        return false;
    }

    let pq_keys = decode_fixed_keys(mldsa65_pubkeys_b64, ML_DSA_65_PUBKEY_LEN);
    if pq_keys.is_empty() {
        return true;
    }

    let Some(pq_sig) = mldsa65_sig.filter(|s| s.len() == ML_DSA_65_SIG_LEN) else {
        return false;
    };
    pq_keys.iter().any(|k| {
        UnparsedPublicKey::new(&ML_DSA_65, k)
            .verify(payload, pq_sig)
            .is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _, ML_DSA_65_SIGNING, PqdsaKeyPair};

    fn gen_ed25519(msg: &[u8]) -> (String, Vec<u8>) {
        let kp = Ed25519KeyPair::generate().expect("ed25519 keygen");
        let pub_b64 = STANDARD.encode(kp.public_key().as_ref());
        let sig = kp.sign(msg).as_ref().to_vec();
        (pub_b64, sig)
    }

    fn gen_mldsa65(msg: &[u8]) -> (String, Vec<u8>) {
        let kp = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).expect("ml-dsa-65 keygen");
        let pub_b64 = STANDARD.encode(kp.public_key().as_ref());
        let mut sig = vec![0u8; ML_DSA_65_SIG_LEN];
        let len = kp.sign(msg, &mut sig).expect("ml-dsa-65 sign");
        sig.truncate(len);
        (pub_b64, sig)
    }

    #[test]
    fn classical_mode_verifies_ed25519_until_pqc_key_is_configured() {
        let payload = br#"{"schema":1,"sequence":1,"rules":[]}"#;
        let (ed_pub, ed_sig) = gen_ed25519(payload);

        assert!(verify_hybrid_policy(
            payload,
            &ed_sig,
            &[ed_pub.as_str(), "not-a-valid-placeholder"],
            None,
            &["placeholder-ignored"],
        ));
    }

    #[test]
    fn hybrid_mode_requires_both_ed25519_and_mldsa65_and_blocks_downgrade() {
        let payload = br#"{"schema":1,"sequence":42,"rules":[]}"#;
        let (ed_pub, ed_sig) = gen_ed25519(payload);
        let (pq_pub, pq_sig) = gen_mldsa65(payload);

        assert!(verify_hybrid_policy(
            payload,
            &ed_sig,
            &[ed_pub.as_str()],
            Some(&pq_sig),
            &[pq_pub.as_str()],
        ));

        // Downgrade attempt: valid Ed25519, missing ML-DSA-65 signature -> rejected
        assert!(!verify_hybrid_policy(
            payload,
            &ed_sig,
            &[ed_pub.as_str()],
            None,
            &[pq_pub.as_str()],
        ));

        // Tampered ML-DSA-65 signature -> rejected
        let mut bad_pq = pq_sig.clone();
        bad_pq[0] ^= 0x01;
        assert!(!verify_hybrid_policy(
            payload,
            &ed_sig,
            &[ed_pub.as_str()],
            Some(&bad_pq),
            &[pq_pub.as_str()],
        ));

        // Tampered Ed25519 signature with valid ML-DSA-65 -> rejected
        let mut bad_ed = ed_sig.clone();
        bad_ed[0] ^= 0x01;
        assert!(!verify_hybrid_policy(
            payload,
            &bad_ed,
            &[ed_pub.as_str()],
            Some(&pq_sig),
            &[pq_pub.as_str()],
        ));
    }
}
