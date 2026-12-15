//! Ported from `apps/security/encryption.ts`.
//!
//! Port in progress: the metadata below is generated from the TypeScript feature
//! so it cannot drift, and `run` must reproduce that feature's assertions.

use crate::aes256::{gcm_decrypt, gcm_encrypt};
use crate::bytes::{to_hex, utf8_decode, utf8_encode};
use tsbe_core::feature::Checks;

pub struct EncryptionApp;

impl crate::AppFeature for EncryptionApp {
    fn id(&self) -> u32 {
        5
    }
    fn key(&self) -> &'static str {
        "encryption"
    }
    fn name(&self) -> &'static str {
        "Encryption"
    }
    fn group(&self) -> &'static str {
        "security"
    }
    fn api(&self) -> &'static [&'static str] {
        &["seal", "open", "inspect", "rotate", "unlocks", "sealText", "openText"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &[]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Pure envelope crypto; the host supplies a CSPRNG and stores the bytes."
    }
    fn run(&self, c: &mut Checks) {
        let mut rng = lcg_source(7);
        let cheap = MIN_ITERATIONS;
        let message = utf8_encode("the ford is shallow at dawn");

        // The KDF is only as trustworthy as the hash under it, so pin the hash to
        // the published FIPS 180-4 vectors.
        c.eq_str(
            "SHA-256 matches the abc vector",
            &to_hex(&sha256(&utf8_encode("abc"))),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        );
        c.eq_str(
            "SHA-256 matches the empty vector",
            &to_hex(&sha256(&[])),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        );
        c.eq_str(
            "PBKDF2-SHA256 matches the RFC 6070-style vector",
            &to_hex(&pbkdf2_sha256(&utf8_encode("password"), &utf8_encode("salt"), 1, 20).expect("pbkdf2")),
            "120fb6cffcf8b32c43e7225256c4f837a86548c9",
        );

        let envelope = seal(
            &message,
            "correct horse battery staple",
            SealOptions { random: Some(&mut rng), iterations: Some(cheap) },
        )
        .expect("seal");
        c.ok("the envelope carries a header and a tag", envelope.len() > message.len());
        c.eq_usize(
            "the payload comes back",
            open(&envelope, "correct horse battery staple").expect("open").len(),
            message.len(),
        );
        c.eq_str(
            "the payload is byte-identical",
            &to_hex(&open(&envelope, "correct horse battery staple").expect("open")),
            &to_hex(&message),
        );
        c.eq_str(
            "text helpers round-trip",
            &open_text(&envelope, "correct horse battery staple").expect("open"),
            "the ford is shallow at dawn",
        );

        let header = inspect(&envelope).expect("inspect");
        c.eq_usize("the version is recorded", header.version as usize, 1);
        c.eq_usize("the KDF is recorded", header.kdf as usize, 1);
        c.eq_usize("the cost is recorded", header.iterations as usize, cheap as usize);
        c.eq_usize("the salt is the expected size", header.salt.len(), SALT_BYTES);
        c.eq_usize("the nonce is the expected size", header.nonce.len(), NONCE_BYTES);
        c.eq_usize("the ciphertext length is declared", header.ciphertext_length, message.len());
        c.eq_usize("the fingerprint is a short stable handle", header.fingerprint.len(), 8);
        c.eq_str(
            "inspection is deterministic",
            &inspect(&envelope).expect("inspect").fingerprint,
            &header.fingerprint,
        );

        // A fresh salt and nonce per seal means identical plaintext does not repeat.
        let second = seal(
            &message,
            "correct horse battery staple",
            SealOptions { random: Some(&mut rng), iterations: Some(cheap) },
        )
        .expect("seal");
        c.ok(
            "each seal gets a fresh salt",
            header.fingerprint != inspect(&second).expect("inspect").fingerprint,
        );
        c.ok(
            "identical plaintext does not produce identical ciphertext",
            to_hex(&envelope) != to_hex(&second),
        );

        // Wrong passphrase and tampering are both refused.
        c.ok("a wrong passphrase is rejected", open(&envelope, "wrong passphrase").is_err());
        c.ok(
            "unlocks reports false instead of throwing",
            !unlocks(&envelope, "wrong passphrase"),
        );
        c.ok(
            "unlocks reports true when it works",
            unlocks(&envelope, "correct horse battery staple"),
        );

        let mut tampered = envelope.clone();
        let at = HEADER_BYTES + 3;
        tampered[at] ^= 0x40;
        c.ok(
            "a modified ciphertext is rejected",
            open(&tampered, "correct horse battery staple").is_err(),
        );

        let mut header_edit = envelope.clone();
        // The low iteration byte: a one-round change, so this tests the AAD rather
        // than the cost bound.
        header_edit[9] ^= 0x01;
        c.ok(
            "editing the KDF cost is caught by the AAD",
            open(&header_edit, "correct horse battery staple").is_err(),
        );

        // A header demanding an absurd cost is refused before any key derivation.
        let mut expensive = envelope.clone();
        expensive[6] = 0xff;
        expensive[7] = 0xff;
        expensive[8] = 0xff;
        expensive[9] = 0xff;
        let started = std::time::Instant::now();
        c.ok(
            "an absurd KDF cost is refused",
            open(&expensive, "correct horse battery staple").is_err(),
        );
        c.ok(
            "and it is refused without deriving the key",
            started.elapsed().as_millis() < 1000,
        );

        let truncated = &envelope[..envelope.len() - 5];
        c.ok(
            "a truncated envelope is rejected",
            open(truncated, "correct horse battery staple").is_err(),
        );
        c.ok("inspect rejects a truncated envelope", inspect(truncated).is_err());
        c.ok(
            "inspect rejects a foreign file",
            inspect(&utf8_encode("not an envelope at all, just some text")).is_err(),
        );

        // The host must bring randomness; a security feature does not fake it.
        c.ok(
            "sealing without a random source is refused",
            seal(&message, "pw", SealOptions { random: None, iterations: None }).is_err(),
        );
        c.ok(
            "an empty passphrase is refused",
            seal(&message, "", SealOptions { random: Some(&mut rng), iterations: Some(cheap) }).is_err(),
        );
        let mut cheap_rng = lcg_source(1);
        c.ok(
            "an absurdly cheap KDF cost is refused",
            seal(
                &message,
                "pw",
                SealOptions { random: Some(&mut cheap_rng), iterations: Some(10) },
            )
            .is_err(),
        );

        // Rotation changes the salt; the old passphrase stops working.
        let rotated = rotate(
            &envelope,
            "correct horse battery staple",
            "a new passphrase",
            SealOptions { random: Some(&mut rng), iterations: Some(cheap) },
        )
        .expect("rotate");
        c.eq_str(
            "rotation preserves the payload",
            &open_text(&rotated, "a new passphrase").expect("open"),
            "the ford is shallow at dawn",
        );
        c.ok(
            "the old passphrase no longer opens the rotated envelope",
            open(&rotated, "correct horse battery staple").is_err(),
        );
        c.ok(
            "rotation uses a new salt",
            inspect(&rotated).expect("inspect").fingerprint != header.fingerprint,
        );

        // Unicode passphrases and payloads.
        let unicode = seal_text(
            "привет — 你好 — 🜂",
            "pässwörd 🗝",
            SealOptions { random: Some(&mut rng), iterations: Some(cheap) },
        )
        .expect("seal");
        c.eq_str(
            "non-ASCII passphrases and text survive",
            &open_text(&unicode, "pässwörd 🗝").expect("open"),
            "привет — 你好 — 🜂",
        );

        // Empty payloads are legal and still authenticated.
        let blank = seal(
            &[],
            "pw",
            SealOptions { random: Some(&mut rng), iterations: Some(cheap) },
        )
        .expect("seal");
        c.eq_usize("an empty payload opens as empty", open(&blank, "pw").expect("open").len(), 0);
        c.ok(
            "an empty payload still checks the passphrase",
            open(&blank, "px").is_err(),
        );

        // A larger payload crosses many AES blocks.
        let long: Vec<u8> = (0..5000).map(|i| ((i * 31) & 0xff) as u8).collect();
        let long_sealed = seal(
            &long,
            "long",
            SealOptions { random: Some(&mut rng), iterations: Some(cheap) },
        )
        .expect("seal");
        c.eq_str(
            "a 5 KiB payload round-trips",
            &to_hex(&open(&long_sealed, "long").expect("open")),
            &to_hex(&long),
        );

        // A short read is a clear error, not a crash.
        let short = inspect(&[0u8; 10]).err().unwrap_or_default();
        c.ok("short input names the problem", short.contains("too short"));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::EncryptionApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}

const MAGIC: &[u8; 4] = b"TSB1";
const VERSION: u8 = 1;
const KDF_PBKDF2: u8 = 1;
/// Upper bound on the recorded KDF cost, so a crafted header cannot make `open`
/// derive billions of keys before the authenticated header is checked.
const MAX_ITERATIONS: u32 = 5_000_000;
const SALT_BYTES: usize = 16;
const NONCE_BYTES: usize = 12;
const HEADER_BYTES: usize = 4 + 1 + 1 + 4 + SALT_BYTES + NONCE_BYTES + 4;
const TAG_BYTES: usize = 16;
const DEFAULT_ITERATIONS: u32 = 120_000;
const MIN_ITERATIONS: u32 = 1000;

/* ------------------------------------------------------------------ SHA-256 */

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn compress(state: &mut [u32; 8], block: &[u8], w: &mut [u32; 64]) {
    for i in 0..16 {
        let o = i * 4;
        w[i] = u32::from_be_bytes([block[o], block[o + 1], block[o + 2], block[o + 3]]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }

    let mut a = state[0];
    let mut b = state[1];
    let mut c = state[2];
    let mut d = state[3];
    let mut e = state[4];
    let mut f = state[5];
    let mut g = state[6];
    let mut h = state[7];

    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let t1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(maj);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }

    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(h);
}

/// SHA-256 of arbitrary bytes, as 32 bytes. Shared with the sync chunker.
pub fn sha256(data: &[u8]) -> Vec<u8> {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let mut w = [0u32; 64];
    let full = (data.len() / 64) * 64;
    let mut offset = 0;
    while offset < full {
        compress(&mut state, &data[offset..offset + 64], &mut w);
        offset += 64;
    }

    let tail = &data[full..];
    let mut padded = vec![0u8; if tail.len() < 56 { 64 } else { 128 }];
    padded[..tail.len()].copy_from_slice(tail);
    padded[tail.len()] = 0x80;
    // Message length in bits, big-endian 64-bit.
    let bits = (data.len() as u64) * 8;
    let end = padded.len();
    padded[end - 8..].copy_from_slice(&bits.to_be_bytes());

    compress(&mut state, &padded[0..64], &mut w);
    if padded.len() == 128 {
        compress(&mut state, &padded[64..128], &mut w);
    }

    let mut out = Vec::with_capacity(32);
    for v in state {
        out.extend_from_slice(&v.to_be_bytes());
    }
    out
}

const BLOCK: usize = 64;

/// HMAC-SHA256, as RFC 2104.
fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut block = vec![0u8; BLOCK];
    if key.len() > BLOCK {
        block[..32].copy_from_slice(&sha256(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }

    let mut inner = vec![0u8; BLOCK + data.len()];
    for i in 0..BLOCK {
        inner[i] = block[i] ^ 0x36;
    }
    inner[BLOCK..].copy_from_slice(data);
    let inner_hash = sha256(&inner);

    let mut outer = vec![0u8; BLOCK + 32];
    for i in 0..BLOCK {
        outer[i] = block[i] ^ 0x5c;
    }
    outer[BLOCK..].copy_from_slice(&inner_hash);
    sha256(&outer)
}

/// PBKDF2-HMAC-SHA256 (RFC 8018).
fn pbkdf2_sha256(password: &[u8], salt: &[u8], iterations: u32, length: usize) -> Result<Vec<u8>, String> {
    if iterations < 1 {
        return Err("PBKDF2 needs at least one iteration".to_string());
    }
    let mut out = vec![0u8; length];
    let blocks = (length + 31) / 32;
    let mut salted = vec![0u8; salt.len() + 4];

    for block in 1..=blocks {
        salted[..salt.len()].copy_from_slice(salt);
        salted[salt.len()..].copy_from_slice(&(block as u32).to_be_bytes());

        let mut u = hmac_sha256(password, &salted);
        let mut acc = u.clone();
        for _ in 1..iterations {
            u = hmac_sha256(password, &u);
            for k in 0..acc.len() {
                acc[k] ^= u[k];
            }
        }
        let start = (block - 1) * 32;
        let take = 32.min(length - start);
        out[start..start + take].copy_from_slice(&acc[..take]);
    }
    Ok(out)
}

/// Envelope helpers: the host supplies a CSPRNG for salt and nonce.
pub struct SealOptions<'a> {
    pub random: Option<&'a mut dyn FnMut(usize) -> Vec<u8>>,
    pub iterations: Option<u32>,
}

pub struct EnvelopeHeader {
    pub version: u8,
    pub kdf: u8,
    pub iterations: u32,
    pub salt: Vec<u8>,
    pub nonce: Vec<u8>,
    pub ciphertext_length: usize,
    /// SHA-256 of salt and nonce, truncated; a stable public handle for a keyring.
    pub fingerprint: String,
}

fn key_from(password: &str, salt: &[u8], iterations: u32) -> Vec<u8> {
    pbkdf2_sha256(&utf8_encode(password), salt, iterations, 32).expect("iterations are bounded")
}

/// Writes the header without the ciphertext length, which `seal` patches in.
fn write_header(iterations: u32, salt: &[u8], nonce: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_BYTES);
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.push(KDF_PBKDF2);
    out.extend_from_slice(&iterations.to_be_bytes());
    out.extend_from_slice(salt);
    out.extend_from_slice(nonce);
    out
}

/// Encrypts `plaintext` under `password`.
pub fn seal(plaintext: &[u8], password: &str, options: SealOptions) -> Result<Vec<u8>, String> {
    let random = options
        .random
        .ok_or_else(|| "sealing needs a random source from the host for the salt and nonce".to_string())?;
    let iterations = options.iterations.unwrap_or(DEFAULT_ITERATIONS);
    if iterations < MIN_ITERATIONS {
        return Err(format!("PBKDF2 iterations must be at least {}", MIN_ITERATIONS));
    }
    if password.is_empty() {
        return Err("an empty passphrase is not a key".to_string());
    }

    let salt = random(SALT_BYTES);
    let nonce = random(NONCE_BYTES);
    if salt.len() != SALT_BYTES || nonce.len() != NONCE_BYTES {
        return Err("the random source returned the wrong number of bytes".to_string());
    }

    let key = key_from(password, &salt, iterations);
    let mut header = write_header(iterations, &salt, &nonce);
    header.extend_from_slice(&(plaintext.len() as u32).to_be_bytes());
    let sealed = gcm_encrypt(&key, &nonce, plaintext, &header)?;

    let mut out = Vec::with_capacity(header.len() + plaintext.len() + TAG_BYTES);
    out.extend_from_slice(&header);
    out.extend_from_slice(&sealed.ciphertext);
    out.extend_from_slice(&sealed.tag);
    Ok(out)
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Parses the public header without decrypting.
pub fn inspect(envelope: &[u8]) -> Result<EnvelopeHeader, String> {
    if envelope.len() < HEADER_BYTES + TAG_BYTES {
        return Err("too short to be a sealed envelope".to_string());
    }
    if &envelope[0..4] != MAGIC {
        return Err("not a sealed envelope".to_string());
    }
    let version = envelope[4];
    if version != VERSION {
        return Err(format!("unsupported envelope version {}", version));
    }
    let kdf = envelope[5];
    if kdf != KDF_PBKDF2 {
        return Err(format!("unsupported key derivation {}", kdf));
    }
    let iterations = u32_at(envelope, 6);
    if iterations < MIN_ITERATIONS {
        return Err(format!(
            "refusing an implausibly cheap KDF cost of {}",
            iterations
        ));
    }
    if iterations > MAX_ITERATIONS {
        return Err(format!(
            "refusing an implausibly expensive KDF cost of {}",
            iterations
        ));
    }
    let salt = envelope[10..10 + SALT_BYTES].to_vec();
    let nonce = envelope[10 + SALT_BYTES..HEADER_BYTES - 4].to_vec();
    let ciphertext_length = u32_at(envelope, HEADER_BYTES - 4) as usize;
    if HEADER_BYTES + ciphertext_length + TAG_BYTES != envelope.len() {
        return Err("the declared ciphertext length does not match the envelope".to_string());
    }
    let digest = sha256(&[salt.clone(), nonce.clone()].concat());
    let fingerprint = to_hex(&digest[0..4]);
    Ok(EnvelopeHeader {
        version,
        kdf,
        iterations,
        salt,
        nonce,
        ciphertext_length,
        fingerprint,
    })
}

/// Decrypts an envelope. Errors on a wrong passphrase or any modified byte.
pub fn open(envelope: &[u8], password: &str) -> Result<Vec<u8>, String> {
    let header = inspect(envelope)?;
    if u32_at(envelope, HEADER_BYTES - 4) as usize != header.ciphertext_length {
        return Err("envelope header is inconsistent".to_string());
    }
    let aad = &envelope[..HEADER_BYTES];
    let ciphertext = &envelope[HEADER_BYTES..HEADER_BYTES + header.ciphertext_length];
    let tag = &envelope[HEADER_BYTES + header.ciphertext_length..];

    let key = key_from(password, &header.salt, header.iterations);
    gcm_decrypt(&key, &header.nonce, ciphertext, tag, aad)
        // Do not distinguish a bad password from a bad tag: both mean "no access".
        .map_err(|_| "could not open the envelope: wrong passphrase or corrupted data".to_string())
}

/// Re-encrypts under a new passphrase with a fresh salt and nonce.
pub fn rotate(
    envelope: &[u8],
    old_password: &str,
    new_password: &str,
    options: SealOptions,
) -> Result<Vec<u8>, String> {
    let plaintext = open(envelope, old_password)?;
    seal(&plaintext, new_password, options)
}

/// True when `password` opens the envelope; never errors for a wrong password.
pub fn unlocks(envelope: &[u8], password: &str) -> bool {
    open(envelope, password).is_ok()
}

/// UTF-8 text is the common payload; kept separate so callers do not repeat it.
pub fn seal_text(text: &str, password: &str, options: SealOptions) -> Result<Vec<u8>, String> {
    seal(&utf8_encode(text), password, options)
}

pub fn open_text(envelope: &[u8], password: &str) -> Result<String, String> {
    Ok(utf8_decode(&open(envelope, password)?))
}

/// The check's deterministic stand-in for a host CSPRNG (an LCG, seed 7).
fn lcg_source(seed: u32) -> impl FnMut(usize) -> Vec<u8> {
    let mut state = seed;
    move |count: usize| {
        let mut out = vec![0u8; count];
        for byte in out.iter_mut() {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *byte = (state >> 24) as u8;
        }
        out
    }
}
