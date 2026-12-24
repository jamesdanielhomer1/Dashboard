//! Makes and reads the HTTPS certificate.

use std::{fs, io::Write, os::unix::fs::OpenOptionsExt, path::Path, sync::Arc};

use rcgen::{CertificateParams, DnType, KeyPair, date_time_ymd};
use rustls::{
    ServerConfig,
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
};
use serde::Serialize;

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

/// What the page says about the certificate.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct About {
    /// The day it ends, as 2036-01-01.
    pub ends: String,
    /// Whether it was made here, and not by an authority that browsers know.
    pub own: bool,
}

pub fn about(dir: &Path) -> Result<About, String> {
    read_about(&read_chain(dir)?[0]).ok_or("the certificate is written in an unknown way".into())
}

/// Takes one value off the front of DER: its kind, what is in it, and the rest.
fn take(der: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&kind, der) = der.split_first()?;
    let (&first, mut der) = der.split_first()?;
    let mut length = usize::from(first);
    if first & 0x80 != 0 {
        let digits;
        (digits, der) = der.split_at_checked(usize::from(first & 0x7f))?;
        length = digits
            .iter()
            .try_fold(0usize, |n, d| Some(n.checked_mul(256)? + usize::from(*d)))?;
    }
    let (inside, rest) = der.split_at_checked(length)?;
    Some((kind, inside, rest))
}

fn read_about(der: &[u8]) -> Option<About> {
    let (_, whole, _) = take(der)?;
    let (_, signed, _) = take(whole)?;
    let (kind, _, after) = take(signed)?;
    // The version comes first, and may be left out.
    let after = if kind == 0xa0 { take(after)?.2 } else { after };
    let (_, _, after) = take(after)?;
    let (_, issuer, after) = take(after)?;
    let (_, time, after) = take(after)?;
    let (_, subject, _) = take(after)?;
    let (kind, ends, _) = take(take(time)?.2)?;
    let ends = std::str::from_utf8(ends).ok()?;
    // UTCTime has two digits for the year, from 1950 to 2049.
    let ends = match kind {
        0x17 if ends.get(..1)? >= "5" => format!("19{ends}"),
        0x17 => format!("20{ends}"),
        _ => ends.to_string(),
    };
    let (year, month, day) = (ends.get(..4)?, ends.get(4..6)?, ends.get(6..8)?);
    Some(About {
        ends: format!("{year}-{month}-{day}"),
        own: issuer == subject,
    })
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
        let year = 1970 + (crate::now() / 31_556_952_000) as i32 + 10;
        let ends = format!("{year}-01-01");
        assert_eq!(about(&dir).unwrap(), About { ends, own: true });
        let print = fingerprint(&dir).unwrap();
        assert_eq!(print.len(), 95);
        assert!(make(&dir, vec!["box".into()]).is_err());
        assert_eq!(fingerprint(&dir).unwrap(), print);
    }

    #[test]
    fn an_old_way_to_write_a_date_is_read() {
        let part = |kind: u8, inside: &[u8]| [&[kind, inside.len() as u8], inside].concat();
        let made = |ends: &[u8]| {
            let time = part(
                0x30,
                &[part(0x17, b"250101000000Z"), part(0x17, ends)].concat(),
            );
            let names = [part(0x30, b"a"), time, part(0x30, b"b")].concat();
            let signed = [part(2, b"1"), part(0x30, b""), names].concat();
            read_about(&part(0x30, &part(0x30, &signed)))
        };
        let about = made(b"270314000000Z").unwrap();
        assert_eq!((about.ends.as_str(), about.own), ("2027-03-14", false));
        assert_eq!(made(b"990314000000Z").unwrap().ends, "1999-03-14");
        assert_eq!(made(b"99"), None);
        // Cut off anywhere, it is refused and nothing breaks
        assert_eq!(take(&[0x30, 0x82, 1]), None);
        assert_eq!(take(&[0x30, 5, 1]), None);
        assert_eq!(
            take(&[0x30, 0x81, 1, 7, 8]),
            Some((0x30, &[7][..], &[8][..]))
        );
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
