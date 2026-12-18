//! Pure-Rust Fernet decryption for v1 secret migration.
//! Supports AES-128-CBC + PKCS#7 + HMAC-SHA256 without pulling in extra crates.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

type HmacSha256 = Hmac<Sha256>;

const SBOX: [u8; 256] = [
    0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7, 0xab, 0x76,
    0xca, 0x82, 0xc9, 0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf, 0x9c, 0xa4, 0x72, 0xc0,
    0xb7, 0xfd, 0x93, 0x26, 0x36, 0x3f, 0xf7, 0xcc, 0x34, 0xa5, 0xe5, 0xf1, 0x71, 0xd8, 0x31, 0x15,
    0x04, 0xc7, 0x23, 0xc3, 0x18, 0x96, 0x05, 0x9a, 0x07, 0x12, 0x80, 0xe2, 0xeb, 0x27, 0xb2, 0x75,
    0x09, 0x83, 0x2c, 0x1a, 0x1b, 0x6e, 0x5a, 0xa0, 0x52, 0x3b, 0xd6, 0xb3, 0x29, 0xe3, 0x2f, 0x84,
    0x53, 0xd1, 0x00, 0xed, 0x20, 0xfc, 0xb1, 0x5b, 0x6a, 0xcb, 0xbe, 0x39, 0x4a, 0x4c, 0x58, 0xcf,
    0xd0, 0xef, 0xaa, 0xfb, 0x43, 0x4d, 0x33, 0x85, 0x45, 0xf9, 0x02, 0x7f, 0x50, 0x3c, 0x9f, 0xa8,
    0x51, 0xa3, 0x40, 0x8f, 0x92, 0x9d, 0x38, 0xf5, 0xbc, 0xb6, 0xda, 0x21, 0x10, 0xff, 0xf3, 0xd2,
    0xcd, 0x0c, 0x13, 0xec, 0x5f, 0x97, 0x44, 0x17, 0xc4, 0xa7, 0x7e, 0x3d, 0x64, 0x5d, 0x19, 0x73,
    0x60, 0x81, 0x4f, 0xdc, 0x22, 0x2a, 0x90, 0x88, 0x46, 0xee, 0xb8, 0x14, 0xde, 0x5e, 0x0b, 0xdb,
    0xe0, 0x32, 0x3a, 0x0a, 0x49, 0x06, 0x24, 0x5c, 0xc2, 0xd3, 0xac, 0x62, 0x91, 0x95, 0xe4, 0x79,
    0xe7, 0xc8, 0x37, 0x6d, 0x8d, 0xd5, 0x4e, 0xa9, 0x6c, 0x56, 0xf4, 0xea, 0x65, 0x7a, 0xae, 0x08,
    0xba, 0x78, 0x25, 0x2e, 0x1c, 0xa6, 0xb4, 0xc6, 0xe8, 0xdd, 0x74, 0x1f, 0x4b, 0xbd, 0x8b, 0x8a,
    0x70, 0x3e, 0xb5, 0x66, 0x48, 0x03, 0xf6, 0x0e, 0x61, 0x35, 0x57, 0xb9, 0x86, 0xc1, 0x1d, 0x9e,
    0xe1, 0xf8, 0x98, 0x11, 0x69, 0xd9, 0x8e, 0x94, 0x9b, 0x1e, 0x87, 0xe9, 0xce, 0x55, 0x28, 0xdf,
    0x8c, 0xa1, 0x89, 0x0d, 0xbf, 0xe6, 0x42, 0x68, 0x41, 0x99, 0x2d, 0x0f, 0xb0, 0x54, 0xbb, 0x16,
];

const INV_SBOX: [u8; 256] = [
    0x52, 0x09, 0x6a, 0xd5, 0x30, 0x36, 0xa5, 0x38, 0xbf, 0x40, 0xa3, 0x9e, 0x81, 0xf3, 0xd7, 0xfb,
    0x7c, 0xe3, 0x39, 0x82, 0x9b, 0x2f, 0xff, 0x87, 0x34, 0x8e, 0x43, 0x44, 0xc4, 0xde, 0xe9, 0xcb,
    0x54, 0x7b, 0x94, 0x32, 0xa6, 0xc2, 0x23, 0x3d, 0xee, 0x4c, 0x95, 0x0b, 0x42, 0xfa, 0xc3, 0x4e,
    0x08, 0x2e, 0xa1, 0x66, 0x28, 0xd9, 0x24, 0xb2, 0x76, 0x5b, 0xa2, 0x49, 0x6d, 0x8b, 0xd1, 0x25,
    0x72, 0xf8, 0xf6, 0x64, 0x86, 0x68, 0x98, 0x16, 0xd4, 0xa4, 0x5c, 0xcc, 0x5d, 0x65, 0xb6, 0x92,
    0x6c, 0x70, 0x48, 0x50, 0xfd, 0xed, 0xb9, 0xda, 0x5e, 0x15, 0x46, 0x57, 0xa7, 0x8d, 0x9d, 0x84,
    0x90, 0xd8, 0xab, 0x00, 0x8c, 0xbc, 0xd3, 0x0a, 0xf7, 0xe4, 0x58, 0x05, 0xb8, 0xb3, 0x45, 0x06,
    0xd0, 0x2c, 0x1e, 0x8f, 0xca, 0x3f, 0x0f, 0x02, 0xc1, 0xaf, 0xbd, 0x03, 0x01, 0x13, 0x8a, 0x6b,
    0x3a, 0x91, 0x11, 0x41, 0x4f, 0x67, 0xdc, 0xea, 0x97, 0xf2, 0xcf, 0xce, 0xf0, 0xb4, 0xe6, 0x73,
    0x96, 0xac, 0x74, 0x22, 0xe7, 0xad, 0x35, 0x85, 0xe2, 0xf9, 0x37, 0xe8, 0x1c, 0x75, 0xdf, 0x6e,
    0x47, 0xf1, 0x1a, 0x71, 0x1d, 0x29, 0xc5, 0x89, 0x6f, 0xb7, 0x62, 0x0e, 0xaa, 0x18, 0xbe, 0x1b,
    0xfc, 0x56, 0x3e, 0x4b, 0xc6, 0xd2, 0x79, 0x20, 0x9a, 0xdb, 0xc0, 0xfe, 0x78, 0xcd, 0x5a, 0xf4,
    0x1f, 0xdd, 0xa8, 0x33, 0x88, 0x07, 0xc7, 0x31, 0xb1, 0x12, 0x10, 0x59, 0x27, 0x80, 0xec, 0x5f,
    0x60, 0x51, 0x7f, 0xa9, 0x19, 0xb5, 0x4a, 0x0d, 0x2d, 0xe5, 0x7a, 0x9f, 0x93, 0xc9, 0x9c, 0xef,
    0xa0, 0xe0, 0x3b, 0x4d, 0xae, 0x2a, 0xf5, 0xb0, 0xc8, 0xeb, 0xbb, 0x3c, 0x83, 0x53, 0x99, 0x61,
    0x17, 0x2b, 0x04, 0x7e, 0xba, 0x77, 0xd6, 0x26, 0xe1, 0x69, 0x14, 0x63, 0x55, 0x21, 0x0c, 0x7d,
];

const RCON: [u8; 10] = [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1b, 0x36];

fn at(slice: &[u8], idx: usize) -> u8 {
    slice.get(idx).copied().unwrap_or(0)
}

fn put(slice: &mut [u8], idx: usize, value: u8) {
    if let Some(slot) = slice.get_mut(idx) {
        *slot = value;
    }
}

fn xtime(x: u8) -> u8 {
    let shifted = x << 1;
    if x & 0x80 != 0 {
        shifted ^ 0x1b
    } else {
        shifted
    }
}

fn gmul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    for _ in 0..8 {
        if b & 1 != 0 {
            p ^= a;
        }
        a = xtime(a);
        b >>= 1;
    }
    p
}

#[derive(Zeroize, ZeroizeOnDrop)]
pub(crate) struct Aes128 {
    round_keys: [[u8; 16]; 11],
}

impl Aes128 {
    pub(crate) fn new(key: &[u8; 16]) -> Self {
        let mut w = [0u8; 176];
        for (i, byte) in key.iter().enumerate() {
            put(&mut w, i, *byte);
        }
        // key expansion
        for i in 4..44usize {
            let base = i * 4;
            let prev = (i - 1) * 4;
            let mut temp = [
                at(&w, prev),
                at(&w, prev + 1),
                at(&w, prev + 2),
                at(&w, prev + 3),
            ];
            if i % 4 == 0 {
                temp = [
                    at(&SBOX, usize::from(at(&temp, 1))) ^ at(&RCON, i / 4 - 1),
                    at(&SBOX, usize::from(at(&temp, 2))),
                    at(&SBOX, usize::from(at(&temp, 3))),
                    at(&SBOX, usize::from(at(&temp, 0))),
                ];
            }
            let earlier = (i - 4) * 4;
            for j in 0..4 {
                let value = at(&w, earlier + j) ^ at(&temp, j);
                put(&mut w, base + j, value);
            }
        }
        let mut round_keys = [[0u8; 16]; 11];
        for (round, rk) in round_keys.iter_mut().enumerate() {
            for (j, slot) in rk.iter_mut().enumerate() {
                *slot = at(&w, round * 16 + j);
            }
        }
        Self { round_keys }
    }

    pub(crate) fn decrypt_block(&self, block: &[u8; 16]) -> [u8; 16] {
        let mut state = *block;
        let last = self.round_keys.get(10).copied().unwrap_or([0u8; 16]);
        add_round_key(&mut state, &last);
        for round in (1..10).rev() {
            inv_shift_rows(&mut state);
            inv_sub_bytes(&mut state);
            if let Some(rk) = self.round_keys.get(round) {
                add_round_key(&mut state, rk);
            }
            inv_mix_columns(&mut state);
        }
        inv_shift_rows(&mut state);
        inv_sub_bytes(&mut state);
        if let Some(rk) = self.round_keys.first() {
            add_round_key(&mut state, rk);
        }
        state
    }
}

fn add_round_key(state: &mut [u8; 16], key: &[u8; 16]) {
    for (slot, k) in state.iter_mut().zip(key.iter()) {
        *slot ^= *k;
    }
}

fn inv_sub_bytes(state: &mut [u8; 16]) {
    for slot in state.iter_mut() {
        *slot = at(&INV_SBOX, usize::from(*slot));
    }
}

fn inv_shift_rows(state: &mut [u8; 16]) {
    let copy = *state;
    for r in 0..4usize {
        for c in 0..4usize {
            let src_c = (c + 4 - (r % 4)) % 4;
            let val = at(&copy, r + 4 * src_c);
            put(state, r + 4 * c, val);
        }
    }
}

fn inv_mix_columns(state: &mut [u8; 16]) {
    for c in 0..4usize {
        let base = 4 * c;
        let a0 = at(state, base);
        let a1 = at(state, base + 1);
        let a2 = at(state, base + 2);
        let a3 = at(state, base + 3);
        put(
            state,
            base,
            gmul(a0, 14) ^ gmul(a1, 11) ^ gmul(a2, 13) ^ gmul(a3, 9),
        );
        put(
            state,
            base + 1,
            gmul(a0, 9) ^ gmul(a1, 14) ^ gmul(a2, 11) ^ gmul(a3, 13),
        );
        put(
            state,
            base + 2,
            gmul(a0, 13) ^ gmul(a1, 9) ^ gmul(a2, 14) ^ gmul(a3, 11),
        );
        put(
            state,
            base + 3,
            gmul(a0, 11) ^ gmul(a1, 13) ^ gmul(a2, 9) ^ gmul(a3, 14),
        );
    }
}

/// Decoded v1 Fernet key (32 bytes: 16-byte signing key + 16-byte AES key).
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct FernetKey {
    signing: [u8; 16],
    encryption: [u8; 16],
}

impl FernetKey {
    pub fn from_base64(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim().trim_end_matches('=');
        let decoded = URL_SAFE_NO_PAD
            .decode(trimmed)
            .map_err(|e| format!("invalid fernet key base64: {e}"))?;
        if decoded.len() != 32 {
            return Err(format!(
                "invalid fernet key length: expected 32 bytes, got {}",
                decoded.len()
            ));
        }
        let mut signing = [0u8; 16];
        let mut encryption = [0u8; 16];
        for (i, byte) in decoded.iter().take(16).enumerate() {
            put(&mut signing, i, *byte);
        }
        for (i, byte) in decoded.iter().skip(16).take(16).enumerate() {
            put(&mut encryption, i, *byte);
        }
        Ok(Self {
            signing,
            encryption,
        })
    }

    pub fn decrypt(&self, token: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        let trimmed = token.trim().trim_end_matches('=');
        let raw = URL_SAFE_NO_PAD
            .decode(trimmed)
            .map_err(|e| format!("invalid fernet token base64: {e}"))?;
        if raw.len() < 1 + 8 + 16 + 16 + 32 {
            return Err("fernet token too short".to_owned());
        }
        if at(&raw, 0) != 0x80 {
            return Err("unsupported fernet version".to_owned());
        }
        let mac_start = raw.len() - 32;
        let body = raw.get(..mac_start).unwrap_or(&[]);
        let tag = raw.get(mac_start..).unwrap_or(&[]);
        let mut mac = <HmacSha256 as Mac>::new_from_slice(&self.signing)
            .map_err(|_| "hmac init failed".to_owned())?;
        mac.update(body);
        let expected = mac.finalize().into_bytes();
        if expected.len() != tag.len() {
            return Err("fernet hmac length mismatch".to_owned());
        }
        let mut diff = 0u8;
        for (a, b) in expected.iter().zip(tag.iter()) {
            diff |= a ^ b;
        }
        if diff != 0 {
            return Err("fernet hmac verification failed".to_owned());
        }
        if body.len() < 1 + 8 + 16 || (body.len() - 25) % 16 != 0 {
            return Err("invalid fernet ciphertext length".to_owned());
        }
        let iv = body.get(9..25).unwrap_or(&[]);
        let ciphertext = body.get(25..).unwrap_or(&[]);
        let aes = Aes128::new(&self.encryption);
        let mut out = Zeroizing::new(Vec::with_capacity(ciphertext.len()));
        let mut prev = [0u8; 16];
        for (i, byte) in iv.iter().enumerate() {
            put(&mut prev, i, *byte);
        }
        for chunk in ciphertext.chunks_exact(16) {
            let mut block = [0u8; 16];
            for (i, byte) in chunk.iter().enumerate() {
                put(&mut block, i, *byte);
            }
            let decrypted = aes.decrypt_block(&block);
            for (i, byte) in decrypted.iter().enumerate() {
                out.push(*byte ^ at(&prev, i));
            }
            prev = block;
        }
        // PKCS#7 unpad
        let pad_len = out.last().copied().map(usize::from).unwrap_or(0);
        if !(1..=16).contains(&pad_len) || pad_len > out.len() {
            return Err("invalid fernet padding".to_owned());
        }
        let split = out.len() - pad_len;
        if out.iter().skip(split).any(|b| usize::from(*b) != pad_len) {
            return Err("invalid fernet padding bytes".to_owned());
        }
        out.truncate(split);
        Ok(out)
    }
}

/// Decrypt a v1 `.enc` secret payload: either the `\x00coffer-secret-v1\n`
/// JSON envelope (`{"ref":"...","v":"..."}`) or raw UTF-8 plaintext.
pub fn decrypt_v1_secret_file(
    key: &FernetKey,
    content: &str,
) -> Result<(Option<String>, Zeroizing<String>), String> {
    let plain = key.decrypt(content)?;
    const ENVELOPE_PREFIX: &[u8] = b"\x00coffer-secret-v1\n";
    if plain.starts_with(ENVELOPE_PREFIX) {
        let rest = plain.get(ENVELOPE_PREFIX.len()..).unwrap_or(&[]);
        let json: serde_json::Value = serde_json::from_slice(rest)
            .map_err(|e| format!("invalid secret envelope JSON: {e}"))?;
        let old_ref = json
            .get("ref")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        let value = json
            .get("v")
            .or_else(|| json.get("value"))
            .or_else(|| json.get("secret"))
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| "secret envelope missing value field".to_owned())?;
        Ok((old_ref, Zeroizing::new(value.to_owned())))
    } else {
        let text = String::from_utf8(plain.to_vec())
            .map_err(|_| "v1 secret plaintext is not valid UTF-8".to_owned())?;
        Ok((None, Zeroizing::new(text)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nist_aes128_block_vector_decrypts() {
        let key_bytes: [u8; 16] = [
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
            0x0e, 0x0f,
        ];
        let cipher: [u8; 16] = [
            0x69, 0xc4, 0xe0, 0xd8, 0x6a, 0x7b, 0x04, 0x30, 0xd8, 0xcd, 0xb7, 0x80, 0x70, 0xb4,
            0xc5, 0x5a,
        ];
        let aes = Aes128::new(&key_bytes);
        let plain = aes.decrypt_block(&cipher);
        assert_eq!(
            plain,
            [
                0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
                0xee, 0xff
            ]
        );
    }

    #[test]
    fn rejects_wrong_key_length() {
        assert!(FernetKey::from_base64("short").is_err());
    }
}
