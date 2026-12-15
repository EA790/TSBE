//! Ported from `apps/security/aes256.ts`.
//!
//! Port in progress: the metadata below is generated from the TypeScript feature
//! so it cannot drift, and `run` must reproduce that feature's assertions.

use std::sync::OnceLock;
use tsbe_core::feature::Checks;

pub struct Aes256App;

impl crate::AppFeature for Aes256App {
    fn id(&self) -> u32 {
        16
    }
    fn key(&self) -> &'static str {
        "aes-256"
    }
    fn name(&self) -> &'static str {
        "AES-256"
    }
    fn group(&self) -> &'static str {
        "security"
    }
    fn api(&self) -> &'static [&'static str] {
        &["expandKey", "encryptBlock", "decryptBlock", "ctr", "gcmEncrypt", "gcmDecrypt"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &[]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Pure cipher; the host supplies key material from its CSPRNG."
    }
    fn run(&self, c: &mut Checks) {
        use crate::bytes::{from_hex, to_hex};

        // FIPS-197 appendix C.3: AES-256, key 00..1f, one block.
        let fips_key = from_hex("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f");
        let fips_plain = from_hex("00112233445566778899aabbccddeeff");
        let fips_cipher = from_hex("8ea2b7ca516745bfeafc49904b496089");

        // NIST GCM test case 14: AES-256, zero key and IV, empty message.
        let gcm_empty_tag = from_hex("530f8afbc74536b9a963b4f1c4cb738b");

        // NIST GCM test case 16: AES-256 with AAD.
        let gcm_key = from_hex("feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308");
        let gcm_iv = from_hex("cafebabefacedbaddecaf888");
        let gcm_plain = from_hex(
            "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525 b16aedf5aa0de657ba637b39",
        );
        let gcm_aad = from_hex("feedfacedeadbeeffeedfacedeadbeefabaddad2");
        let gcm_cipher = from_hex(
            "522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa8cb08e48590dbb3da7b08b10568288 38c5f61e6393ba7a0abcc9f662",
        );
        let gcm_tag = from_hex("76fc6ece0f4e1768cddf8853bb2d551b");

        let schedule = expand_key(&fips_key).expect("the 256-bit key expands");
        c.eq_usize("the AES-256 key schedule is 240 bytes", schedule.len(), 240);
        c.eq_str(
            "FIPS-197 C.3 encryption vector",
            &to_hex(&encrypt_block(&fips_plain, &schedule).expect("encrypt")),
            &to_hex(&fips_cipher),
        );
        c.eq_str(
            "FIPS-197 C.3 decryption vector",
            &to_hex(&decrypt_block(&fips_cipher, &schedule).expect("decrypt")),
            &to_hex(&fips_plain),
        );

        // Every block round-trips, including all-zero and all-ones.
        let zero = vec![0u8; 16];
        c.eq_str(
            "the zero block round-trips",
            &to_hex(&decrypt_block(&encrypt_block(&zero, &schedule).expect("encrypt"), &schedule).expect("decrypt")),
            &to_hex(&zero),
        );
        let ones = vec![0xffu8; 16];
        c.eq_str(
            "the 0xff block round-trips",
            &to_hex(&decrypt_block(&encrypt_block(&ones, &schedule).expect("encrypt"), &schedule).expect("decrypt")),
            &to_hex(&ones),
        );

        // GCM: empty message, zerokey.
        let zero_key = vec![0u8; 32];
        let empty_sealed = gcm_encrypt(&zero_key, &[0u8; 12], &[], &[]).expect("gcm");
        c.eq_str("NIST GCM empty-message vector", &to_hex(&empty_sealed.tag), &to_hex(&gcm_empty_tag));
        c.eq_usize("an empty message has no ciphertext", empty_sealed.ciphertext.len(), 0);

        // GCM with AAD and a multi-block message.
        let sealed = gcm_encrypt(&gcm_key, &gcm_iv, &gcm_plain, &gcm_aad).expect("gcm");
        c.eq_str("NIST GCM ciphertext vector", &to_hex(&sealed.ciphertext), &to_hex(&gcm_cipher));
        c.eq_str("NIST GCM tag vector", &to_hex(&sealed.tag), &to_hex(&gcm_tag));
        c.eq_str(
            "GCM decryption restores the message",
            &to_hex(&gcm_decrypt(&gcm_key, &gcm_iv, &sealed.ciphertext, &sealed.tag, &gcm_aad).expect("gcm")),
            &to_hex(&gcm_plain),
        );

        // Authentication is real: a flipped ciphertext bit, tag, nonce or AAD fails.
        let mut flipped = sealed.ciphertext.clone();
        flipped[17] ^= 1;
        c.ok(
            "a modified ciphertext is rejected",
            gcm_decrypt(&gcm_key, &gcm_iv, &flipped, &sealed.tag, &gcm_aad).is_err(),
        );
        c.ok(
            "a modified AAD is rejected",
            gcm_decrypt(&gcm_key, &gcm_iv, &sealed.ciphertext, &sealed.tag, &[]).is_err(),
        );
        let mut bad_tag = sealed.tag.clone();
        bad_tag[0] ^= 0x80;
        c.ok(
            "a modified tag is rejected",
            gcm_decrypt(&gcm_key, &gcm_iv, &sealed.ciphertext, &bad_tag, &gcm_aad).is_err(),
        );

        // CTR is its own inverse and handles non-block-aligned lengths.
        let data: Vec<u8> = (0..37).map(|i| (i * 7) as u8).collect();
        let nonce = from_hex("000102030405060708090a0b");
        let scrambled = ctr(&gcm_key, &nonce, &data).expect("ctr");
        c.eq_usize("CTR keeps the length", scrambled.len(), 37);
        c.eq_str(
            "CTR decrypts with the same call",
            &to_hex(&ctr(&gcm_key, &nonce, &scrambled).expect("ctr")),
            &to_hex(&data),
        );

        // Two nonces must not produce the same keystream.
        c.ok(
            "a different nonce gives different output",
            to_hex(&ctr(&gcm_key, &nonce, &data).expect("ctr"))
                != to_hex(&ctr(&gcm_key, &[9u8; 12], &data).expect("ctr")),
        );

        // GCM is deterministic for a fixed nonce, and a different nonce changes the tag.
        let again = gcm_encrypt(&gcm_key, &gcm_iv, &gcm_plain, &gcm_aad).expect("gcm");
        c.eq_str("GCM is deterministic for a fixed nonce", &to_hex(&again.tag), &to_hex(&sealed.tag));
        let mut other_iv = gcm_iv.clone();
        other_iv[11] ^= 1;
        c.ok(
            "a different nonce changes the tag",
            to_hex(&gcm_encrypt(&gcm_key, &other_iv, &gcm_plain, &gcm_aad).expect("gcm").tag)
                != to_hex(&sealed.tag),
        );

        // Wrong sizes are refused with a message, not a silent truncation.
        c.ok("a 128-bit key is refused by the 256-bit schedule", expand_key(&[0u8; 16]).is_err());
        c.ok("GCM refuses a short key", gcm_encrypt(&[0u8; 16], &gcm_iv, &gcm_plain, &[]).is_err());
        c.ok("GCM refuses a short nonce", gcm_encrypt(&gcm_key, &[0u8; 8], &gcm_plain, &[]).is_err());
        c.ok(
            "GCM refuses a short tag",
            gcm_decrypt(&gcm_key, &gcm_iv, &sealed.ciphertext, &[0u8; 8], &[]).is_err(),
        );

        // AAD is not secret but is authenticated; the same plaintext under different AAD differs.
        let no_aad = gcm_encrypt(&gcm_key, &gcm_iv, &gcm_plain, &[]).expect("gcm");
        c.ok("changing the AAD changes the tag", to_hex(&no_aad.tag) != to_hex(&sealed.tag));
        c.eq_usize("the nonce is carried alongside the ciphertext", sealed.nonce.len(), 12);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::Aes256App);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}

/* ------------------------------------------------------- finite field GF(2^8) */

pub const AES_BLOCK: usize = 16;
const ROUNDS: usize = 14;
const EXPANDED: usize = AES_BLOCK * (ROUNDS + 1);

fn gmul(a: u32, b: u32) -> u8 {
    let mut a = a & 0xff;
    let mut b = b;
    let mut p = 0u32;
    for _ in 0..8 {
        if b & 1 != 0 {
            p ^= a;
        }
        let hi = a & 0x80;
        a = (a << 1) & 0xff;
        if hi != 0 {
            a ^= 0x1b;
        }
        b >>= 1;
    }
    (p & 0xff) as u8
}

fn gpow(a: u32, n: u32) -> u8 {
    let mut r = 1u32;
    let mut base = a;
    let mut e = n;
    while e > 0 {
        if e & 1 != 0 {
            r = gmul(r, base) as u32;
        }
        base = gmul(base, base) as u32;
        e >>= 1;
    }
    r as u8
}

fn rotl8(x: u8, n: u32) -> u8 {
    x.rotate_left(n) as u8
}

struct Tables {
    sbox: [u8; 256],
    inv_sbox: [u8; 256],
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut sbox = [0u8; 256];
        for x in 0..256usize {
            let inv = if x == 0 { 0u8 } else { gpow(x as u32, 254) };
            sbox[x] = inv ^ rotl8(inv, 1) ^ rotl8(inv, 2) ^ rotl8(inv, 3) ^ rotl8(inv, 4) ^ 0x63;
        }
        let mut inv_sbox = [0u8; 256];
        for i in 0..256usize {
            inv_sbox[sbox[i] as usize] = i as u8;
        }
        Tables { sbox, inv_sbox }
    })
}

/// AES-256 key schedule: 240 bytes (15 round keys).
pub fn expand_key(key: &[u8]) -> Result<Vec<u8>, String> {
    if key.len() != 32 {
        return Err(format!("AES-256 needs a 32-byte key, got {}", key.len()));
    }
    let sbox = &tables().sbox;
    let mut w = vec![0u8; EXPANDED];
    w[..32].copy_from_slice(key);
    let rcon: [u8; 8] = [0, 1, 2, 4, 8, 16, 32, 64];

    let mut i = 32;
    while i < EXPANDED {
        let mut t0 = w[i - 4] as u32;
        let mut t1 = w[i - 3] as u32;
        let mut t2 = w[i - 2] as u32;
        let mut t3 = w[i - 1] as u32;
        let word = i / 4;
        if word % 8 == 0 {
            let rotated = t0;
            t0 = (sbox[t1 as usize] as u32) ^ (rcon[word / 8] as u32);
            t1 = sbox[t2 as usize] as u32;
            t2 = sbox[t3 as usize] as u32;
            t3 = sbox[rotated as usize] as u32;
        } else if word % 8 == 4 {
            t0 = sbox[t0 as usize] as u32;
            t1 = sbox[t1 as usize] as u32;
            t2 = sbox[t2 as usize] as u32;
            t3 = sbox[t3 as usize] as u32;
        }
        w[i] = w[i - 32] ^ t0 as u8;
        w[i + 1] = w[i - 31] ^ t1 as u8;
        w[i + 2] = w[i - 30] ^ t2 as u8;
        w[i + 3] = w[i - 29] ^ t3 as u8;
        i += 4;
    }
    Ok(w)
}

fn add_round_key(s: &mut [u8; 16], w: &[u8], round: usize) {
    let base = round * 16;
    for i in 0..16 {
        s[i] ^= w[base + i];
    }
}

fn shift_rows(s: &mut [u8; 16]) {
    // Row r rotates left by r; state is column-major (index = row + 4 * column).
    for r in 1..4 {
        let row = [s[r], s[r + 4], s[r + 8], s[r + 12]];
        for c in 0..4 {
            s[r + 4 * c] = row[(c + r) % 4];
        }
    }
}

fn inv_shift_rows(s: &mut [u8; 16]) {
    for r in 1..4 {
        let row = [s[r], s[r + 4], s[r + 8], s[r + 12]];
        for c in 0..4 {
            s[r + 4 * c] = row[(c + 4 - r) % 4];
        }
    }
}

fn mix_columns(s: &mut [u8; 16]) {
    for c in 0..4 {
        let i = c * 4;
        let a0 = s[i] as u32;
        let a1 = s[i + 1] as u32;
        let a2 = s[i + 2] as u32;
        let a3 = s[i + 3] as u32;
        s[i] = gmul(a0, 2) ^ gmul(a1, 3) ^ a2 as u8 ^ a3 as u8;
        s[i + 1] = a0 as u8 ^ gmul(a1, 2) ^ gmul(a2, 3) ^ a3 as u8;
        s[i + 2] = a0 as u8 ^ a1 as u8 ^ gmul(a2, 2) ^ gmul(a3, 3);
        s[i + 3] = gmul(a0, 3) ^ a1 as u8 ^ a2 as u8 ^ gmul(a3, 2);
    }
}

fn inv_mix_columns(s: &mut [u8; 16]) {
    for c in 0..4 {
        let i = c * 4;
        let a0 = s[i] as u32;
        let a1 = s[i + 1] as u32;
        let a2 = s[i + 2] as u32;
        let a3 = s[i + 3] as u32;
        s[i] = gmul(a0, 14) ^ gmul(a1, 11) ^ gmul(a2, 13) ^ gmul(a3, 9);
        s[i + 1] = gmul(a0, 9) ^ gmul(a1, 14) ^ gmul(a2, 11) ^ gmul(a3, 13);
        s[i + 2] = gmul(a0, 13) ^ gmul(a1, 9) ^ gmul(a2, 14) ^ gmul(a3, 11);
        s[i + 3] = gmul(a0, 11) ^ gmul(a1, 13) ^ gmul(a2, 9) ^ gmul(a3, 14);
    }
}

/// Encrypts one 16-byte block with an expanded key.
pub fn encrypt_block(block: &[u8], schedule: &[u8]) -> Result<Vec<u8>, String> {
    if block.len() != 16 {
        return Err("AES works on 16-byte blocks".to_string());
    }
    if schedule.len() != EXPANDED {
        return Err("AES-256 needs a 240-byte schedule".to_string());
    }
    let sbox = &tables().sbox;
    let mut s = [0u8; 16];
    s.copy_from_slice(block);
    add_round_key(&mut s, schedule, 0);
    for round in 1..ROUNDS {
        for i in 0..16 {
            s[i] = sbox[s[i] as usize];
        }
        shift_rows(&mut s);
        mix_columns(&mut s);
        add_round_key(&mut s, schedule, round);
    }
    for i in 0..16 {
        s[i] = sbox[s[i] as usize];
    }
    shift_rows(&mut s);
    add_round_key(&mut s, schedule, ROUNDS);
    Ok(s.to_vec())
}

/// Decrypts one 16-byte block with an expanded key.
pub fn decrypt_block(block: &[u8], schedule: &[u8]) -> Result<Vec<u8>, String> {
    if block.len() != 16 {
        return Err("AES works on 16-byte blocks".to_string());
    }
    if schedule.len() != EXPANDED {
        return Err("AES-256 needs a 240-byte schedule".to_string());
    }
    let inv_sbox = &tables().inv_sbox;
    let mut s = [0u8; 16];
    s.copy_from_slice(block);
    add_round_key(&mut s, schedule, ROUNDS);
    let mut round = ROUNDS - 1;
    while round >= 1 {
        inv_shift_rows(&mut s);
        for i in 0..16 {
            s[i] = inv_sbox[s[i] as usize];
        }
        add_round_key(&mut s, schedule, round);
        inv_mix_columns(&mut s);
        round -= 1;
    }
    inv_shift_rows(&mut s);
    for i in 0..16 {
        s[i] = inv_sbox[s[i] as usize];
    }
    add_round_key(&mut s, schedule, 0);
    Ok(s.to_vec())
}

/* --------------------------------------------------------------------- CTR */

/// CTR mode. The counter block is 16 bytes and only its last four are incremented,
/// which is the GCM convention and gives 2^32 blocks per nonce.
pub fn ctr(key: &[u8], nonce: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    if nonce.len() != 12 {
        return Err("CTR here expects a 12-byte nonce".to_string());
    }
    let schedule = expand_key(key)?;
    let mut counter = [0u8; 16];
    counter[..12].copy_from_slice(nonce);
    // Start at 2 so the GCM tag block (counter 1) is never reused as keystream.
    counter[15] = 2;

    let mut out = vec![0u8; data.len()];
    let mut offset = 0;
    while offset < data.len() {
        let stream = encrypt_block(&counter, &schedule)?;
        let take = 16.min(data.len() - offset);
        for i in 0..take {
            out[offset + i] = data[offset + i] ^ stream[i];
        }
        let mut i = 15;
        loop {
            counter[i] = counter[i].wrapping_add(1);
            if counter[i] != 0 || i <= 12 {
                break;
            }
            i -= 1;
        }
        offset += 16;
    }
    Ok(out)
}

/* --------------------------------------------------------------------- GMAC */

/// Multiplication in GF(2^128) as GCM defines it (big-endian, reduction 0xe1).
fn gf128_mul(x: &[u8; 16], y: &[u8; 16]) -> [u8; 16] {
    let mut z = [0u8; 16];
    let mut v = *y;
    for i in 0..128 {
        if x[i >> 3] & (0x80 >> (i & 7)) != 0 {
            for k in 0..16 {
                z[k] ^= v[k];
            }
        }
        let lsb = v[15] & 1;
        for k in (1..16).rev() {
            v[k] = (v[k] >> 1) | ((v[k - 1] & 1) << 7);
        }
        v[0] >>= 1;
        if lsb != 0 {
            v[0] ^= 0xe1;
        }
    }
    z
}

fn ghash(h: &[u8; 16], aad: &[u8], ciphertext: &[u8]) -> [u8; 16] {
    let mut y = [0u8; 16];
    let mut absorb = |data: &[u8]| {
        let mut offset = 0;
        while offset < data.len() {
            let mut block = [0u8; 16];
            let end = (offset + 16).min(data.len());
            block[..end - offset].copy_from_slice(&data[offset..end]);
            for i in 0..16 {
                y[i] ^= block[i];
            }
            y = gf128_mul(&y, h);
            offset += 16;
        }
    };
    absorb(aad);
    absorb(ciphertext);

    let mut lengths = [0u8; 16];
    let put64 = |at: usize, value: u64, lengths: &mut [u8; 16]| {
        let bytes = value.to_be_bytes();
        lengths[at..at + 8].copy_from_slice(&bytes);
    };
    put64(0, (aad.len() as u64) * 8, &mut lengths);
    put64(8, (ciphertext.len() as u64) * 8, &mut lengths);
    for i in 0..16 {
        y[i] ^= lengths[i];
    }
    gf128_mul(&y, h)
}

pub struct Sealed {
    pub nonce: Vec<u8>,
    pub ciphertext: Vec<u8>,
    pub tag: Vec<u8>,
}

fn timing_safe_equal(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// AES-256-GCM encryption. A 12-byte nonce must never repeat under one key.
pub fn gcm_encrypt(key: &[u8], nonce: &[u8], plaintext: &[u8], aad: &[u8]) -> Result<Sealed, String> {
    if key.len() != 32 {
        return Err("AES-256-GCM needs a 32-byte key".to_string());
    }
    if nonce.len() != 12 {
        return Err("GCM needs a 12-byte nonce".to_string());
    }
    let schedule = expand_key(key)?;
    let zero = [0u8; 16];
    let h_block = encrypt_block(&zero, &schedule)?;
    let mut h = [0u8; 16];
    h.copy_from_slice(&h_block);

    let mut counter = [0u8; 16];
    counter[..12].copy_from_slice(nonce);
    counter[15] = 2;
    let mut ciphertext = vec![0u8; plaintext.len()];
    let mut offset = 0;
    while offset < plaintext.len() {
        let stream = encrypt_block(&counter, &schedule)?;
        let take = 16.min(plaintext.len() - offset);
        for i in 0..take {
            ciphertext[offset + i] = plaintext[offset + i] ^ stream[i];
        }
        let mut i = 15;
        loop {
            counter[i] = counter[i].wrapping_add(1);
            if counter[i] != 0 || i <= 12 {
                break;
            }
            i -= 1;
        }
        offset += 16;
    }

    let mut j0 = [0u8; 16];
    j0[..12].copy_from_slice(nonce);
    j0[15] = 1;
    let s = ghash(&h, aad, &ciphertext);
    let mask = encrypt_block(&j0, &schedule)?;
    let mut tag = vec![0u8; 16];
    for i in 0..16 {
        tag[i] = s[i] ^ mask[i];
    }
    Ok(Sealed { nonce: nonce.to_vec(), ciphertext, tag })
}

/// AES-256-GCM decryption; errors when the tag does not verify.
pub fn gcm_decrypt(key: &[u8], nonce: &[u8], ciphertext: &[u8], tag: &[u8], aad: &[u8]) -> Result<Vec<u8>, String> {
    if key.len() != 32 {
        return Err("AES-256-GCM needs a 32-byte key".to_string());
    }
    if nonce.len() != 12 {
        return Err("GCM needs a 12-byte nonce".to_string());
    }
    if tag.len() != 16 {
        return Err("GCM tags are 16 bytes".to_string());
    }
    let schedule = expand_key(key)?;
    let zero = [0u8; 16];
    let h_block = encrypt_block(&zero, &schedule)?;
    let mut h = [0u8; 16];
    h.copy_from_slice(&h_block);
    let mut j0 = [0u8; 16];
    j0[..12].copy_from_slice(nonce);
    j0[15] = 1;
    let s = ghash(&h, aad, ciphertext);
    let mask = encrypt_block(&j0, &schedule)?;
    let mut expected = [0u8; 16];
    for i in 0..16 {
        expected[i] = s[i] ^ mask[i];
    }
    if !timing_safe_equal(&expected, tag) {
        return Err("authentication failed: ciphertext or AAD was modified".to_string());
    }

    let mut plaintext = vec![0u8; ciphertext.len()];
    let mut counter = [0u8; 16];
    counter[..12].copy_from_slice(nonce);
    counter[15] = 2;
    let mut offset = 0;
    while offset < ciphertext.len() {
        let stream = encrypt_block(&counter, &schedule)?;
        let take = 16.min(ciphertext.len() - offset);
        for i in 0..take {
            plaintext[offset + i] = ciphertext[offset + i] ^ stream[i];
        }
        let mut i = 15;
        loop {
            counter[i] = counter[i].wrapping_add(1);
            if counter[i] != 0 || i <= 12 {
                break;
            }
            i -= 1;
        }
        offset += 16;
    }
    Ok(plaintext)
}
