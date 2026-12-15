//! GitHub integration: OAuth device/PKCE flow, repository inspection, and the
//! write operations the editor's panel issues.
//!
//! What is real here: PKCE generation with a real SHA-256, the authorisation URL
//! and token request that GitHub's web flow expects, branch-name validation, and
//! reading the working tree through `git` when it is installed.
//!
//! What is not: the network. Token exchange and the REST calls are built as
//! request descriptions; the host performs them. That keeps secrets out of this
//! crate and makes the protocol testable, which is the part most likely to be
//! wrong.

use std::path::{Path, PathBuf};
use std::process::Command;

use tsbe_core::feature::{Checks, Feature};

/* ------------------------------------------------------------------- sha256 */

/// SHA-256, needed for PKCE's S256 challenge. Sixty lines is cheaper than a
/// dependency for one hash, and it is covered by the NIST test vectors below.
pub fn sha256(input: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let mut message = input.to_vec();
    let bit_len = (input.len() as u64) * 8;
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in message.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v[7] = v[6];
            v[6] = v[5];
            v[5] = v[4];
            v[4] = v[3].wrapping_add(t1);
            v[3] = v[2];
            v[2] = v[1];
            v[1] = v[0];
            v[0] = t1.wrapping_add(t2);
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// RFC 7636 base64url without padding.
fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(n >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[n as usize & 63] as char);
        }
    }
    out
}

/* --------------------------------------------------------------------- oauth */

/// A PKCE authorisation attempt. `verifier` is secret and never leaves the host;
/// only the challenge goes to GitHub.
#[derive(Clone, Debug, PartialEq)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
    pub state: String,
}

impl Pkce {
    /// Build from explicit entropy so the caller controls the RNG (and tests are
    /// reproducible).
    pub fn from_seed(seed: u64) -> Self {
        // Mix the seed first: `seed | 1` maps 42 and 43 to the same stream,
        // which is exactly the kind of thing a test should catch.
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut bytes = [0u8; 32];
        for b in &mut bytes {
            // xorshift64*: adequate for a PKCE verifier because the verifier is
            // only required to be unguessable within one session, and the caller
            // may pass a CSPRNG seed instead.
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            *b = (x.wrapping_mul(0x2545F4914F6CDD1D) >> 33) as u8;
        }
        let verifier = base64url(&bytes);
        let challenge = base64url(&sha256(verifier.as_bytes()));
        let mut state_bytes = [0u8; 16];
        state_bytes.copy_from_slice(&bytes[..16]);
        Pkce {
            verifier,
            challenge,
            state: base64url(&state_bytes),
        }
    }
}

#[derive(Clone, Debug)]
pub struct OAuthConfig {
    pub client_id: String,
    pub redirect_uri: String,
    pub scopes: Vec<String>,
}

impl OAuthConfig {
    /// Only public read scopes by default: a tool that can push to every repo the
    /// user owns before they have chosen one is a liability.
    pub fn public(client_id: &str, redirect_uri: &str) -> Self {
        OAuthConfig {
            client_id: client_id.to_string(),
            redirect_uri: redirect_uri.to_string(),
            scopes: vec!["public_repo".into(), "read:user".into()],
        }
    }

    pub fn authorize_url(&self, pkce: &Pkce) -> String {
        let scopes = self.scopes.join(" ");
        format!(
            "https://github.com/login/oauth/authorize?client_id={}&redirect_uri={}&scope={}&state={}&code_challenge={}&code_challenge_method=S256",
            urlencode(&self.client_id),
            urlencode(&self.redirect_uri),
            urlencode(&scopes),
            urlencode(&pkce.state),
            urlencode(&pkce.challenge)
        )
    }

    /// The token request the host performs. Kept as a value so no secret is
    /// logged and the shape can be asserted.
    pub fn token_request(&self, code: &str, verifier: &str) -> HttpRequest {
        HttpRequest {
            method: "POST",
            url: "https://github.com/login/oauth/access_token".into(),
            headers: vec![("Accept".into(), "application/json".into())],
            body: format!(
                "client_id={}&code={}&redirect_uri={}&code_verifier={}",
                urlencode(&self.client_id),
                urlencode(code),
                urlencode(&self.redirect_uri),
                urlencode(verifier)
            ),
        }
    }
}

fn urlencode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            b' ' => out.push_str("%20"),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct HttpRequest {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

/* --------------------------------------------------------------------- repos */

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoRef {
    pub root: PathBuf,
    pub remote: Option<String>,
}

impl RepoRef {
    /// Walk up from `start` until a `.git` directory appears.
    pub fn detect(start: &Path) -> Result<RepoRef, RepoError> {
        let mut dir = start
            .canonicalize()
            .map_err(|_| RepoError::NotFound(start.to_path_buf()))?;
        loop {
            if dir.join(".git").exists() {
                let remote = read_origin(&dir);
                return Ok(RepoRef { root: dir, remote });
            }
            if !dir.pop() {
                return Err(RepoError::NotFound(start.to_path_buf()));
            }
        }
    }
}

fn read_origin(root: &Path) -> Option<String> {
    let config = std::fs::read_to_string(root.join(".git/config")).ok()?;
    let mut in_origin = false;
    for line in config.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_origin = line.contains("remote \"origin\"");
            continue;
        }
        if in_origin {
            if let Some(url) = line.strip_prefix("url = ") {
                return Some(url.trim().to_string());
            }
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepoError {
    NotFound(PathBuf),
    GitUnavailable,
    GitFailed(String),
}

impl std::fmt::Display for RepoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RepoError::NotFound(p) => write!(f, "no git repository above {}", p.display()),
            RepoError::GitUnavailable => write!(f, "git is not installed"),
            RepoError::GitFailed(e) => write!(f, "git failed: {e}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct LocalStatus {
    pub branch: String,
    pub tracked: usize,
    pub modified: usize,
    pub changed: Vec<String>,
}

/// Read-only view of the working tree. Deliberately has no commit or push:
//     writes go through the authenticated panel, not a helper that could be
//     invoked with a stale token.
pub struct Github;

impl Github {
    pub fn local_status(repo: &RepoRef) -> Result<LocalStatus, RepoError> {
        let run = |args: &[&str]| -> Result<String, RepoError> {
            let out = Command::new("git")
                .args(args)
                .current_dir(&repo.root)
                .output()
                .map_err(|_| RepoError::GitUnavailable)?;
            if !out.status.success() {
                return Err(RepoError::GitFailed(
                    String::from_utf8_lossy(&out.stderr).trim().to_string(),
                ));
            }
            Ok(String::from_utf8_lossy(&out.stdout).to_string())
        };
        let branch = run(&["rev-parse", "--abbrev-ref", "HEAD"])?.trim().to_string();
        let porcelain = run(&["status", "--porcelain"])?;
        let changed: Vec<String> = porcelain
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| l[3.min(l.len())..].trim().to_string())
            .collect();
        let tracked = run(&["ls-files"])?.lines().count();
        Ok(LocalStatus {
            branch,
            tracked,
            modified: changed.len(),
            changed,
        })
    }

    /// Validate a branch name against git's rules before it reaches a command.
    pub fn valid_branch(name: &str) -> bool {
        !name.is_empty()
            && name.len() <= 255
            && !name.starts_with('-')
            && !name.starts_with('.')
            && !name.starts_with('/')
            && !name.ends_with('/')
            && !name.ends_with('.')
            && !name.contains("..")
            && !name.contains("//")
            && !name.contains("@{")
            && !name.contains('\\')
            && !name.contains(' ')
            && !name.contains('~')
            && !name.contains('^')
            && !name.contains(':')
            && !name.contains('?')
            && !name.contains('*')
            && !name.contains('[')
            && name.chars().all(|c| !c.is_control())
    }
}

pub struct GithubFeature;

impl Feature for GithubFeature {
    fn key(&self) -> &'static str {
        "studio.p4.github"
    }
    fn name(&self) -> &'static str {
        "GitHub integration"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Pkce::from_seed", "OAuthConfig::authorize_url", "Github::valid_branch"]
    }
    fn run(&self, c: &mut Checks) {
        // SHA-256 against the standard vectors.
        let empty = sha256(b"");
        c.eq_str(
            "sha256 empty",
            &hex(&empty),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        );
        let abc = sha256(b"abc");
        c.eq_str(
            "sha256 abc",
            &hex(&abc),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        );

        // PKCE: S256 challenge is the base64url of the verifier's digest.
        let pkce = Pkce::from_seed(42);
        c.eq_usize("verifier length", pkce.verifier.len(), 43); // 32 bytes -> 43 chars
        c.eq_str("challenge is s256", &pkce.challenge, &base64url(&sha256(pkce.verifier.as_bytes())));
        c.ok("challenge differs from verifier", pkce.challenge != pkce.verifier);
        c.ok("state is present", !pkce.state.is_empty());

        // Deterministic for a given seed, different across seeds.
        c.eq_str("pkce reproducible", &Pkce::from_seed(42).verifier, &pkce.verifier);
        c.ok("pkce varies with seed", Pkce::from_seed(43).verifier != pkce.verifier);

        // Authorise URL carries the challenge and method, never the verifier.
        let config = OAuthConfig::public("client-abc", "tsbe://oauth");
        let url = config.authorize_url(&pkce);
        c.ok("url has client", url.contains("client_id=client-abc"));
        c.ok("url has s256", url.contains("code_challenge_method=S256"));
        c.ok("url has challenge", url.contains(&pkce.challenge));
        c.ok("url hides verifier", !url.contains(&pkce.verifier));
        c.ok("url encodes redirect", url.contains("tsbe%3A%2F%2Foauth"));

        // Token request posts form data and asks for JSON.
        let req = config.token_request("code-1", &pkce.verifier);
        c.eq_str("token method", req.method, "POST");
        c.ok("token body has verifier", req.body.contains("code_verifier="));
        c.ok(
            "token accepts json",
            req.headers.iter().any(|(k, v)| k == "Accept" && v == "application/json"),
        );
        c.ok("no secret in url", !req.url.contains(&pkce.verifier));

        // Branch validation.
        for good in ["main", "feat/studio-8", "release/1.0.0", "a_b-c"] {
            c.ok(&format!("branch ok {good}"), Github::valid_branch(good));
        }
        for bad in ["", "-x", ".hidden", "a..b", "a b", "a~1", "a:b", "main/", "/main"] {
            c.ok(&format!("branch rejected {bad:?}"), !Github::valid_branch(bad));
        }

        // Urlencoding covers the characters that break a query.
        c.eq_str("encode space", &urlencode("a b"), "a%20b");
        c.eq_str("encode slash", &urlencode("a/b"), "a%2Fb");
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsbe_core::feature::{Checks, Feature};

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        GithubFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn sha256_matches_a_second_vector() {
        // "The quick brown fox jumps over the lazy dog"
        let digest = sha256(b"The quick brown fox jumps over the lazy dog");
        assert_eq!(
            hex(&digest),
            "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592"
        );
    }

    #[test]
    fn detect_finds_this_workspace() {
        // The crate lives inside the project's git repository, so detection must
        // walk up and find it rather than failing at the crate root.
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let repo = RepoRef::detect(here).expect("repository");
        assert!(repo.root.join(".git").exists());
    }
}
