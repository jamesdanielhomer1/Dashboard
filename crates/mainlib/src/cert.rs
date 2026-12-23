//! Makes and reads the HTTPS certificate.

use std::{fs, io::Write, os::unix::fs::OpenOptionsExt, path::Path, sync::Arc};

use rcgen::{CertificateParams, DnType, KeyPair, date_time_ymd};
use rustls::{
    ServerConfig,
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
};

const CERT: &str = "cert.pem";
const KEY: &str = "key.pem";

/// Writes a new certificate for `names` into `dir`. It never replaces one that is there.
pub fn make(dir: &Path, names: Vec<String>) -> Result<(), String> {
    let (cert, key) = (dir.join(CERT), dir.join(KEY));
    if cert.exists() || key.exists() {
        return Err(format!("{} already has a certificate", dir.display()));
    }
    let pair = KeyPair::generate().map_err(|e| e.to_string())?;
    let first = names.first().cloned().unwrap_or_default();
    let mut params = CertificateParams::new(names).map_err(|e| e.to_string())?;
    params.distinguished_name.push(DnType::CommonName, first);
    let year = 1970 + (crate::now() / 31_556_952_000) as i32;
    params.not_before = date_time_ymd(year - 1, 1, 1);
    params.not_after = date_time_ymd(year + 10, 1, 1);
    let made = params.self_signed(&pair).map_err(|e| e.to_string())?;
    let write = |file: &Path, text: &str, mode| {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(file)
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .map_err(|e| format!("could not write {}: {e}", file.display()))
    };
    write(&key, &pair.serialize_pem(), 0o640)?;
    write(&cert, &made.pem(), 0o644)
}

fn read_chain(dir: &Path) -> Result<Vec<CertificateDer<'static>>, String> {
    let file = dir.join(CERT);
    let chain: Result<Vec<_>, _> = CertificateDer::pem_file_iter(&file)
        .map_err(|e| format!("could not read {}: {e}", file.display()))?
        .collect();
    let chain = chain.map_err(|e| format!("could not read {}: {e}", file.display()))?;
    if chain.is_empty() {
        return Err(format!("{} has no certificate in it", file.display()));
    }
    Ok(chain)
}

/// SHA-256 of the certificate, written the way browsers show it.
pub fn fingerprint(dir: &Path) -> Result<String, String> {
    let chain = read_chain(dir)?;
    let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &chain[0]);
    let pairs: Vec<_> = hash.as_ref().iter().map(|b| format!("{b:02X}")).collect();
    Ok(pairs.join(":"))
}

pub fn server_config(dir: &Path) -> Result<Arc<ServerConfig>, String> {
    let file = dir.join(KEY);
    let key = PrivateKeyDer::from_pem_file(&file)
        .map_err(|e| format!("could not read {}: {e}", file.display()))?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_single_cert(read_chain(dir)?, key)
        .map_err(|e| format!("the certificate and key do not work together: {e}"))?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn makes_one_certificate_and_keeps_it() {
        let dir = temp_dir();
        assert!(server_config(&dir).is_err());
        make(&dir, vec!["box".into(), "192.0.2.4".into()]).unwrap();
        server_config(&dir).unwrap();
        let mode = fs::metadata(dir.join(KEY)).unwrap().permissions().mode();
        assert_eq!(mode & 0o007, 0, "others can read the key");
        let print = fingerprint(&dir).unwrap();
        assert_eq!(print.len(), 95);
        assert!(make(&dir, vec!["box".into()]).is_err());
        assert_eq!(fingerprint(&dir).unwrap(), print);
    }

    #[test]
    fn a_key_for_another_certificate_is_refused() {
        let (a, b) = (temp_dir(), temp_dir());
        make(&a, vec!["a".into()]).unwrap();
        make(&b, vec!["b".into()]).unwrap();
        fs::copy(a.join(KEY), b.join(KEY)).unwrap();
        assert!(server_config(&b).is_err());
        fs::write(b.join(CERT), "").unwrap();
        assert!(server_config(&b).unwrap_err().contains("no certificate"));
    }
}
