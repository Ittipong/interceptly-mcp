//! Root certificate authority: created once, stored on disk, reused on every start.
//!
//! The proxy signs a short-lived certificate for each intercepted host with this CA.
//! A device only accepts those certificates after the user trusts `root-ca.pem`.

use std::fs;
use std::path::{Path, PathBuf};

use hudsucker::certificate_authority::RcgenAuthority;
use hudsucker::rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};
use hudsucker::rustls::crypto::aws_lc_rs;

const CERT_FILE: &str = "root-ca.pem";
const KEY_FILE: &str = "root-ca.key";
const COMMON_NAME: &str = "Mobile Debug Proxy Root CA";
/// How many per-host certificates the proxy keeps in memory.
const HOST_CERT_CACHE: u64 = 1_000;
/// Roughly ten years; the CA is regenerated only if its files are deleted.
const VALIDITY_DAYS: i64 = 3_650;

#[derive(Debug, thiserror::Error)]
pub enum CaError {
    #[error("could not read or write CA files in {dir}: {source}")]
    Io {
        dir: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("could not create or parse the root certificate: {0}")]
    Cert(#[from] hudsucker::rcgen::Error),
}

/// The root CA as PEM text, plus where its certificate lives on disk.
pub struct RootCa {
    cert_pem: String,
    key_pem: String,
    cert_path: PathBuf,
}

impl RootCa {
    /// Loads the CA from `dir`, or creates a new one there if it does not exist yet.
    pub fn load_or_create(dir: &Path) -> Result<Self, CaError> {
        let io_err = |source| CaError::Io {
            dir: dir.to_path_buf(),
            source,
        };
        let cert_path = dir.join(CERT_FILE);
        let key_path = dir.join(KEY_FILE);

        if cert_path.exists() && key_path.exists() {
            let cert_pem = fs::read_to_string(&cert_path).map_err(io_err)?;
            let key_pem = fs::read_to_string(&key_path).map_err(io_err)?;
            let ca = Self {
                cert_pem,
                key_pem,
                cert_path,
            };
            // Fail now, not on the first HTTPS request, if the files are damaged.
            ca.issuer()?;
            return Ok(ca);
        }

        fs::create_dir_all(dir).map_err(io_err)?;
        let (cert_pem, key_pem) = generate()?;
        write_private(&key_path, &key_pem).map_err(io_err)?;
        fs::write(&cert_path, &cert_pem).map_err(io_err)?;
        tracing::info!(path = %cert_path.display(), "created a new root CA");
        Ok(Self {
            cert_pem,
            key_pem,
            cert_path,
        })
    }

    /// Path of the PEM certificate that users install and trust on their devices.
    pub fn cert_path(&self) -> &Path {
        &self.cert_path
    }

    /// The PEM certificate, for serving it to devices.
    pub fn cert_pem(&self) -> &str {
        &self.cert_pem
    }

    /// SHA-256 of the CA's public key (SubjectPublicKeyInfo), base64: what Chrome's
    /// `--ignore-certificate-errors-spki-list` takes. Every site certificate the
    /// proxy makes uses this same key, so Chrome accepts them without installing the CA.
    pub fn spki_sha256(&self) -> Result<String, CaError> {
        use hudsucker::rcgen::PublicKeyData;
        let key = KeyPair::from_pem(&self.key_pem)?;
        let digest = ::aws_lc_rs::digest::digest(
            &::aws_lc_rs::digest::SHA256,
            &key.subject_public_key_info(),
        );
        Ok(crate::upstream::base64(digest.as_ref()))
    }

    fn issuer(&self) -> Result<Issuer<'static, KeyPair>, CaError> {
        let key = KeyPair::from_pem(&self.key_pem)?;
        Ok(Issuer::from_ca_cert_pem(&self.cert_pem, key)?)
    }

    pub(crate) fn authority(&self) -> Result<RcgenAuthority, CaError> {
        Ok(RcgenAuthority::new(
            self.issuer()?,
            HOST_CERT_CACHE,
            aws_lc_rs::default_provider(),
        ))
    }
}

fn generate() -> Result<(String, String), hudsucker::rcgen::Error> {
    let mut params = CertificateParams::default();
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, COMMON_NAME);
    name.push(DnType::OrganizationName, "Mobile Debug Proxy");
    params.distinguished_name = name;
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    let now = time::OffsetDateTime::now_utc();
    params.not_before = now - time::Duration::days(1);
    params.not_after = now + time::Duration::days(VALIDITY_DAYS);

    let key = KeyPair::generate()?;
    let cert = params.self_signed(&key)?;
    Ok((cert.pem(), key.serialize_pem()))
}

/// Writes the private key so only the current user can read it (Unix); Windows
/// keeps the default per-user permissions of the app data folder.
fn write_private(path: &Path, contents: &str) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(contents.as_bytes())
    }
    #[cfg(not(unix))]
    {
        fs::write(path, contents)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_then_reloads_the_same_ca() {
        let dir = tempfile::tempdir().unwrap();
        let first = RootCa::load_or_create(dir.path()).unwrap();
        let second = RootCa::load_or_create(dir.path()).unwrap();
        assert_eq!(first.cert_pem(), second.cert_pem());
        assert!(first.cert_pem().starts_with("-----BEGIN CERTIFICATE-----"));
        first.authority().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn private_key_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        RootCa::load_or_create(dir.path()).unwrap();
        let mode = fs::metadata(dir.path().join(KEY_FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
