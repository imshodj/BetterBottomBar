//! Encryption for plugins. Certificates are checked as a browser does. Things at home, such as a UniFi
//! console, make their own, which no one vouches for: the user may trust such a one, and from then on
//! that address is talked to only while it answers with exactly that certificate.

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, RootCertStore, SignatureScheme, StreamOwned};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use ureq::unversioned::transport::{Buffers, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout, Transport, TransportAdapter};

/// The certificates the user trusts, by address (`192.168.1.1:443`), as SHA-256.
#[derive(Debug, Default)]
pub struct Pins {
    file: PathBuf,
    known: Mutex<BTreeMap<String, String>>,
    /// Those that were refused at the last try.
    refused: Mutex<BTreeMap<String, String>>,
}

pub fn origin(u: &url::Url) -> String {
    format!("{}:{}", u.host_str().unwrap_or_default().to_lowercase(), u.port_or_known_default().unwrap_or(443))
}

impl Pins {
    pub fn open(file: PathBuf) -> Pins {
        let known = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Pins { file, known: Mutex::new(known), refused: Default::default() }
    }
    pub fn known(&self, at: &str) -> Option<String> {
        self.known.lock().unwrap().get(at).cloned()
    }
    pub fn refused(&self, at: &str) -> Option<String> {
        self.refused.lock().unwrap().get(at).cloned()
    }
    pub fn trust(&self, at: &str, print: &str) -> Result<(), String> {
        let mut k = self.known.lock().unwrap();
        k.insert(at.into(), print.into());
        self.refused.lock().unwrap().remove(at);
        let text = serde_json::to_string(&*k).map_err(|e| e.to_string())?;
        crate::write_private(&self.file, text.as_bytes()).map_err(|e| format!("could not save: {e}"))
    }
}

/// The usual check first, then whether it is the one that was trusted for this address.
#[derive(Debug)]
struct Check {
    at: String,
    usual: Arc<WebPkiServerVerifier>,
    pins: Arc<Pins>,
}
impl ServerCertVerifier for Check {
    fn verify_server_cert(&self, cert: &CertificateDer<'_>, more: &[CertificateDer<'_>], name: &ServerName<'_>, ocsp: &[u8], now: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        let r = self.usual.verify_server_cert(cert, more, name, ocsp, now);
        if r.is_ok() {
            self.pins.refused.lock().unwrap().remove(&self.at);
            return r;
        }
        let print: String = Sha256::digest(cert).iter().map(|b| format!("{b:02x}")).collect();
        if self.pins.known(&self.at).as_ref() == Some(&print) {
            self.pins.refused.lock().unwrap().remove(&self.at);
            return Ok(ServerCertVerified::assertion());
        }
        self.pins.refused.lock().unwrap().insert(self.at.clone(), print);
        r
    }
    // Whoever answers still has to prove that the certificate is theirs.
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.usual.verify_tls12_signature(m, c, d)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.usual.verify_tls13_signature(m, c, d)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.usual.supported_verify_schemes()
    }
}

/// Puts encryption on a connection, as ureq's own does, but with this check.
#[derive(Debug)]
pub struct Own {
    provider: Arc<rustls::crypto::CryptoProvider>,
    usual: Arc<WebPkiServerVerifier>,
    pins: Arc<Pins>,
}
impl Own {
    #[allow(deprecated)] // ring, because it builds everywhere without a C++ toolchain and cmake
    pub fn new(pins: Arc<Pins>) -> Own {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let roots = Arc::new(RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() });
        let usual = WebPkiServerVerifier::builder_with_provider(roots, provider.clone()).build().expect("root certificates");
        Own { provider, usual, pins }
    }
}
impl<In: Transport> Connector<In> for Own {
    type Out = Either<In, Tls>;
    fn connect(&self, d: &ConnectionDetails, below: Option<In>) -> Result<Option<Self::Out>, ureq::Error> {
        let Some(below) = below else { return Ok(None) };
        if !d.needs_tls() {
            return Ok(Some(Either::A(below)));
        }
        let bad = |_| ureq::Error::Tls("not a name or address");
        let host = d.uri.host().unwrap_or_default().trim_start_matches('[').trim_end_matches(']').to_string();
        let at = url::Url::parse(&d.uri.to_string()).map(|u| origin(&u)).map_err(|_| ureq::Error::Tls("not an address"))?;
        let check = Arc::new(Check { at, usual: self.usual.clone(), pins: self.pins.clone() });
        let config = ClientConfig::builder_with_provider(self.provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(|_| ureq::Error::Tls("no protocol version"))?
            .dangerous()
            .with_custom_certificate_verifier(check)
            .with_no_client_auth();
        let mut conn = ClientConnection::new(Arc::new(config), ServerName::try_from(host).map_err(bad)?)?;
        let mut sock = TransportAdapter::new(below.boxed(), d.current_time.clone());
        sock.set_timeout(d.timeout);
        conn.complete_io(&mut sock)?;
        let buffers = LazyBuffers::new(d.config.input_buffer_size(), d.config.output_buffer_size());
        Ok(Some(Either::B(Tls { buffers, stream: StreamOwned { conn, sock } })))
    }
}

pub struct Tls {
    buffers: LazyBuffers,
    stream: StreamOwned<ClientConnection, TransportAdapter>,
}
impl std::fmt::Debug for Tls {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tls")
    }
}
impl Transport for Tls {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }
    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        self.stream.write_all(&self.buffers.output()[..amount])?;
        // Encrypted text it could not send yet is only told of here.
        self.stream.flush().map_err(ureq::Error::from)
    }
    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        let n = self.stream.read(self.buffers.input_append_buf())?;
        self.buffers.input_appended(n);
        Ok(n > 0)
    }
    fn is_open(&mut self) -> bool {
        self.stream.get_mut().get_mut().is_open()
    }
    fn is_tls(&self) -> bool {
        true
    }
}
