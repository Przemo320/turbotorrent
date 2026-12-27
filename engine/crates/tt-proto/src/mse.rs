use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use rand::Rng;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tt_bencode::sha1_bytes;

use crate::metainfo::ProtoError;
use crate::wire::PSTR;

/// MSE / PE 768-bit Safe Prime `P` (96 bytes big-endian) and generator `G = 2`.
const MSE_PRIME_P_BYTES: [u8; 96] = [
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xC9, 0x0F, 0xDA, 0xA2, 0x21, 0x68, 0xC2, 0x34,
    0xC4, 0xC6, 0x62, 0x8B, 0x80, 0xDC, 0x1C, 0xD1, 0x29, 0x02, 0x4E, 0x08, 0x8A, 0x67, 0xCC, 0x74,
    0x02, 0x0B, 0xBE, 0xA6, 0x3B, 0x13, 0x9B, 0x22, 0x51, 0x4A, 0x08, 0x79, 0x8E, 0x34, 0x04, 0xDD,
    0xEF, 0x95, 0x19, 0xB3, 0xCD, 0x3A, 0x43, 0x1B, 0x30, 0x2B, 0x0A, 0x6D, 0xF2, 0x5F, 0x14, 0x37,
    0x4F, 0xE1, 0x35, 0x6D, 0x6D, 0x51, 0xC2, 0x45, 0xE4, 0x85, 0xB5, 0x76, 0x62, 0x5E, 0x7E, 0xC6,
    0xF4, 0x4C, 0x42, 0xE9, 0xA6, 0x3A, 0x36, 0x21, 0x00, 0x00, 0x00, 0x00, 0x00, 0x09, 0x05, 0x63,
];

const VC_ZEROS: [u8; 8] = [0u8; 8];
const CRYPTO_RC4: u32 = 0x02;

/// RC4 stream cipher with standard MSE 1024-byte keystream discard.
#[derive(Debug, Clone)]
pub struct Rc4 {
    s: [u8; 256],
    i: u8,
    j: u8,
}

impl Rc4 {
    pub fn new(key: &[u8]) -> Self {
        let mut s = [0u8; 256];
        for (idx, val) in s.iter_mut().enumerate() {
            *val = idx as u8;
        }
        let mut j: u8 = 0;
        for i in 0..256 {
            j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
            s.swap(i, j as usize);
        }
        let mut rc4 = Self { s, i: 0, j: 0 };
        let mut discard = [0u8; 1024];
        rc4.apply_in_place(&mut discard);
        rc4
    }

    pub fn apply_in_place(&mut self, data: &mut [u8]) {
        for byte in data.iter_mut() {
            self.i = self.i.wrapping_add(1);
            self.j = self.j.wrapping_add(self.s[self.i as usize]);
            self.s.swap(self.i as usize, self.j as usize);
            let k = self.s[(self.s[self.i as usize].wrapping_add(self.s[self.j as usize])) as usize];
            *byte ^= k;
        }
    }
}

/// 768-bit unsigned big integer (`12 x u64` limbs, little-endian) for MSE Diffie-Hellman.
#[derive(Clone, Copy, PartialEq, Eq)]
struct U768([u64; 12]);

impl U768 {
    const ZERO: Self = Self([0; 12]);
    const ONE: Self = Self([1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    const TWO: Self = Self([2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);

    fn from_be_bytes(bytes: &[u8; 96]) -> Self {
        let mut limbs = [0u64; 12];
        for (i, limb) in limbs.iter_mut().enumerate() {
            let start = (11 - i) * 8;
            let mut chunk = [0u8; 8];
            chunk.copy_from_slice(&bytes[start..start + 8]);
            *limb = u64::from_be_bytes(chunk);
        }
        Self(limbs)
    }

    fn to_be_bytes(self) -> [u8; 96] {
        let mut out = [0u8; 96];
        for (i, &limb) in self.0.iter().enumerate() {
            let start = (11 - i) * 8;
            out[start..start + 8].copy_from_slice(&limb.to_be_bytes());
        }
        out
    }

    fn cmp_val(&self, other: &Self) -> std::cmp::Ordering {
        for i in (0..12).rev() {
            match self.0[i].cmp(&other.0[i]) {
                std::cmp::Ordering::Equal => continue,
                ord => return ord,
            }
        }
        std::cmp::Ordering::Equal
    }

    fn add_with_carry(&self, other: &Self) -> (Self, bool) {
        let mut out = [0u64; 12];
        let mut carry = 0u128;
        for i in 0..12 {
            let sum = (self.0[i] as u128) + (other.0[i] as u128) + carry;
            out[i] = sum as u64;
            carry = sum >> 64;
        }
        (Self(out), carry != 0)
    }

    fn sub_wrapping(&self, other: &Self) -> Self {
        let mut out = [0u64; 12];
        let mut borrow = 0u128;
        for i in 0..12 {
            let a = self.0[i] as u128;
            let b = (other.0[i] as u128) + borrow;
            if a >= b {
                out[i] = (a - b) as u64;
                borrow = 0;
            } else {
                out[i] = ((1u128 << 64) + a - b) as u64;
                borrow = 1;
            }
        }
        Self(out)
    }

    fn add_mod(&self, other: &Self, m: &Self) -> Self {
        let (sum, carry) = self.add_with_carry(other);
        if carry || sum.cmp_val(m) != std::cmp::Ordering::Less {
            sum.sub_wrapping(m)
        } else {
            sum
        }
    }

    fn bit(&self, idx: usize) -> bool {
        (self.0[idx / 64] >> (idx % 64)) & 1 == 1
    }

    fn mul_mod(&self, other: &Self, m: &Self) -> Self {
        let mut acc = Self::ZERO;
        let mut base = *self;
        if base.cmp_val(m) != std::cmp::Ordering::Less {
            base = base.sub_wrapping(m);
        }
        for bit_idx in 0..768 {
            if other.bit(bit_idx) {
                acc = acc.add_mod(&base, m);
            }
            base = base.add_mod(&base, m);
        }
        acc
    }

    fn pow_mod_bytes(&self, exp_be: &[u8], m: &Self) -> Self {
        let mut result = Self::ONE;
        let mut base = *self;
        for &byte in exp_be.iter().rev() {
            for b in 0..8 {
                if (byte >> b) & 1 == 1 {
                    result = result.mul_mod(&base, m);
                }
                base = base.mul_mod(&base, m);
            }
        }
        result
    }
}

pub fn dh_public_from_private(priv_key: &[u8; 20]) -> [u8; 96] {
    let p = U768::from_be_bytes(&MSE_PRIME_P_BYTES);
    U768::TWO.pow_mod_bytes(priv_key, &p).to_be_bytes()
}

pub fn dh_shared_secret(peer_pub: &[u8; 96], priv_key: &[u8; 20]) -> [u8; 96] {
    let p = U768::from_be_bytes(&MSE_PRIME_P_BYTES);
    let peer = U768::from_be_bytes(peer_pub);
    peer.pow_mod_bytes(priv_key, &p).to_be_bytes()
}

fn derive_rc4_keys(secret: &[u8; 96], info_hash: &[u8; 20], is_initiator: bool) -> (Rc4, Rc4) {
    let mut buf_a = Vec::with_capacity(4 + 96 + 20);
    buf_a.extend_from_slice(b"keyA");
    buf_a.extend_from_slice(secret);
    buf_a.extend_from_slice(info_hash);
    let key_a = sha1_bytes(&buf_a);

    let mut buf_b = Vec::with_capacity(4 + 96 + 20);
    buf_b.extend_from_slice(b"keyB");
    buf_b.extend_from_slice(secret);
    buf_b.extend_from_slice(info_hash);
    let key_b = sha1_bytes(&buf_b);

    if is_initiator {
        (Rc4::new(&key_a), Rc4::new(&key_b))
    } else {
        (Rc4::new(&key_b), Rc4::new(&key_a))
    }
}

/// Transport stream supporting transparent plain or MSE RC4-encrypted Peer Wire over TCP or uTP.
pub enum PeerStream<S = TcpStream> {
    Plain(S),
    Mse {
        inner: S,
        tx: Box<Rc4>,
        rx: Box<Rc4>,
        pre_read: Vec<u8>,
        pre_pos: usize,
    },
    PlainPrefixed {
        inner: S,
        prefix: Vec<u8>,
        pos: usize,
    },
}

impl<S: AsyncRead + Unpin> AsyncRead for PeerStream<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match &mut *self {
            PeerStream::Plain(s) => Pin::new(s).poll_read(cx, buf),
            PeerStream::PlainPrefixed { inner, prefix, pos } => {
                if *pos < prefix.len() {
                    let avail = (prefix.len() - *pos).min(buf.remaining());
                    buf.put_slice(&prefix[*pos..*pos + avail]);
                    *pos += avail;
                    return Poll::Ready(Ok(()));
                }
                Pin::new(inner).poll_read(cx, buf)
            }
            PeerStream::Mse {
                inner,
                rx,
                pre_read,
                pre_pos,
                ..
            } => {
                if *pre_pos < pre_read.len() {
                    let avail = (pre_read.len() - *pre_pos).min(buf.remaining());
                    buf.put_slice(&pre_read[*pre_pos..*pre_pos + avail]);
                    *pre_pos += avail;
                    return Poll::Ready(Ok(()));
                }
                let before = buf.filled().len();
                let poll = Pin::new(inner).poll_read(cx, buf);
                if let Poll::Ready(Ok(())) = &poll {
                    let filled = buf.filled_mut();
                    if filled.len() > before {
                        rx.apply_in_place(&mut filled[before..]);
                    }
                }
                poll
            }
        }
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for PeerStream<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        match &mut *self {
            PeerStream::Plain(s) => Pin::new(s).poll_write(cx, data),
            PeerStream::PlainPrefixed { inner, .. } => Pin::new(inner).poll_write(cx, data),
            PeerStream::Mse { inner, tx, .. } => {
                let mut encrypted = data.to_vec();
                tx.apply_in_place(&mut encrypted);
                Pin::new(inner).poll_write(cx, &encrypted)
            }
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match &mut *self {
            PeerStream::Plain(s) => Pin::new(s).poll_flush(cx),
            PeerStream::PlainPrefixed { inner, .. } => Pin::new(inner).poll_flush(cx),
            PeerStream::Mse { inner, .. } => Pin::new(inner).poll_flush(cx),
        }
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match &mut *self {
            PeerStream::Plain(s) => Pin::new(s).poll_shutdown(cx),
            PeerStream::PlainPrefixed { inner, .. } => Pin::new(inner).poll_shutdown(cx),
            PeerStream::Mse { inner, .. } => Pin::new(inner).poll_shutdown(cx),
        }
    }
}

/// Outbound MSE / Protocol Encryption handshake (initiator) over any async byte stream.
pub async fn connect_mse<S>(
    mut stream: S,
    info_hash: [u8; 20],
) -> Result<PeerStream<S>, ProtoError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut priv_key = [0u8; 20];
    rand::thread_rng().fill(&mut priv_key);
    let pub_a = dh_public_from_private(&priv_key);

    // 1. Send Ya + short random padding
    let pad_a_len: usize = rand::thread_rng().gen_range(0..=32);
    let mut msg1 = Vec::with_capacity(96 + pad_a_len);
    msg1.extend_from_slice(&pub_a);
    for _ in 0..pad_a_len {
        msg1.push(rand::thread_rng().gen());
    }
    stream.write_all(&msg1).await?;

    // 2. Receive Yb
    let mut pub_b = [0u8; 96];
    stream.read_exact(&mut pub_b).await?;
    let secret = dh_shared_secret(&pub_b, &priv_key);

    let mut req1_buf = Vec::with_capacity(4 + 96);
    req1_buf.extend_from_slice(b"req1");
    req1_buf.extend_from_slice(&secret);
    let h_req1 = sha1_bytes(&req1_buf);

    let mut req2_buf = Vec::with_capacity(4 + 20);
    req2_buf.extend_from_slice(b"req2");
    req2_buf.extend_from_slice(&info_hash);
    let h_req2 = sha1_bytes(&req2_buf);

    let mut req3_buf = Vec::with_capacity(4 + 96);
    req3_buf.extend_from_slice(b"req3");
    req3_buf.extend_from_slice(&secret);
    let h_req3 = sha1_bytes(&req3_buf);

    let mut xor_hash = [0u8; 20];
    for i in 0..20 {
        xor_hash[i] = h_req2[i] ^ h_req3[i];
    }

    let (mut tx_rc4, mut rx_rc4) = derive_rc4_keys(&secret, &info_hash, true);

    // 3. Send HASH('req1', S) + (HASH('req2', SKEY) XOR HASH('req3', S)) + ENCRYPT(VC + crypto_provide + len(PadC) + PadC + len(IA))
    let mut enc_part = Vec::with_capacity(8 + 4 + 2 + 2);
    enc_part.extend_from_slice(&VC_ZEROS);
    enc_part.extend_from_slice(&CRYPTO_RC4.to_be_bytes());
    enc_part.extend_from_slice(&0u16.to_be_bytes()); // PadC len = 0
    enc_part.extend_from_slice(&0u16.to_be_bytes()); // IA len = 0
    tx_rc4.apply_in_place(&mut enc_part);

    let mut msg3 = Vec::with_capacity(20 + 20 + enc_part.len());
    msg3.extend_from_slice(&h_req1);
    msg3.extend_from_slice(&xor_hash);
    msg3.extend_from_slice(&enc_part);
    stream.write_all(&msg3).await?;

    // 4. Synchronize on ENCRYPT_B(VC) within responder's padding window (up to 512 bytes)
    let mut probe = Vec::with_capacity(64);
    let mut expected_vc = VC_ZEROS;
    rx_rc4.clone().apply_in_place(&mut expected_vc);

    let mut one = [0u8; 1];
    let mut matched = false;
    for _ in 0..560 {
        stream.read_exact(&mut one).await?;
        probe.push(one[0]);
        if probe.len() >= 8 && probe[probe.len() - 8..] == expected_vc {
            matched = true;
            break;
        }
    }
    if !matched {
        return Err(ProtoError::Wire("MSE handshake failed to sync VC".into()));
    }

    // Advance rx_rc4 past VC + read crypto_select(4) + padD_len(2)
    let mut vc_sink = [0u8; 8];
    rx_rc4.apply_in_place(&mut vc_sink);

    let mut tail = [0u8; 6];
    stream.read_exact(&mut tail).await?;
    rx_rc4.apply_in_place(&mut tail);
    let crypto_select = u32::from_be_bytes([tail[0], tail[1], tail[2], tail[3]]);
    if (crypto_select & CRYPTO_RC4) == 0 {
        return Err(ProtoError::Wire("MSE peer did not select RC4".into()));
    }
    let pad_d_len = u16::from_be_bytes([tail[4], tail[5]]) as usize;
    if pad_d_len > 0 {
        let mut pad_d = vec![0u8; pad_d_len.min(512)];
        stream.read_exact(&mut pad_d).await?;
        rx_rc4.apply_in_place(&mut pad_d);
    }

    Ok(PeerStream::Mse {
        inner: stream,
        tx: Box::new(tx_rc4),
        rx: Box::new(rx_rc4),
        pre_read: Vec::new(),
        pre_pos: 0,
    })
}

/// Inbound listener helper: detects whether the incoming connection starts with plain
/// `\x13BitTorrent protocol` or an MSE 768-bit Diffie-Hellman handshake.
pub async fn accept_plain_or_mse<S>(
    mut stream: S,
    known_info_hashes: &[[u8; 20]],
) -> Result<(PeerStream<S>, Option<[u8; 20]>), ProtoError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut peek20 = [0u8; 20];
    stream.read_exact(&mut peek20).await?;

    if peek20[0] == 19 && &peek20[1..20] == PSTR {
        return Ok((
            PeerStream::PlainPrefixed {
                inner: stream,
                prefix: peek20.to_vec(),
                pos: 0,
            },
            None,
        ));
    }

    if known_info_hashes.is_empty() {
        return Err(ProtoError::Wire(
            "MSE connection rejected: no active torrents".into(),
        ));
    }

    // Read remaining 76 bytes of Ya (96 total)
    let mut pub_a = [0u8; 96];
    pub_a[..20].copy_from_slice(&peek20);
    stream.read_exact(&mut pub_a[20..]).await?;

    let mut priv_key = [0u8; 20];
    rand::thread_rng().fill(&mut priv_key);
    let pub_b = dh_public_from_private(&priv_key);
    stream.write_all(&pub_b).await?;

    let secret = dh_shared_secret(&pub_a, &priv_key);
    let mut req1_buf = Vec::with_capacity(4 + 96);
    req1_buf.extend_from_slice(b"req1");
    req1_buf.extend_from_slice(&secret);
    let expected_req1 = sha1_bytes(&req1_buf);

    // Sync on HASH('req1', S) skipping PadA
    let mut scan = Vec::with_capacity(64);
    let mut one = [0u8; 1];
    let mut synced = false;
    for _ in 0..560 {
        stream.read_exact(&mut one).await?;
        scan.push(one[0]);
        if scan.len() >= 20 && scan[scan.len() - 20..] == expected_req1 {
            synced = true;
            break;
        }
    }
    if !synced {
        return Err(ProtoError::Wire("MSE responder failed to sync req1".into()));
    }

    let mut xor_rx = [0u8; 20];
    stream.read_exact(&mut xor_rx).await?;

    let mut req3_buf = Vec::with_capacity(4 + 96);
    req3_buf.extend_from_slice(b"req3");
    req3_buf.extend_from_slice(&secret);
    let h_req3 = sha1_bytes(&req3_buf);

    let mut matched_hash = None;
    for &ih in known_info_hashes {
        let mut req2_buf = Vec::with_capacity(24);
        req2_buf.extend_from_slice(b"req2");
        req2_buf.extend_from_slice(&ih);
        let h_req2 = sha1_bytes(&req2_buf);
        let mut cand = [0u8; 20];
        for i in 0..20 {
            cand[i] = h_req2[i] ^ h_req3[i];
        }
        if cand == xor_rx {
            matched_hash = Some(ih);
            break;
        }
    }
    let info_hash = matched_hash
        .ok_or_else(|| ProtoError::Wire("MSE info_hash did not match any active torrent".into()))?;

    let (mut tx_rc4, mut rx_rc4) = derive_rc4_keys(&secret, &info_hash, false);

    let mut hdr = [0u8; 14]; // VC(8) + crypto_provide(4) + padC_len(2)
    stream.read_exact(&mut hdr).await?;
    rx_rc4.apply_in_place(&mut hdr);
    if hdr[0..8] != VC_ZEROS {
        return Err(ProtoError::Wire("MSE VC check failed on responder".into()));
    }
    let crypto_provide = u32::from_be_bytes([hdr[8], hdr[9], hdr[10], hdr[11]]);
    if (crypto_provide & CRYPTO_RC4) == 0 {
        return Err(ProtoError::Wire("MSE initiator did not offer RC4".into()));
    }
    let pad_c_len = u16::from_be_bytes([hdr[12], hdr[13]]) as usize;
    if pad_c_len > 0 {
        let mut pad_c = vec![0u8; pad_c_len.min(512)];
        stream.read_exact(&mut pad_c).await?;
        rx_rc4.apply_in_place(&mut pad_c);
    }

    let mut ia_len_buf = [0u8; 2];
    stream.read_exact(&mut ia_len_buf).await?;
    rx_rc4.apply_in_place(&mut ia_len_buf);
    let ia_len = u16::from_be_bytes(ia_len_buf) as usize;
    let mut pre_read = Vec::new();
    if ia_len > 0 {
        pre_read.resize(ia_len.min(4096), 0);
        stream.read_exact(&mut pre_read).await?;
        rx_rc4.apply_in_place(&mut pre_read);
    }

    // Send ENCRYPT_B(VC + crypto_select + padD_len=0)
    let mut resp = [0u8; 14];
    resp[0..8].copy_from_slice(&VC_ZEROS);
    resp[8..12].copy_from_slice(&CRYPTO_RC4.to_be_bytes());
    resp[12..14].copy_from_slice(&0u16.to_be_bytes());
    tx_rc4.apply_in_place(&mut resp);
    stream.write_all(&resp).await?;

    Ok((
        PeerStream::Mse {
            inner: stream,
            tx: Box::new(tx_rc4),
            rx: Box::new(rx_rc4),
            pre_read,
            pre_pos: 0,
        },
        Some(info_hash),
    ))
}
