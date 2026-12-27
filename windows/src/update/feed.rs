//! The update feed: `agterm-windows.json` on the latest GitHub release, written by
//! `scripts/windows-feed.sh`. It holds the release as a JSON string and that string's Ed25519
//! signature by the key the Mac app's updates are signed with (Sparkle's), so the version, the
//! download's address and its hash can't be changed by anyone without that key.

use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::Deserialize;

/// SUPublicEDKey in scripts/bundle.sh. A test build can carry another (build.rs, AGTERM_UPDATE_KEY).
pub const PUBLIC_KEY: &str = env!("AGTERM_UPDATE_KEY");
pub const FEED_URL: &str = env!("AGTERM_UPDATE_FEED");

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub size: u64,
    /// Lowercase hex.
    pub sha256: String,
    /// The version's section of CHANGELOG.md.
    #[serde(default)]
    pub notes: String,
}

#[derive(Deserialize)]
struct Envelope {
    release: String,
    signature: String,
}

/// The release in `body`, if `key` (base64) signed it.
pub fn verify(body: &str, key: &str) -> Result<Release, String> {
    let bad = |what: &str| format!("The update feed {what}.");
    let envelope: Envelope = serde_json::from_str(body).map_err(|_| bad("couldn't be read"))?;
    let key: [u8; 32] = STANDARD.decode(key).ok().and_then(|k| k.try_into().ok()).ok_or("agterm's update key is damaged.")?;
    let key = VerifyingKey::from_bytes(&key).map_err(|_| "agterm's update key is damaged.")?;
    let signature = STANDARD.decode(envelope.signature.trim()).ok().and_then(|s| Signature::from_slice(&s).ok()).ok_or_else(|| bad("has no valid signature"))?;
    key.verify_strict(envelope.release.as_bytes(), &signature).map_err(|_| bad("isn't signed by agterm, so it was ignored"))?;
    serde_json::from_str(&envelope.release).map_err(|_| bad("couldn't be read"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn envelope(release: &str, signer: &SigningKey) -> String {
        serde_json::json!({"release": release, "signature": STANDARD.encode(signer.sign(release.as_bytes()).to_bytes())}).to_string()
    }

    #[test]
    fn takes_only_what_the_key_signed() {
        let signer = SigningKey::generate(&mut rand_core::OsRng);
        let key = STANDARD.encode(signer.verifying_key().to_bytes());
        let release = r#"{"version":"1.6.0","url":"https://x/a.zip","size":3,"sha256":"ab"}"#;
        assert_eq!(verify(&envelope(release, &signer), &key).unwrap().version, "1.6.0");
        let changed = envelope(release, &signer).replace("1.6.0", "9.6.0");
        assert!(verify(&changed, &key).unwrap_err().contains("isn't signed by agterm"));
        let other = SigningKey::generate(&mut rand_core::OsRng);
        assert!(verify(&envelope(release, &other), &key).is_err());
        assert!(verify("<html>", &key).is_err());
    }

    #[test]
    fn ships_with_a_usable_key() {
        assert_eq!(STANDARD.decode(PUBLIC_KEY).unwrap().len(), 32);
        assert!(verify(r#"{"release":"{}","signature":""}"#, PUBLIC_KEY).unwrap_err().contains("signature"));
    }
}
