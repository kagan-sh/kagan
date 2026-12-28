use std::io;

use chacha20poly1305::{ChaCha20Poly1305, KeyInit as _, aead::Aead as _};
use zeroize::Zeroize as _;

const CIPHER_KEY_BYTES: usize = 32;

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub(super) struct CipherState {
    key: [u8; CIPHER_KEY_BYTES],
    nonce: u64,
}

impl CipherState {
    pub(super) fn new(key: [u8; CIPHER_KEY_BYTES]) -> Self {
        Self { key, nonce: 0 }
    }

    fn encrypt_at(&self, nonce: u64, plaintext: &[u8]) -> io::Result<Vec<u8>> {
        let ciphertext = ChaCha20Poly1305::new(&self.key.into())
            .encrypt(&nonce_bytes(nonce), plaintext)
            .map_err(|_| invalid("noise encryption failed"))?;
        Ok(ciphertext)
    }

    fn decrypt_at(&self, nonce: u64, ciphertext: &[u8]) -> io::Result<Vec<u8>> {
        ChaCha20Poly1305::new(&self.key.into())
            .decrypt(&nonce_bytes(nonce), ciphertext)
            .map_err(|_| invalid("noise frame authentication failed"))
    }

    pub(super) fn encrypt(&mut self, plaintext: &[u8]) -> io::Result<Vec<u8>> {
        if self.nonce == u64::MAX {
            return Err(invalid("noise nonce exhausted"));
        }
        let ciphertext = self.encrypt_at(self.nonce, plaintext)?;
        self.nonce += 1;
        Ok(ciphertext)
    }

    pub(super) fn decrypt(&mut self, ciphertext: &[u8]) -> io::Result<Vec<u8>> {
        if self.nonce == u64::MAX {
            return Err(invalid("noise nonce exhausted"));
        }
        let plaintext = self.decrypt_at(self.nonce, ciphertext)?;
        self.nonce += 1;
        Ok(plaintext)
    }

    pub(super) fn rekey(&mut self) -> io::Result<()> {
        let ciphertext = self.encrypt_at(u64::MAX, &[0u8; CIPHER_KEY_BYTES])?;
        let key = ciphertext
            .get(..CIPHER_KEY_BYTES)
            .ok_or_else(|| invalid("noise rekey produced a short key"))?;
        self.key.copy_from_slice(key);
        Ok(())
    }
}

impl Drop for CipherState {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}

fn nonce_bytes(nonce: u64) -> chacha20poly1305::Nonce {
    let mut bytes = [0u8; 12];
    bytes[4..].copy_from_slice(&nonce.to_le_bytes());
    bytes.into()
}
