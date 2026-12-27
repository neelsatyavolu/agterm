//! How one of your computers hands another its pairing code through agterm Teams without the server
//! being able to read it (docs/my-machines.md); the Mac's side is `LinkSeal.swift`. The asking
//! computer sends a one-time X25519 key, and the other seals its code to that key.
//! Sealed: base64url of the sealer's own one-time key (32 bytes), then AES-256-GCM's nonce, text and tag.

use crate::crypto::{base64url, base64url_decode};
use openssl::derive::Deriver;
use openssl::error::ErrorStack;
use openssl::hash::MessageDigest;
use openssl::pkey::{Id, PKey, Private};
use openssl::rand::rand_bytes;
use openssl::sha::sha256;
use openssl::sign::Signer;
use openssl::symm::{decrypt_aead, encrypt_aead, Cipher};

const INFO: &[u8] = b"agterm-link-v1";
const KEY: usize = 32;
const NONCE: usize = 12;
const TAG: usize = 16;
/// No 0, 1, I or O, which look alike.
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

pub struct Asker {
    key: PKey<Private>,
}

impl Asker {
    pub fn new() -> Result<Asker, ErrorStack> {
        Ok(Asker { key: PKey::generate_x25519()? })
    }

    /// Sent with the request.
    pub fn public_key(&self) -> Result<String, ErrorStack> {
        Ok(base64url(&self.key.raw_public_key()?))
    }

    /// The text sealed to this key; None if it was sealed to another or changed on the way.
    pub fn open(&self, sealed: &str) -> Option<String> {
        let data = base64url_decode(sealed)?;
        if data.len() < KEY + NONCE + TAG {
            return None;
        }
        let (theirs, rest) = data.split_at(KEY);
        let (nonce, rest) = rest.split_at(NONCE);
        let (text, tag) = rest.split_at(rest.len() - TAG);
        let key = shared(&self.key, theirs, &self.key.raw_public_key().ok()?, theirs).ok()?;
        String::from_utf8(decrypt_aead(Cipher::aes_256_gcm(), &key, Some(nonce), &[], text, tag).ok()?).ok()
    }
}

pub fn seal(text: &str, public_key: &str) -> Option<String> {
    let asker = base64url_decode(public_key).filter(|k| k.len() == KEY)?;
    let mine = PKey::generate_x25519().ok()?;
    let my_public = mine.raw_public_key().ok()?;
    let key = shared(&mine, &asker, &asker, &my_public).ok()?;
    let (mut nonce, mut tag) = ([0u8; NONCE], [0u8; TAG]);
    rand_bytes(&mut nonce).ok()?;
    let sealed = encrypt_aead(Cipher::aes_256_gcm(), &key, Some(&nonce), &[], text.as_bytes(), &mut tag).ok()?;
    Some(base64url(&[&my_public[..], &nonce, &sealed, &tag].concat()))
}

/// "K7QF-2MXA", shown on both computers: the same key gives the same code, so a request that isn't
/// yours, or a key swapped on the way, shows another.
pub fn match_code(public_key: &str) -> String {
    let bits = sha256(public_key.as_bytes())[..5].iter().fold(0u64, |acc, b| acc << 8 | u64::from(*b));
    let letters: String = (0..8).map(|i| ALPHABET[(bits >> (35 - 5 * i) & 31) as usize] as char).collect();
    format!("{}-{}", &letters[..4], &letters[4..])
}

/// HKDF-SHA256 of the X25519 secret, salted with both public keys; one block is the 32 bytes needed.
fn shared(mine: &PKey<Private>, theirs: &[u8], asker: &[u8], sealer: &[u8]) -> Result<Vec<u8>, ErrorStack> {
    let theirs = PKey::public_key_from_raw_bytes(theirs, Id::X25519)?;
    let mut deriver = Deriver::new(mine)?;
    deriver.set_peer(&theirs)?;
    let extracted = hmac(&[asker, sealer].concat(), &deriver.derive_to_vec()?)?;
    hmac(&extracted, &[INFO, &[1]].concat())
}

fn hmac(key: &[u8], data: &[u8]) -> Result<Vec<u8>, ErrorStack> {
    let key = PKey::hmac(key)?;
    let mut signer = Signer::new(MessageDigest::sha256(), &key)?;
    signer.update(data)?;
    signer.sign_to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_asker_reads_it() {
        let asker = Asker::new().unwrap();
        let sealed = seal("agterm-mac:abc", &asker.public_key().unwrap()).unwrap();
        assert_eq!(asker.open(&sealed).as_deref(), Some("agterm-mac:abc"));
        assert_eq!(Asker::new().unwrap().open(&sealed), None);
        let mut changed = sealed.into_bytes();
        changed[60] = if changed[60] == b'A' { b'B' } else { b'A' };
        assert_eq!(asker.open(&String::from_utf8(changed).unwrap()), None);
        assert_eq!(asker.open("short"), None);
        assert_eq!(seal("x", "nonsense"), None);
    }

    /// The key and the sealed text are from `LinkSealTests.swift`.
    #[test]
    fn reads_what_a_mac_sealed() {
        let raw: Vec<u8> = (1..=32).collect();
        let asker = Asker { key: PKey::private_key_from_raw_bytes(&raw, Id::X25519).unwrap() };
        assert_eq!(asker.public_key().unwrap(), "B6N8vBQgk8i3VdwbEOhstCY3StFqqFPtC9_AsrhtHHw");
        assert_eq!(match_code(&asker.public_key().unwrap()), "LWXR-4BQ4");
        let sealed = "kfqltOPYNCJ1kTvyWNyUdBXa-5F3rSUWoOjfpbTel2DX310Og6Gw_Ownd1cAOYDwS9ceX5njHq0ISaZ5QWW0V226TtaAX8Q0Mc0FlnA5dg";
        assert_eq!(asker.open(sealed).as_deref(), Some("agterm-mac:from-mac"));
        println!("SEAL {}", seal("agterm-mac:from-pc", &asker.public_key().unwrap()).unwrap());
    }
}
