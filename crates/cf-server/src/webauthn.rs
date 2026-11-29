//! Minimal WebAuthn relying party for passkeys as a second factor.
//! Supports ES256, EdDSA and RS256 (Windows Hello). Attestation is not verified ("none").

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use ciborium::value::Value;
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};

pub fn b64(b: &[u8]) -> String {
    B64.encode(b)
}

fn unb64(s: &str) -> Result<Vec<u8>> {
    let s = s.trim_end_matches('=');
    B64.decode(s)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(s))
        .context("bad base64url")
}

pub fn creation_options(
    challenge: &[u8],
    rp_id: &str,
    user_id: i64,
    username: &str,
    display: &str,
    exclude: &[String],
) -> Json {
    json!({ "publicKey": {
        "challenge": b64(challenge),
        "rp": { "id": rp_id, "name": "Cloudform" },
        "user": { "id": b64(&user_id.to_be_bytes()), "name": username, "displayName": display },
        "pubKeyCredParams": [
            { "type": "public-key", "alg": -7 },
            { "type": "public-key", "alg": -8 },
            { "type": "public-key", "alg": -257 }
        ],
        "timeout": 120000,
        "attestation": "none",
        "authenticatorSelection": { "residentKey": "preferred", "userVerification": "preferred" },
        "excludeCredentials": exclude.iter().map(|id| json!({ "type": "public-key", "id": id })).collect::<Vec<_>>()
    }})
}

pub fn request_options(challenge: &[u8], rp_id: &str, allow: &[String]) -> Json {
    json!({ "publicKey": {
        "challenge": b64(challenge),
        "rpId": rp_id,
        "timeout": 120000,
        "userVerification": "preferred",
        "allowCredentials": allow.iter().map(|id| json!({ "type": "public-key", "id": id })).collect::<Vec<_>>()
    }})
}

pub struct NewCredential {
    pub id: String,
    pub cose_key: Vec<u8>,
    pub alg: i64,
    pub sign_count: u32,
}

fn client_data(cred: &Json, ty: &str, challenge: &[u8], origin: &str) -> Result<Vec<u8>> {
    let raw = unb64(
        cred["response"]["clientDataJSON"]
            .as_str()
            .context("clientDataJSON")?,
    )?;
    let cd: Json = serde_json::from_slice(&raw).context("clientDataJSON json")?;
    if cd["type"] != ty {
        bail!("wrong ceremony type");
    }
    let got = unb64(cd["challenge"].as_str().context("challenge")?)?;
    if got != challenge {
        bail!("challenge mismatch");
    }
    if cd["origin"].as_str() != Some(origin) {
        bail!("origin mismatch: {:?} vs {origin}", cd["origin"]);
    }
    Ok(raw)
}

fn check_rp(auth_data: &[u8], rp_id: &str) -> Result<u8> {
    if auth_data.len() < 37 {
        bail!("authenticator data too short");
    }
    if auth_data[..32] != Sha256::digest(rp_id.as_bytes())[..] {
        bail!("rp id mismatch");
    }
    let flags = auth_data[32];
    if flags & 0x01 == 0 {
        bail!("user not present");
    }
    Ok(flags)
}

pub fn finish_registration(
    cred: &Json,
    challenge: &[u8],
    origin: &str,
    rp_id: &str,
) -> Result<NewCredential> {
    client_data(cred, "webauthn.create", challenge, origin)?;
    let att = unb64(
        cred["response"]["attestationObject"]
            .as_str()
            .context("attestationObject")?,
    )?;
    let v: Value = ciborium::de::from_reader(&att[..]).context("attestation cbor")?;
    let auth_data = map_get(&v, "authData")
        .and_then(|a| a.as_bytes())
        .context("authData")?
        .clone();
    let flags = check_rp(&auth_data, rp_id)?;
    if flags & 0x40 == 0 {
        bail!("no credential data");
    }
    let sign_count = u32::from_be_bytes(auth_data[33..37].try_into()?);
    let rest = &auth_data[37..];
    if rest.len() < 18 {
        bail!("credential data too short");
    }
    let id_len = u16::from_be_bytes([rest[16], rest[17]]) as usize;
    let cred_id = rest.get(18..18 + id_len).context("credential id")?;
    let key_bytes = &rest[18 + id_len..];
    let mut cursor = std::io::Cursor::new(key_bytes);
    let key: Value = ciborium::de::from_reader(&mut cursor).context("cose key")?;
    let used = cursor.position() as usize;
    let alg = cose_int(&key, 3).context("alg")?;
    // Validate the key parses now, so a broken one can't be stored.
    verify_with(&key_bytes[..used], alg, b"probe", &[]).ok();
    parse_key(&key, alg)?;
    Ok(NewCredential {
        id: b64(cred_id),
        cose_key: key_bytes[..used].to_vec(),
        alg,
        sign_count,
    })
}

/// Verifies an assertion; returns the new signature counter.
pub fn verify_assertion(
    cred: &Json,
    challenge: &[u8],
    origin: &str,
    rp_id: &str,
    cose_key: &[u8],
    alg: i64,
    stored_count: u32,
) -> Result<u32> {
    let raw_cd = client_data(cred, "webauthn.get", challenge, origin)?;
    let auth_data = unb64(
        cred["response"]["authenticatorData"]
            .as_str()
            .context("authenticatorData")?,
    )?;
    check_rp(&auth_data, rp_id)?;
    let sig = unb64(
        cred["response"]["signature"]
            .as_str()
            .context("signature")?,
    )?;
    let mut signed = auth_data.clone();
    signed.extend_from_slice(&Sha256::digest(&raw_cd));
    verify_with(cose_key, alg, &signed, &sig)?;
    let count = u32::from_be_bytes(auth_data[33..37].try_into()?);
    if stored_count > 0 && count > 0 && count <= stored_count {
        bail!("signature counter went backwards (cloned authenticator?)");
    }
    Ok(count)
}

pub fn credential_id(cred: &Json) -> Option<String> {
    let raw = cred["rawId"].as_str().or(cred["id"].as_str())?;
    unb64(raw).ok().map(|b| b64(&b))
}

enum Key {
    Es256(p256::ecdsa::VerifyingKey),
    EdDsa(ed25519_dalek::VerifyingKey),
    Rs256(rsa::RsaPublicKey),
}

fn parse_key(key: &Value, alg: i64) -> Result<Key> {
    match alg {
        -7 => {
            let x = cose_bytes(key, -2).context("x")?;
            let y = cose_bytes(key, -3).context("y")?;
            let mut sec1 = vec![0x04];
            sec1.extend_from_slice(&x);
            sec1.extend_from_slice(&y);
            Ok(Key::Es256(p256::ecdsa::VerifyingKey::from_sec1_bytes(
                &sec1,
            )?))
        }
        -8 => {
            let x: [u8; 32] = cose_bytes(key, -2)
                .context("x")?
                .try_into()
                .map_err(|_| anyhow::anyhow!("ed25519 key size"))?;
            Ok(Key::EdDsa(ed25519_dalek::VerifyingKey::from_bytes(&x)?))
        }
        -257 => {
            let n = cose_bytes(key, -1).context("n")?;
            let e = cose_bytes(key, -2).context("e")?;
            Ok(Key::Rs256(rsa::RsaPublicKey::new(
                rsa::BigUint::from_bytes_be(&n),
                rsa::BigUint::from_bytes_be(&e),
            )?))
        }
        _ => bail!("unsupported algorithm {alg}"),
    }
}

fn verify_with(cose_key: &[u8], alg: i64, msg: &[u8], sig: &[u8]) -> Result<()> {
    let key: Value = ciborium::de::from_reader(cose_key).context("cose key")?;
    match parse_key(&key, alg)? {
        Key::Es256(k) => {
            use p256::ecdsa::signature::Verifier;
            let s = p256::ecdsa::Signature::from_der(sig)?;
            k.verify(msg, &s)?;
        }
        Key::EdDsa(k) => {
            let s = ed25519_dalek::Signature::from_slice(sig)?;
            k.verify_strict(msg, &s)?;
        }
        Key::Rs256(k) => {
            use rsa::signature::Verifier;
            let vk = rsa::pkcs1v15::VerifyingKey::<Sha256>::new(k);
            let s = rsa::pkcs1v15::Signature::try_from(sig)?;
            vk.verify(msg, &s)?;
        }
    }
    Ok(())
}

fn map_get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.as_map()?
        .iter()
        .find(|(k, _)| k.as_text() == Some(key))
        .map(|(_, v)| v)
}

fn cose_get(v: &Value, key: i64) -> Option<&Value> {
    v.as_map()?
        .iter()
        .find(|(k, _)| k.as_integer().map(i128::from) == Some(key as i128))
        .map(|(_, v)| v)
}

fn cose_int(v: &Value, key: i64) -> Option<i64> {
    cose_get(v, key)?.as_integer().map(|i| i128::from(i) as i64)
}

fn cose_bytes(v: &Value, key: i64) -> Option<Vec<u8>> {
    cose_get(v, key)?.as_bytes().cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::{SigningKey, signature::Signer};

    fn cbor(v: &Value) -> Vec<u8> {
        let mut out = vec![];
        ciborium::ser::into_writer(v, &mut out).unwrap();
        out
    }

    /// Full ES256 register + assert round trip with a software authenticator.
    #[test]
    fn es256_roundtrip() {
        let rp = "photos.example.com";
        let origin = "https://photos.example.com";
        let sk = SigningKey::from_bytes(&[7u8; 32].into()).unwrap();
        let pt = sk.verifying_key().to_encoded_point(false);
        let cose = Value::Map(vec![
            (Value::Integer(1.into()), Value::Integer(2.into())),
            (Value::Integer(3.into()), Value::Integer((-7).into())),
            (Value::Integer((-1).into()), Value::Integer(1.into())),
            (
                Value::Integer((-2).into()),
                Value::Bytes(pt.x().unwrap().to_vec()),
            ),
            (
                Value::Integer((-3).into()),
                Value::Bytes(pt.y().unwrap().to_vec()),
            ),
        ]);
        let cred_id = b"cred-1".to_vec();
        let mut auth = Sha256::digest(rp.as_bytes()).to_vec();
        auth.push(0x41);
        auth.extend_from_slice(&0u32.to_be_bytes());
        auth.extend_from_slice(&[0u8; 16]);
        auth.extend_from_slice(&(cred_id.len() as u16).to_be_bytes());
        auth.extend_from_slice(&cred_id);
        auth.extend_from_slice(&cbor(&cose));
        let att = Value::Map(vec![
            (Value::Text("fmt".into()), Value::Text("none".into())),
            (Value::Text("attStmt".into()), Value::Map(vec![])),
            (Value::Text("authData".into()), Value::Bytes(auth)),
        ]);
        let ch = [9u8; 32];
        let cd =
            json!({"type": "webauthn.create", "challenge": b64(&ch), "origin": origin}).to_string();
        let reg = json!({"id": b64(&cred_id), "rawId": b64(&cred_id), "type": "public-key",
            "response": {"clientDataJSON": b64(cd.as_bytes()), "attestationObject": b64(&cbor(&att))}});
        let nc = finish_registration(&reg, &ch, origin, rp).unwrap();
        assert_eq!(nc.alg, -7);
        assert_eq!(credential_id(&reg).unwrap(), nc.id);

        let ch2 = [3u8; 32];
        let cd2 =
            json!({"type": "webauthn.get", "challenge": b64(&ch2), "origin": origin}).to_string();
        let mut ad = Sha256::digest(rp.as_bytes()).to_vec();
        ad.push(0x01);
        ad.extend_from_slice(&5u32.to_be_bytes());
        let mut signed = ad.clone();
        signed.extend_from_slice(&Sha256::digest(cd2.as_bytes()));
        let sig: p256::ecdsa::Signature = sk.sign(&signed);
        let asr = json!({"id": nc.id, "rawId": nc.id, "response": {
            "clientDataJSON": b64(cd2.as_bytes()), "authenticatorData": b64(&ad), "signature": b64(sig.to_der().as_bytes())}});
        assert_eq!(
            verify_assertion(&asr, &ch2, origin, rp, &nc.cose_key, nc.alg, 0).unwrap(),
            5
        );
        assert!(
            verify_assertion(
                &asr,
                &ch2,
                "https://evil.example",
                rp,
                &nc.cose_key,
                nc.alg,
                0
            )
            .is_err()
        );
        assert!(verify_assertion(&asr, &ch2, origin, rp, &nc.cose_key, nc.alg, 9).is_err());
    }
}
