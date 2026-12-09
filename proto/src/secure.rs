//! Encryption for everything SPEAK2MUCH sends.
//!
//! * TCP (logins, chat, control): a Noise `XX` handshake (X25519, ChaCha20-Poly1305,
//!   BLAKE2s). The server has a long-term key; apps remember it per server and warn
//!   if it ever changes. Every frame is then encrypted and authenticated.
//! * UDP voice and live streams: ChaCha20-Poly1305 with keys handed out over the
//!   encrypted TCP channel, and a counter in each packet as the nonce.
//!
//! The public server query (name, players, ping) stays unencrypted on purpose.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};

pub const NOISE: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
/// First bytes of every encrypted connection (lets the server answer old apps clearly).
pub const MAGIC: &[u8; 4] = b"S2M\x02";
/// Biggest piece Noise encrypts at once (65535 minus the 16-byte tag).
const CHUNK: usize = 65535 - 16;
pub const TAG: usize = 16;

/// Packet direction, mixed into the nonce so both sides never reuse one.
pub const DIR_UP: u8 = 1;
pub const DIR_DOWN: u8 = 2;

fn nonce(dir: u8, ctr: u64) -> Nonce {
    let mut n = [0u8; 12];
    n[0] = dir;
    n[4..].copy_from_slice(&ctr.to_le_bytes());
    *Nonce::from_slice(&n)
}

/// Encrypt one UDP payload. `aad` is the clear header (also authenticated).
pub fn seal(key: &[u8; 32], dir: u8, ctr: u64, aad: &[u8], plain: &[u8]) -> Vec<u8> {
    let c = ChaCha20Poly1305::new(Key::from_slice(key));
    c.encrypt(&nonce(dir, ctr), Payload { msg: plain, aad })
        .unwrap_or_default()
}

/// Decrypt one UDP payload; `None` if it was tampered with or the key is wrong.
pub fn open(key: &[u8; 32], dir: u8, ctr: u64, aad: &[u8], ct: &[u8]) -> Option<Vec<u8>> {
    let c = ChaCha20Poly1305::new(Key::from_slice(key));
    c.decrypt(&nonce(dir, ctr), Payload { msg: ct, aad }).ok()
}

/// A fresh random key (voice, live sessions).
pub fn random_key() -> [u8; 32] {
    let mut k = [0u8; 32];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut k);
    k
}

/// A new long-term server key pair: (private, public).
pub fn server_keypair() -> (Vec<u8>, Vec<u8>) {
    let kp = snow::Builder::new(NOISE.parse().unwrap())
        .generate_keypair()
        .unwrap();
    (kp.private, kp.public)
}

/// The public half of a private key.
pub fn public_of(private: &[u8]) -> Vec<u8> {
    // X25519: public = private · basepoint (snow's resolver does the maths)
    let mut dh = <snow::resolvers::DefaultResolver as snow::resolvers::CryptoResolver>::resolve_dh(
        &snow::resolvers::DefaultResolver,
        &snow::params::DHChoice::Curve25519,
    )
    .unwrap();
    dh.set(private);
    dh.pubkey().to_vec()
}

fn blake2s(parts: &[&[u8]]) -> [u8; 32] {
    let mut h =
        <snow::resolvers::DefaultResolver as snow::resolvers::CryptoResolver>::resolve_hash(
            &snow::resolvers::DefaultResolver,
            &snow::params::HashChoice::Blake2s,
        )
        .unwrap();
    h.reset();
    for p in parts {
        h.input(p);
    }
    let mut out = [0u8; 32];
    h.result(&mut out);
    out
}

/// A one-way hash, as hex (bot tokens are stored like this).
pub fn digest_hex(data: &str) -> String {
    blake2s(&[b"s2m-digest-v1", data.as_bytes()])
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The app's long-term private key, made from its identity secret (which never
/// leaves the PC: the server only sees the public key, proven in the handshake).
pub fn identity_key(secret: &str) -> [u8; 32] {
    blake2s(&[b"s2m-identity-key-v1", secret.as_bytes()])
}

/// What everyone sees as someone's identity: 40 hex characters from their public key.
pub fn public_identity(public: &[u8]) -> String {
    blake2s(&[b"s2m-identity-v1", public])
        .iter()
        .take(20)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The public identity that belongs to a secret.
pub fn identity_of_secret(secret: &str) -> String {
    public_identity(&public_of(&identity_key(secret)))
}

/// Short, readable fingerprint of a server key ("3F9A-12C4-…").
pub fn fingerprint(public: &[u8]) -> String {
    let h: String = public.iter().take(8).map(|b| format!("{b:02X}")).collect();
    h.as_bytes()
        .chunks(4)
        .map(|c| String::from_utf8_lossy(c).to_string())
        .collect::<Vec<_>>()
        .join("-")
}

/// Blocking version of the encrypted channel (asset downloads, tests).
pub struct SyncChannel<S> {
    pub stream: S,
    t: snow::StatelessTransportState,
    rn: u64,
    wn: u64,
}

impl<S: std::io::Read + std::io::Write> SyncChannel<S> {
    /// Connect as an app; returns the channel and the server's long-term public key.
    pub fn client(stream: S) -> std::io::Result<(Self, Vec<u8>)> {
        Self::client_as(stream, None)
    }

    /// Connect with my identity key (None = a throwaway key, for anonymous requests).
    pub fn client_as(mut stream: S, me: Option<&[u8]>) -> std::io::Result<(Self, Vec<u8>)> {
        let e =
            |x: snow::Error| std::io::Error::new(std::io::ErrorKind::InvalidData, x.to_string());
        let kp = snow::Builder::new(NOISE.parse().unwrap())
            .generate_keypair()
            .map_err(e)?;
        let private = me.map(|k| k.to_vec()).unwrap_or(kp.private);
        let mut hs = snow::Builder::new(NOISE.parse().unwrap())
            .local_private_key(&private)
            .build_initiator()
            .map_err(e)?;
        let mut buf = vec![0u8; 1024];
        let write_hs = |s: &mut S, m: &[u8]| -> std::io::Result<()> {
            let mut out = (m.len() as u16).to_le_bytes().to_vec();
            out.extend_from_slice(m);
            s.write_all(&out)
        };
        stream.write_all(MAGIC)?;
        let n = hs.write_message(&[], &mut buf).map_err(e)?;
        write_hs(&mut stream, &buf[..n])?;
        let mut l = [0u8; 2];
        stream.read_exact(&mut l)?;
        let mut m = vec![0u8; u16::from_le_bytes(l) as usize];
        stream.read_exact(&mut m)?;
        hs.read_message(&m, &mut buf).map_err(e)?;
        let n = hs.write_message(&[], &mut buf).map_err(e)?;
        write_hs(&mut stream, &buf[..n])?;
        let server = hs
            .get_remote_static()
            .map(|k| k.to_vec())
            .unwrap_or_default();
        let t = hs.into_stateless_transport_mode().map_err(e)?;
        Ok((
            Self {
                stream,
                t,
                rn: 0,
                wn: 0,
            },
            server,
        ))
    }

    /// Send a frame made by `encode()`.
    pub fn write_frame(&mut self, frame: &[u8]) -> std::io::Result<()> {
        let body = frame.get(4..).unwrap_or_default();
        let mut out = (body.len() as u32).to_le_bytes().to_vec();
        let mut ct = vec![0u8; 65535];
        for piece in body.chunks(CHUNK) {
            let k = self
                .t
                .write_message(self.wn, piece, &mut ct)
                .map_err(|x| std::io::Error::new(std::io::ErrorKind::InvalidData, x.to_string()))?;
            self.wn += 1;
            out.extend_from_slice(&(k as u16).to_le_bytes());
            out.extend_from_slice(&ct[..k]);
        }
        self.stream.write_all(&out)
    }

    /// The next message body.
    pub fn read_frame(&mut self) -> std::io::Result<Vec<u8>> {
        let bad = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_string());
        let mut l = [0u8; 4];
        self.stream.read_exact(&mut l)?;
        let total = u32::from_le_bytes(l) as usize;
        if total > crate::MAX_FRAME {
            return Err(bad("frame too large"));
        }
        let mut body = Vec::with_capacity(total);
        let mut ct = vec![0u8; 65535];
        let mut pt = vec![0u8; 65535];
        while body.len() < total {
            let mut cl = [0u8; 2];
            self.stream.read_exact(&mut cl)?;
            let cl = u16::from_le_bytes(cl) as usize;
            if cl < TAG {
                return Err(bad("bad piece"));
            }
            self.stream.read_exact(&mut ct[..cl])?;
            let k = self
                .t
                .read_message(self.rn, &ct[..cl], &mut pt)
                .map_err(|x| bad(&x.to_string()))?;
            self.rn += 1;
            body.extend_from_slice(&pt[..k]);
        }
        Ok(body)
    }
}

#[cfg(feature = "net")]
pub use channel::*;

#[cfg(feature = "net")]
mod channel {
    use super::*;
    use std::io;
    use std::sync::Arc;
    use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

    fn err(e: impl std::fmt::Display) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, e.to_string())
    }

    /// Keys after the handshake (shared by the reading and the writing half).
    pub struct Keys {
        t: snow::StatelessTransportState,
    }

    pub struct SecureRead<R> {
        rd: R,
        keys: Arc<Keys>,
        n: u64,
    }

    pub struct SecureWrite<W> {
        wr: W,
        keys: Arc<Keys>,
        n: u64,
        buf: Vec<u8>,
    }

    async fn read_hs<R: AsyncRead + Unpin>(rd: &mut R) -> io::Result<Vec<u8>> {
        let mut l = [0u8; 2];
        rd.read_exact(&mut l).await?;
        let mut b = vec![0u8; u16::from_le_bytes(l) as usize];
        rd.read_exact(&mut b).await?;
        Ok(b)
    }

    async fn write_hs<W: AsyncWrite + Unpin>(wr: &mut W, m: &[u8]) -> io::Result<()> {
        let mut out = (m.len() as u16).to_le_bytes().to_vec();
        out.extend_from_slice(m);
        wr.write_all(&out).await
    }

    /// App side: returns the channel and the server's long-term public key.
    pub async fn client_handshake<R, W>(
        mut rd: R,
        mut wr: W,
        me: Option<&[u8]>,
    ) -> io::Result<(SecureRead<R>, SecureWrite<W>, Vec<u8>)>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let b = snow::Builder::new(NOISE.parse().unwrap());
        let kp = b.generate_keypair().map_err(err)?;
        let private = me.map(|k| k.to_vec()).unwrap_or(kp.private);
        let mut hs = snow::Builder::new(NOISE.parse().unwrap())
            .local_private_key(&private)
            .build_initiator()
            .map_err(err)?;
        let mut buf = vec![0u8; 1024];
        wr.write_all(MAGIC).await?;
        let n = hs.write_message(&[], &mut buf).map_err(err)?;
        write_hs(&mut wr, &buf[..n]).await?;
        let m = read_hs(&mut rd).await?;
        hs.read_message(&m, &mut buf).map_err(err)?;
        let n = hs.write_message(&[], &mut buf).map_err(err)?;
        write_hs(&mut wr, &buf[..n]).await?;
        let server = hs
            .get_remote_static()
            .map(|k| k.to_vec())
            .unwrap_or_default();
        let keys = Arc::new(Keys {
            t: hs.into_stateless_transport_mode().map_err(err)?,
        });
        Ok((
            SecureRead {
                rd,
                keys: keys.clone(),
                n: 0,
            },
            SecureWrite {
                wr,
                keys,
                n: 0,
                buf: vec![],
            },
            server,
        ))
    }

    /// Server side, after the MAGIC bytes were read. Also returns the app's public key.
    pub async fn server_handshake<R, W>(
        mut rd: R,
        mut wr: W,
        private: &[u8],
    ) -> io::Result<(SecureRead<R>, SecureWrite<W>, Vec<u8>)>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let mut hs = snow::Builder::new(NOISE.parse().unwrap())
            .local_private_key(private)
            .build_responder()
            .map_err(err)?;
        let mut buf = vec![0u8; 1024];
        let m = read_hs(&mut rd).await?;
        hs.read_message(&m, &mut buf).map_err(err)?;
        let n = hs.write_message(&[], &mut buf).map_err(err)?;
        write_hs(&mut wr, &buf[..n]).await?;
        let m = read_hs(&mut rd).await?;
        hs.read_message(&m, &mut buf).map_err(err)?;
        let client = hs
            .get_remote_static()
            .map(|k| k.to_vec())
            .unwrap_or_default();
        let keys = Arc::new(Keys {
            t: hs.into_stateless_transport_mode().map_err(err)?,
        });
        Ok((
            SecureRead {
                rd,
                keys: keys.clone(),
                n: 0,
            },
            SecureWrite {
                wr,
                keys,
                n: 0,
                buf: vec![],
            },
            client,
        ))
    }

    impl<R: AsyncRead + Unpin> SecureRead<R> {
        /// The next message body (what `encode()` put after its length).
        pub async fn read_frame(&mut self) -> io::Result<Vec<u8>> {
            let mut l = [0u8; 4];
            self.rd.read_exact(&mut l).await?;
            let total = u32::from_le_bytes(l) as usize;
            if total > crate::MAX_FRAME {
                return Err(err("frame too large"));
            }
            let mut body = Vec::with_capacity(total);
            let mut ct = vec![0u8; 65535];
            let mut pt = vec![0u8; 65535];
            while body.len() < total {
                let mut cl = [0u8; 2];
                self.rd.read_exact(&mut cl).await?;
                let cl = u16::from_le_bytes(cl) as usize;
                if cl < TAG {
                    return Err(err("bad piece"));
                }
                self.rd.read_exact(&mut ct[..cl]).await?;
                let k = self
                    .keys
                    .t
                    .read_message(self.n, &ct[..cl], &mut pt)
                    .map_err(err)?;
                self.n += 1;
                body.extend_from_slice(&pt[..k]);
            }
            if body.len() != total {
                return Err(err("bad frame"));
            }
            Ok(body)
        }
    }

    impl<W: AsyncWrite + Unpin> SecureWrite<W> {
        /// Sends a frame made by `encode()` (4-byte length + body), encrypted.
        pub async fn write_frame(&mut self, frame: &[u8]) -> io::Result<()> {
            let body = frame.get(4..).unwrap_or_default();
            self.buf.clear();
            self.buf
                .extend_from_slice(&(body.len() as u32).to_le_bytes());
            let mut ct = vec![0u8; 65535];
            for piece in body.chunks(CHUNK) {
                let k = self
                    .keys
                    .t
                    .write_message(self.n, piece, &mut ct)
                    .map_err(err)?;
                self.n += 1;
                self.buf.extend_from_slice(&(k as u16).to_le_bytes());
                self.buf.extend_from_slice(&ct[..k]);
            }
            self.wr.write_all(&self.buf).await
        }

        pub async fn shutdown(&mut self) -> io::Result<()> {
            self.wr.shutdown().await
        }
    }
}

#[cfg(all(test, feature = "net"))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn channel_roundtrip_and_udp_seal() {
        let (a, b) = tokio::io::duplex(1 << 20);
        let (ar, aw) = tokio::io::split(a);
        let (br, bw) = tokio::io::split(b);
        let (private, public) = server_keypair();
        let server = tokio::spawn(async move {
            let mut br = br;
            let mut m = [0u8; 4];
            tokio::io::AsyncReadExt::read_exact(&mut br, &mut m)
                .await
                .unwrap();
            assert_eq!(&m, MAGIC);
            let (mut r, mut w, who) = server_handshake(br, bw, &private).await.unwrap();
            // the server learns who I am from the handshake, never the secret
            assert_eq!(public_identity(&who), identity_of_secret("my secret"));
            let got = r.read_frame().await.unwrap();
            // echo it back
            let mut f = (got.len() as u32).to_le_bytes().to_vec();
            f.extend_from_slice(&got);
            w.write_frame(&f).await.unwrap();
        });
        let me = identity_key("my secret");
        let (mut r, mut w, seen) = client_handshake(ar, aw, Some(&me)).await.unwrap();
        assert_eq!(seen, public);
        // bigger than one Noise piece
        let body: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let mut f = (body.len() as u32).to_le_bytes().to_vec();
        f.extend_from_slice(&body);
        w.write_frame(&f).await.unwrap();
        assert_eq!(r.read_frame().await.unwrap(), body);
        server.await.unwrap();
        assert_eq!(public_of(&server_keypair().0).len(), 32);
        assert_eq!(identity_of_secret("a").len(), 40);
        assert_ne!(identity_of_secret("a"), identity_of_secret("b"));

        let k = random_key();
        let ct = seal(&k, DIR_UP, 7, b"hdr", b"voice");
        assert_eq!(
            open(&k, DIR_UP, 7, b"hdr", &ct).as_deref(),
            Some(&b"voice"[..])
        );
        assert!(open(&k, DIR_DOWN, 7, b"hdr", &ct).is_none());
        assert!(open(&k, DIR_UP, 8, b"hdr", &ct).is_none());
    }
}
