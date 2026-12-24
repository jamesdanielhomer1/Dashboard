//! Asks a web address for its page, to say whether it answers and how fast. It only looks at
//! the first lines of the answer, and never sends anything about a person.

use std::{
    io::{self, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

use rustls::{
    ClientConfig, ClientConnection, DigitallySignedStruct, Error, SignatureScheme, StreamOwned,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{CryptoProvider, aws_lc_rs},
    pki_types::{CertificateDer, ServerName, UnixTime},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub secure: bool,
    pub status: u16,
    pub time: Duration,
    /// Something a browser shows, or a way to it.
    pub for_people: bool,
}

/// Home servers mostly make their own certificates. Nothing secret is sent, so any will do.
#[derive(Debug)]
struct AnyCertificate(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

static TLS: LazyLock<Arc<ClientConfig>> = LazyLock::new(|| {
    let provider = Arc::new(aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .expect("the TLS versions are built in")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyCertificate(provider)))
        .with_no_client_auth();
    Arc::new(config)
});

/// The status and headers of an answer, or nothing if it does not speak HTTP.
fn head(
    mut stream: impl Read + Write,
    host: &str,
    path: &str,
    until: Instant,
) -> io::Result<String> {
    // One write: some servers answer after the first piece they get.
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: dashboard\r\nAccept: text/html, */*\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes())?;
    stream.flush()?;
    let mut bytes = Vec::new();
    let mut piece = [0; 4096];
    while bytes.len() < 32 * 1024 && !bytes.windows(4).any(|end| end == b"\r\n\r\n") {
        if Instant::now() > until {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match stream.read(&mut piece) {
            Ok(0) => break,
            Ok(read) => bytes.extend_from_slice(&piece[..read]),
            // Some close without the proper goodbye after a whole answer.
            Err(error) if bytes.is_empty() => return Err(error),
            Err(_) => break,
        }
    }
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if !text.starts_with("HTTP/") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "it does not speak HTTP",
        ));
    }
    Ok(text)
}

fn page(head: &str, secure: bool, time: Duration) -> Option<Page> {
    let status: u16 = head.split(' ').nth(1)?.trim().parse().ok()?;
    let html = head
        .lines()
        .take_while(|line| !line.is_empty())
        .any(|line| {
            let (name, value) = line.split_once(':').unwrap_or_default();
            name.eq_ignore_ascii_case("content-type") && value.trim_start().starts_with("text/html")
        });
    Some(Page {
        secure,
        status,
        time,
        for_people: html || matches!(status, 300..=399 | 401),
    })
}

/// Asks once, with or without encryption.
fn ask(host: &str, port: u16, path: &str, secure: bool, limit: Duration) -> io::Result<Page> {
    let started = Instant::now();
    // Square brackets only belong in web addresses.
    let name = host.trim_start_matches('[').trim_end_matches(']');
    let addresses = (name, port).to_socket_addrs()?;
    let mut last = io::Error::other("this name has no address");
    let mut stream = None;
    for address in addresses.take(4) {
        match TcpStream::connect_timeout(&address, limit) {
            Ok(connected) => {
                stream = Some(connected);
                break;
            }
            Err(error) => last = error,
        }
    }
    let stream = stream.ok_or(last)?;
    stream.set_read_timeout(Some(limit))?;
    stream.set_write_timeout(Some(limit))?;
    let until = started + limit;
    let host_and_port = format!("{host}:{port}");
    let head = if secure {
        let name = ServerName::try_from(name.to_string()).map_err(io::Error::other)?;
        let tls = ClientConnection::new(TLS.clone(), name).map_err(io::Error::other)?;
        head(StreamOwned::new(tls, stream), &host_and_port, path, until)?
    } else {
        head(stream, &host_and_port, path, until)?
    };
    page(&head, secure, started.elapsed())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "it does not speak HTTP"))
}

/// Asks an address. If it is not known whether it uses encryption, both are tried.
pub fn probe(
    host: &str,
    port: u16,
    path: &str,
    secure: Option<bool>,
    limit: Duration,
) -> io::Result<Page> {
    if let Some(secure) = secure {
        return ask(host, port, path, secure, limit);
    }
    let plain = ask(host, port, path, false, limit);
    match &plain {
        // Many HTTPS servers answer plain requests with "bad request", others say nothing.
        Ok(page) if page.status != 400 => plain,
        Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => plain,
        _ => ask(host, port, path, true, limit).or(plain),
    }
}

#[cfg(test)]
pub mod tests {
    use std::{net::TcpListener, thread};

    use super::*;

    const LIMIT: Duration = Duration::from_secs(2);

    /// A server that gives the same answer to everyone. Returns its port.
    pub fn answering(answer: &'static str) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let _ = stream.read(&mut [0; 2048]);
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        port
    }

    #[test]
    fn a_web_page_is_told_from_other_things() {
        let ask = |answer| probe("127.0.0.1", answering(answer), "/", None, LIMIT);
        let page = ask("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\nhi").unwrap();
        assert_eq!(
            (page.status, page.secure, page.for_people),
            (200, false, true)
        );
        assert!(page.time < LIMIT);
        assert!(
            ask("HTTP/1.1 302 Found\r\nLocation: /web\r\n\r\n")
                .unwrap()
                .for_people
        );
        let json = ask("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\r\n{}").unwrap();
        assert!(!json.for_people);
        assert_eq!(ask("HTTP/1.1 503 No\r\n\r\n").unwrap().status, 503);
        assert!(ask("-ERR unknown command\r\n").is_err());
        assert!(ask("").is_err());
    }

    #[test]
    fn https_is_found_by_itself() {
        let made = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        let key = made.signing_key.serialize_der().try_into().unwrap();
        let config =
            rustls::ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![made.cert.der().clone()], key)
                .unwrap();
        let config = Arc::new(config);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let tls = rustls::ServerConnection::new(config.clone()).unwrap();
                let mut stream = StreamOwned::new(tls, stream);
                let _ = stream.read(&mut [0; 2048]);
                let _ = stream.write_all(b"HTTP/1.1 401 No\r\n\r\n");
                let _ = stream.flush();
            }
        });
        let page = probe("127.0.0.1", port, "/", None, LIMIT).unwrap();
        assert_eq!(
            (page.status, page.secure, page.for_people),
            (401, true, true)
        );
        assert!(probe("127.0.0.1", port, "/", Some(false), LIMIT).is_err());
    }

    #[test]
    fn silence_and_closed_ports_are_errors() {
        let silent = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = silent.local_addr().unwrap().port();
        let short = Duration::from_millis(200);
        assert!(probe("127.0.0.1", port, "/", Some(false), short).is_err());
        drop(silent);
        let error = probe("127.0.0.1", port, "/", None, short).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::ConnectionRefused);
    }

    /// Gives its pieces one by one, and then this error.
    struct Pieces(Vec<&'static str>, io::ErrorKind);

    impl Read for Pieces {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            if self.0.is_empty() {
                return Err(self.1.into());
            }
            let piece = self.0.remove(0).as_bytes();
            out[..piece.len()].copy_from_slice(piece);
            Ok(piece.len())
        }
    }

    impl Write for Pieces {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn an_answer_can_come_in_pieces_and_end_badly() {
        let read = |pieces: &[&'static str], until| {
            head(
                Pieces(pieces.to_vec(), io::ErrorKind::ConnectionReset),
                "h",
                "/",
                until,
            )
        };
        let soon = Instant::now() + LIMIT;
        let whole = read(&["HTTP/1.1 200 OK\r\n", "A: b\r\n\r\n", "never read"], soon);
        assert_eq!(whole.unwrap(), "HTTP/1.1 200 OK\r\nA: b\r\n\r\n");
        let cut = read(&["HTTP/1.1 204 None\r\n"], soon);
        assert_eq!(cut.unwrap(), "HTTP/1.1 204 None\r\n");
        let nothing = read(&[], soon).unwrap_err();
        assert_eq!(nothing.kind(), io::ErrorKind::ConnectionReset);
        let late = read(&["HTTP/1.1 200 OK\r\n"], Instant::now() - LIMIT).unwrap_err();
        assert_eq!(late.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn both_ways_are_only_tried_when_the_first_says_little() {
        // Counts how often someone connects.
        let counting = |answer: &'static str| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let (tell, told) = std::sync::mpsc::channel();
            thread::spawn(move || {
                for mut stream in listener.incoming().flatten() {
                    let _ = tell.send(());
                    let _ = stream.read(&mut [0; 2048]);
                    let _ = stream.write_all(answer.as_bytes());
                }
            });
            let page = probe("127.0.0.1", port, "/", None, LIMIT);
            (page.map(|page| page.status).ok(), told.try_iter().count())
        };
        assert_eq!(counting("HTTP/1.1 200 OK\r\n\r\n"), (Some(200), 1));
        assert_eq!(counting("HTTP/1.1 400 Bad\r\n\r\n"), (Some(400), 2));
    }
}
