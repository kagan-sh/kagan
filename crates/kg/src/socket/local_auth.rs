use std::fmt;

use super::host_token::constant_time_eq;

const NONCE_BYTES: usize = 32;

pub(crate) struct LocalUiAuth {
    nonce: [u8; NONCE_BYTES],
}

impl fmt::Debug for LocalUiAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LocalUiAuth([redacted])")
    }
}

impl Drop for LocalUiAuth {
    fn drop(&mut self) {
        zeroize_bytes(&mut self.nonce);
    }
}

impl Default for LocalUiAuth {
    fn default() -> Self {
        Self::new()
    }
}

impl LocalUiAuth {
    pub(crate) fn new() -> Self {
        Self {
            nonce: random_nonce(),
        }
    }

    pub(crate) fn issue_handshake_token(&self) -> String {
        kg_domain::hex::encode(&self.nonce)
    }

    pub(crate) fn verify(&self, presented: &str) -> bool {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut expected = [0_u8; NONCE_BYTES * 2];
        for (index, byte) in self.nonce.iter().copied().enumerate() {
            expected[index * 2] = DIGITS[usize::from(byte >> 4)];
            expected[index * 2 + 1] = DIGITS[usize::from(byte & 0x0f)];
        }
        let matches = constant_time_eq(&expected, presented.as_bytes());
        zeroize_bytes(&mut expected);
        matches
    }

    pub(crate) fn rotate(&mut self) {
        zeroize_bytes(&mut self.nonce);
        self.nonce = random_nonce();
    }
}

fn zeroize_bytes(bytes: &mut [u8]) {
    for byte in bytes {
        // SAFETY: `byte` is a valid, aligned, writable `u8` for the duration of the write.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

fn random_nonce() -> [u8; NONCE_BYTES] {
    let mut nonce = [0_u8; NONCE_BYTES];
    if getrandom::fill(&mut nonce).is_err() {
        std::process::abort();
    }
    nonce
}

#[cfg(test)]
mod tests {
    use super::super::host_token::HostToken;
    use super::*;

    fn flip_last(token: &str) -> String {
        let mut chars: Vec<char> = token.chars().collect();
        let last = chars.pop().unwrap();
        chars.push(if last == '0' { '1' } else { '0' });
        chars.into_iter().collect()
    }

    #[test]
    fn local_ui_auth_issues_and_verifies_ephemeral_tokens() {
        let mut auth = LocalUiAuth::new();
        let token = auth.issue_handshake_token();
        assert_eq!(token.len(), 64);
        assert!(token.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert!(auth.verify(&token));
        assert!(!auth.verify(&flip_last(&token)));
        assert!(!auth.verify(""));
        assert!(!auth.verify(&token[..63]));
        assert!(!auth.verify(&format!("{token}00")));
        assert_eq!(format!("{auth:?}"), "LocalUiAuth([redacted])");
        let default = LocalUiAuth::default();
        assert!(default.verify(&default.issue_handshake_token()));
        assert_ne!(default.issue_handshake_token(), token);
        auth.rotate();
        let rotated = auth.issue_handshake_token();
        assert_ne!(rotated, token);
        assert!(auth.verify(&rotated));
        assert!(!auth.verify(&token));
    }

    #[test]
    fn disk_host_token_never_verifies_as_local_ui_auth() {
        let dir = tempfile::tempdir().unwrap();
        let host = HostToken::load_or_create(dir.path()).unwrap();
        let on_disk = std::fs::read_to_string(dir.path().join("host.token"))
            .unwrap()
            .trim()
            .to_owned();
        let auth = LocalUiAuth::new();
        let token = auth.issue_handshake_token();
        assert!(host.matches(Some(&on_disk)));
        assert!(auth.verify(&token));
        assert!(!auth.verify(&on_disk));
        assert!(!auth.verify(host.as_str()));
    }

    #[test]
    fn local_ui_auth_production_code_touches_no_disk_or_environment() {
        let source = include_str!("local_auth.rs");
        let production = source.split("#[cfg(test)]").next().unwrap();
        assert!(!production.contains("std::fs"));
        assert!(!production.contains("std::env"));
        assert!(!production.contains("OpenOptions"));
        assert!(!production.contains("File::"));
        assert!(!production.contains("KG_"));
    }
}
