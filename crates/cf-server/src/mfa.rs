//! Authenticator-app codes (TOTP) and one-time recovery codes.

use std::collections::HashMap;
use std::sync::Mutex;

use anyhow::Result;
use rand::Rng;
use rusqlite::{Connection, params};
use totp_rs::{Algorithm, TOTP};

use crate::auth::{hash_password, verify_password};
use crate::db::now_ms;

pub fn new_secret() -> Vec<u8> {
    let mut b = vec![0u8; 20];
    rand::thread_rng().fill(&mut b[..]);
    b
}

pub fn totp(secret: Vec<u8>, account: &str, issuer: &str) -> Result<TOTP> {
    let account = account.replace(':', "");
    TOTP::new(
        Algorithm::SHA1,
        6,
        1,
        30,
        secret,
        Some(issuer.replace(':', "")),
        account,
    )
    .map_err(|e| anyhow::anyhow!("totp: {e}"))
}

/// Remembers the last accepted step per user so a code can't be replayed.
static LAST_STEP: Mutex<Option<HashMap<i64, u64>>> = Mutex::new(None);

/// Checks a 6-digit code against the secret (±1 step) and refuses reuse of an accepted step.
pub fn check_code(user_id: i64, secret_hex: &str, code: &str) -> bool {
    let code: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
    if code.len() != 6 {
        return false;
    }
    let Ok(secret) = hex::decode(secret_hex) else {
        return false;
    };
    let Ok(t) = totp(secret, "x", "CloudForm") else {
        return false;
    };
    let now = (now_ms() / 1000) as u64;
    for skew in [0i64, -1, 1] {
        let at = (now as i64 + skew * 30) as u64;
        if t.generate(at) == code {
            let step = at / 30;
            let mut g = LAST_STEP.lock().unwrap_or_else(|p| p.into_inner());
            let m = g.get_or_insert_with(HashMap::new);
            if m.get(&user_id).is_some_and(|&s| s >= step) {
                return false;
            }
            m.insert(user_id, step);
            return true;
        }
    }
    false
}

const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// Replaces the user's recovery codes with 10 fresh ones and returns them (shown once).
pub fn regenerate_recovery_codes(c: &Connection, user_id: i64) -> Result<Vec<String>> {
    let mut rng = rand::thread_rng();
    let codes: Vec<String> = (0..10)
        .map(|_| {
            let s: String = (0..8)
                .map(|_| CODE_ALPHABET[rng.gen_range(0..CODE_ALPHABET.len())] as char)
                .collect();
            format!("{}-{}", &s[..4], &s[4..])
        })
        .collect();
    c.execute("DELETE FROM recovery_codes WHERE user_id = ?1", [user_id])?;
    for code in &codes {
        c.execute(
            "INSERT INTO recovery_codes(user_id, code_hash) VALUES (?1, ?2)",
            params![user_id, hash_password(&normalize(code))?],
        )?;
    }
    Ok(codes)
}

fn normalize(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// Uses up a recovery code if it matches one.
pub fn use_recovery_code(c: &Connection, user_id: i64, code: &str) -> Result<bool> {
    let code = normalize(code);
    if code.len() != 8 {
        return Ok(false);
    }
    let mut st = c.prepare(
        "SELECT id, code_hash FROM recovery_codes WHERE user_id = ?1 AND used_at IS NULL",
    )?;
    let rows: Vec<(i64, String)> = st
        .query_map([user_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (id, h) in rows {
        if verify_password(&h, &code) {
            c.execute(
                "UPDATE recovery_codes SET used_at = ?2 WHERE id = ?1",
                params![id, now_ms()],
            )?;
            return Ok(true);
        }
    }
    Ok(false)
}

/// QR code of `data` as an SVG document.
pub fn qr_svg(data: &str) -> String {
    use qrcode::render::svg;
    match qrcode::QrCode::new(data.as_bytes()) {
        Ok(code) => code
            .render::<svg::Color>()
            .min_dimensions(240, 240)
            .dark_color(svg::Color("#000000"))
            .light_color(svg::Color("#ffffff"))
            .quiet_zone(true)
            .build(),
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totp_accepts_current_code_once() {
        let secret = new_secret();
        let t = totp(secret.clone(), "alice", "CloudForm").unwrap();
        let code = t.generate((now_ms() / 1000) as u64);
        let hexs = hex::encode(&secret);
        assert!(check_code(7, &hexs, &code));
        assert!(!check_code(7, &hexs, &code), "replay must fail");
        assert!(
            !check_code(8, &hexs, "000000") || t.generate((now_ms() / 1000) as u64) == "000000"
        );
        assert!(t.get_url().starts_with("otpauth://totp/"));
    }

    #[test]
    fn recovery_codes_work_once() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE recovery_codes (id INTEGER PRIMARY KEY, user_id INTEGER, code_hash TEXT, used_at INTEGER);")
            .unwrap();
        let codes = regenerate_recovery_codes(&c, 1).unwrap();
        assert_eq!(codes.len(), 10);
        assert!(use_recovery_code(&c, 1, &codes[3].to_lowercase()).unwrap());
        assert!(!use_recovery_code(&c, 1, &codes[3]).unwrap());
        assert!(!use_recovery_code(&c, 1, "AAAA-AAAA").unwrap());
    }
}
