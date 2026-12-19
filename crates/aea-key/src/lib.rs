// SPDX-License-Identifier: MIT
// Copyright (c) 2026 akshaynexus and OneiOS contributors
// From OneiOS tools/oneios-tool/crates/oneios-image/src/aea_decrypt.rs (commit 7a16b4b), MIT License.

//! The archive key of an IPSW's AEA images: sealed by HPKE (RFC 9180: DHKEM(P-256, HKDF-SHA256),
//! HKDF-SHA256, AES-256-GCM) in the archive's `fcs-response`, opened with the P-256 key that the
//! archive's key URL serves.

/// The archive key, sealed by HPKE in the archive's `fcs-response`, opened with the key service's P-256 key.
pub fn unwrap_key(pem: &str, fcs_response: &[u8]) -> Result<[u8; 32], String> {
    use base64::Engine;
    use hpke::{aead::AesGcm256, kdf::HkdfSha256, kem::DhP256HkdfSha256, Deserializable, Kem, OpModeR};
    use p256::pkcs8::DecodePrivateKey;
    let answer: serde_json::Value =
        serde_json::from_slice(fcs_response).map_err(|e| format!("the fcs-response field is not JSON: {e}"))?;
    let field = |name: &str| -> Result<Vec<u8>, String> {
        let text =
            answer.get(name).and_then(|v| v.as_str()).ok_or_else(|| format!("the fcs-response field has no {name}"))?;
        base64::engine::general_purpose::STANDARD
            .decode(text.trim())
            .map_err(|e| format!("the fcs-response's {name} is not base64: {e}"))
    };
    let (enc, wrapped) = (field("enc-request")?, field("wrapped-key")?);
    let secret = p256::SecretKey::from_pkcs8_pem(pem.trim())
        .or_else(|_| p256::SecretKey::from_sec1_pem(pem.trim()))
        .map_err(|e| format!("the key service's answer is not a P-256 private key in PEM: {e}"))?;
    let sk = <DhP256HkdfSha256 as Kem>::PrivateKey::from_bytes(&secret.to_bytes())
        .map_err(|e| format!("the P-256 key: {e:?}"))?;
    let encapped = <DhP256HkdfSha256 as Kem>::EncappedKey::from_bytes(&enc)
        .map_err(|e| format!("the enc-request is not a P-256 point: {e:?}"))?;
    let key = hpke::single_shot_open::<AesGcm256, HkdfSha256, DhP256HkdfSha256>(
        &OpModeR::Base,
        &sk,
        &encapped,
        b"",
        &wrapped,
        b"",
    )
    .map_err(|_| {
        "the key service's key does not open this archive's wrapped key (HPKE): it is not this archive's key"
            .to_string()
    })?;
    key.as_slice().try_into().map_err(|_| format!("the unwrapped archive key has {} bytes, not 32", key.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_json() {
        assert!(unwrap_key("", b"not json").unwrap_err().contains("not JSON"));
    }

    #[test]
    fn rejects_missing_fields() {
        assert!(unwrap_key("", b"{}").unwrap_err().contains("enc-request"));
    }
}
