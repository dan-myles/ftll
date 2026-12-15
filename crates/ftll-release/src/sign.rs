//! Signing a release's checksums as the release workflow does (`minisign -S -t "ftll <tag>"`), for
//! tests that publish their own releases with a throwaway key.

/// A throwaway minisign Ed25519 keypair.
pub struct Keys {
    public: minisign::PublicKey,
    secret: minisign::SecretKey,
}

impl Keys {
    pub fn generate() -> Self {
        let pair = minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)
            .expect("a keypair");
        Self {
            public: pair.pk,
            secret: pair.sk,
        }
    }

    /// The public key, minisign's base64, as [`crate::Source::with_key`] and
    /// [`crate::KEY_ENV`] take it.
    pub fn public(&self) -> String {
        self.public.to_base64()
    }

    /// A signature of `data` with trusted comment `trusted`: a `.minisig` file's text.
    pub fn sign(&self, data: &[u8], trusted: &str) -> String {
        minisign::sign(Some(&self.public), &self.secret, data, Some(trusted), None)
            .expect("signing")
            .into_string()
    }
}

/// `sha256sum`'s output for `files`.
pub fn sums(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut out = String::new();
    for (name, body) in files {
        let sum: String = Sha256::digest(body).iter().map(|b| format!("{b:02x}")).collect();
        out.push_str(&format!("{sum}  {name}\n"));
    }
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Error, verify_sums};

    #[test]
    fn only_sums_signed_by_the_key_for_this_release_verify() {
        let keys = Keys::generate();
        let files = vec![("ftll-x.tar.gz".to_owned(), b"build".to_vec())];
        let body = sums(&files);
        let signature = keys.sign(&body, "ftll v0.1.1");

        let good = verify_sums(&body, &signature, &keys.public(), "v0.1.1").unwrap();
        assert_eq!(good.get("ftll-x.tar.gz").map(str::len), Some(64));
        // Edited checksums.
        let mut edited = body.clone();
        edited[0] = if edited[0] == b'0' { b'1' } else { b'0' };
        assert!(matches!(
            verify_sums(&edited, &signature, &keys.public(), "v0.1.1"),
            Err(Error::BadSignature(_))
        ));
        // Another key.
        let other = Keys::generate();
        assert!(verify_sums(&body, &signature, &other.public(), "v0.1.1").is_err());
        // A real signature for another release.
        assert!(matches!(
            verify_sums(&body, &signature, &keys.public(), "v0.1.2"),
            Err(Error::WrongRelease { .. })
        ));
        // FTLL's own key doesn't take a throwaway's signature.
        assert!(verify_sums(&body, &signature, crate::PUBLIC_KEY, "v0.1.1").is_err());
    }
}
