//! Local Wi-Fi encrypted LAN peer-to-peer transport (`LanP2pTransport` & `LanUdpNode`).
//!
//! Provides sub-100 ms authenticated encrypted frame propagation on the local network using
//! XChaCha20-Poly1305 keyed via [`VaultKeyring::lan_psk`], mandatory versioned CBOR AAD,
//! and a bounded replay nonce window rejecting replayed packets.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::Duration;

use ecclesia_crypto::{
    AadContext, ECSP_PROTOCOL_VERSION, ObjectKind, POLY1305_TAG_LEN, VaultKeyring,
    XCHACHA20_NONCE_LEN, generate_nonce, open_xchacha20, seal_xchacha20,
};

use crate::error::SyncError;

/// Wire magic header for encrypted LAN P2P frames.
pub const LAN_FRAME_MAGIC: &[u8; 4] = b"ELAN";

/// Fixed cleartext header size for a LAN P2P frame:
/// `magic (4) + version (2) + frame_kind (1) + sender_blind (32) + nonce (24) = 63`.
pub const LAN_FRAME_HEADER_LEN: usize = 4 + 2 + 1 + 32 + XCHACHA20_NONCE_LEN;

/// Maximum UDP datagram buffer size for LAN P2P frames (60 KiB safe IPv4 payload ceiling).
pub const MAX_LAN_DATAGRAM_BYTES: usize = 60 * 1024;

/// Default local multicast IPv4 group for optional Wi-Fi peer discovery.
pub const DEFAULT_LAN_MULTICAST_ADDR: Ipv4Addr = Ipv4Addr::new(239, 255, 77, 88);

/// Default bounded replay nonce window capacity per peer.
pub const DEFAULT_REPLAY_WINDOW_CAPACITY: usize = 4096;

/// Domain prefix for deriving the 32-byte AAD object ID of a LAN P2P frame.
const LAN_FRAME_AAD_DOMAIN: &[u8] = b"ecsp-v1-lan-p2p-frame\0";

/// Classification of an encrypted LAN P2P frame.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LanFrameKind {
    /// Live `RunningAnchor` / `OccurrenceAck` fast-lane state update (<100 ms propagation).
    ClockFastLane = 1,
    /// Announcement that a peer published a new signed [`crate::protocol::DeviceHead`].
    HeadAnnouncement = 2,
    /// Direct encrypted CRDT delta pack exchange over LAN.
    DeltaPack = 3,
    /// Authenticated peer presence beacon.
    DiscoveryBeacon = 4,
}

impl LanFrameKind {
    /// Returns the wire discriminant byte for this frame kind.
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    fn object_kind(self) -> ObjectKind {
        match self {
            Self::ClockFastLane => ObjectKind::ClockFastLane,
            Self::HeadAnnouncement | Self::DiscoveryBeacon => ObjectKind::Head,
            Self::DeltaPack => ObjectKind::DeltaPack,
        }
    }
}

impl TryFrom<u8> for LanFrameKind {
    type Error = SyncError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::ClockFastLane),
            2 => Ok(Self::HeadAnnouncement),
            3 => Ok(Self::DeltaPack),
            4 => Ok(Self::DiscoveryBeacon),
            other => Err(SyncError::Transport(format!(
                "unknown lan frame kind {other}"
            ))),
        }
    }
}

/// Decrypted and authenticated LAN P2P frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedLanFrame {
    /// Semantic frame classification.
    pub kind: LanFrameKind,
    /// 32-byte HMAC-SHA256 blinded sender device identifier.
    pub sender_blind: [u8; 32],
    /// Fresh 24-byte nonce authenticated by this frame.
    pub nonce: [u8; XCHACHA20_NONCE_LEN],
    /// Decrypted inner payload bytes.
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone)]
struct PeerNonceRing {
    capacity: usize,
    order: VecDeque<[u8; XCHACHA20_NONCE_LEN]>,
    seen: BTreeSet<[u8; XCHACHA20_NONCE_LEN]>,
}

impl PeerNonceRing {
    fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            order: VecDeque::with_capacity(capacity.min(256)),
            seen: BTreeSet::new(),
        }
    }

    fn contains(&self, nonce: &[u8; XCHACHA20_NONCE_LEN]) -> bool {
        self.seen.contains(nonce)
    }

    fn record(&mut self, nonce: [u8; XCHACHA20_NONCE_LEN]) {
        if self.seen.insert(nonce) {
            if self.order.len() == self.capacity
                && let Some(evicted) = self.order.pop_front()
            {
                self.seen.remove(&evicted);
            }
            self.order.push_back(nonce);
        }
    }
}

/// Authenticated encrypted LAN P2P frame codec with per-peer replay nonce window protection.
#[derive(Debug, Clone)]
pub struct LanP2pTransport {
    window_capacity: usize,
    replay_windows: BTreeMap<[u8; 32], PeerNonceRing>,
}

impl Default for LanP2pTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl LanP2pTransport {
    /// Creates a new [`LanP2pTransport`] with [`DEFAULT_REPLAY_WINDOW_CAPACITY`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_replay_window_capacity(DEFAULT_REPLAY_WINDOW_CAPACITY)
    }

    /// Creates a [`LanP2pTransport`] with an explicit per-peer replay window size.
    #[must_use]
    pub fn with_replay_window_capacity(window_capacity: usize) -> Self {
        Self {
            window_capacity: window_capacity.max(1),
            replay_windows: BTreeMap::new(),
        }
    }

    /// Encrypts and authenticates `payload` into a LAN P2P wire frame using `keyring.lan_psk()`.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::Crypto`] if CSPRNG or AEAD encryption fails, or
    /// [`SyncError::InvalidConfig`] if the resulting frame exceeds [`MAX_LAN_DATAGRAM_BYTES`].
    pub fn encode_frame(
        &self,
        keyring: &VaultKeyring,
        sender_blind: [u8; 32],
        kind: LanFrameKind,
        payload: &[u8],
    ) -> Result<Vec<u8>, SyncError> {
        let nonce = generate_nonce()?;
        let aad = lan_frame_aad(keyring, kind, &sender_blind, &nonce);
        let ciphertext = seal_xchacha20(keyring.lan_psk(), &nonce, &aad, payload)?;

        let total_len = LAN_FRAME_HEADER_LEN + ciphertext.len();
        if total_len > MAX_LAN_DATAGRAM_BYTES {
            return Err(SyncError::InvalidConfig(format!(
                "lan frame size {total_len} exceeds max datagram size {MAX_LAN_DATAGRAM_BYTES}"
            )));
        }

        let mut out = Vec::with_capacity(total_len);
        out.extend_from_slice(LAN_FRAME_MAGIC);
        out.extend_from_slice(&ECSP_PROTOCOL_VERSION.to_be_bytes());
        out.push(kind.as_u8());
        out.extend_from_slice(&sender_blind);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ciphertext);
        Ok(out)
    }

    /// Authenticates, checks replay nonce freshness, and decrypts a LAN P2P wire frame.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::ReplayDetected`] if the sender's nonce was already observed,
    /// [`SyncError::Crypto`] if AEAD/AAD verification fails (wrong vault PSK or tampered bytes),
    /// or [`SyncError::Transport`] if the header is malformed.
    pub fn decode_frame(
        &mut self,
        keyring: &VaultKeyring,
        wire: &[u8],
    ) -> Result<DecodedLanFrame, SyncError> {
        if wire.len() < LAN_FRAME_HEADER_LEN + POLY1305_TAG_LEN {
            return Err(SyncError::Transport(String::from(
                "lan frame shorter than header plus tag",
            )));
        }
        if &wire[..4] != LAN_FRAME_MAGIC {
            return Err(SyncError::Transport(String::from(
                "invalid lan frame magic",
            )));
        }
        let version = u16::from_be_bytes([wire[4], wire[5]]);
        if version != ECSP_PROTOCOL_VERSION {
            return Err(SyncError::Transport(format!(
                "unsupported lan frame version {version}"
            )));
        }
        let kind = LanFrameKind::try_from(wire[6])?;
        let sender_blind: [u8; 32] = wire[7..39]
            .try_into()
            .map_err(|_| SyncError::Transport(String::from("invalid sender_blind slice")))?;
        let nonce: [u8; XCHACHA20_NONCE_LEN] = wire[39..LAN_FRAME_HEADER_LEN]
            .try_into()
            .map_err(|_| SyncError::Transport(String::from("invalid nonce slice")))?;
        let ciphertext = &wire[LAN_FRAME_HEADER_LEN..];

        // Check replay window BEFORE mutating state; only record after AEAD succeeds so an
        // unauthenticated attacker cannot pollute or exhaust a legitimate peer's replay window.
        if self
            .replay_windows
            .get(&sender_blind)
            .is_some_and(|ring| ring.contains(&nonce))
        {
            return Err(SyncError::ReplayDetected {
                peer_id: hex::encode(sender_blind),
                nonce_hex: hex::encode(nonce),
            });
        }

        let aad = lan_frame_aad(keyring, kind, &sender_blind, &nonce);
        let payload = open_xchacha20(keyring.lan_psk(), &nonce, &aad, ciphertext)?;

        let ring = self
            .replay_windows
            .entry(sender_blind)
            .or_insert_with(|| PeerNonceRing::new(self.window_capacity));
        ring.record(nonce);

        Ok(DecodedLanFrame {
            kind,
            sender_blind,
            nonce,
            payload,
        })
    }
}

fn lan_frame_aad(
    keyring: &VaultKeyring,
    kind: LanFrameKind,
    sender_blind: &[u8; 32],
    nonce: &[u8; XCHACHA20_NONCE_LEN],
) -> AadContext {
    let mut hasher = blake3::Hasher::new();
    hasher.update(LAN_FRAME_AAD_DOMAIN);
    hasher.update(&[kind.as_u8()]);
    hasher.update(sender_blind);
    hasher.update(nonce);
    let oid = *hasher.finalize().as_bytes();
    AadContext::v1(keyring.vault_id(), kind.object_kind(), oid, 0)
}

/// Local UDP loopback/multicast peer node for sub-100 ms encrypted LAN sync.
#[derive(Debug)]
pub struct LanUdpNode {
    socket: UdpSocket,
    sender_blind: [u8; 32],
    transport: LanP2pTransport,
}

impl LanUdpNode {
    /// Binds a local loopback UDP node on `127.0.0.1:0` (ephemeral port) for peer-to-peer sync.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::Io`] if socket binding or timeout configuration fails.
    pub fn bind_loopback(sender_blind: [u8; 32]) -> Result<Self, SyncError> {
        let socket = UdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
        socket.set_read_timeout(Some(Duration::from_millis(50)))?;
        Ok(Self {
            socket,
            sender_blind,
            transport: LanP2pTransport::new(),
        })
    }

    /// Binds a UDP node on `bind_addr` and joins IPv4 multicast `multicast_group` for Wi-Fi sync.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::Io`] if socket binding or multicast membership fails.
    pub fn bind_multicast(
        bind_addr: SocketAddr,
        multicast_group: Ipv4Addr,
        interface: Ipv4Addr,
        sender_blind: [u8; 32],
    ) -> Result<Self, SyncError> {
        let socket = UdpSocket::bind(bind_addr)?;
        socket.join_multicast_v4(&multicast_group, &interface)?;
        socket.set_read_timeout(Some(Duration::from_millis(50)))?;
        Ok(Self {
            socket,
            sender_blind,
            transport: LanP2pTransport::new(),
        })
    }

    /// Returns the local bound socket address.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::Io`] if querying the local address fails.
    pub fn local_addr(&self) -> Result<SocketAddr, SyncError> {
        Ok(self.socket.local_addr()?)
    }

    /// Encrypts and transmits a LAN frame directly to `target`.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::Crypto`] or [`SyncError::Io`] on encryption or send failure.
    pub fn send_frame_to(
        &self,
        keyring: &VaultKeyring,
        target: SocketAddr,
        kind: LanFrameKind,
        payload: &[u8],
    ) -> Result<usize, SyncError> {
        let wire = self
            .transport
            .encode_frame(keyring, self.sender_blind, kind, payload)?;
        let sent = self.socket.send_to(&wire, target)?;
        Ok(sent)
    }

    /// Receives, verifies, and decrypts the next UDP LAN frame within the socket read timeout.
    ///
    /// Returns `Ok(None)` if the read timed out with no incoming datagram.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::ReplayDetected`], [`SyncError::Crypto`], [`SyncError::Transport`],
    /// or [`SyncError::Io`] on verification or socket error.
    pub fn recv_frame(
        &mut self,
        keyring: &VaultKeyring,
    ) -> Result<Option<(SocketAddr, DecodedLanFrame)>, SyncError> {
        let mut buf = vec![0u8; MAX_LAN_DATAGRAM_BYTES];
        match self.socket.recv_from(&mut buf) {
            Ok((n, src)) => {
                let frame = self.transport.decode_frame(keyring, &buf[..n])?;
                Ok(Some((src, frame)))
            }
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                Ok(None)
            }
            Err(err) => Err(SyncError::Io(err)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ecclesia_crypto::{RecoveryMnemonic, WordCount};

    fn test_keyring() -> VaultKeyring {
        let mnemonic = RecoveryMnemonic::generate(WordCount::Words24).unwrap();
        VaultKeyring::from_mnemonic(&mnemonic, None).unwrap()
    }

    #[test]
    fn lan_frame_round_trip_rejects_replay_and_wrong_vault() {
        let kr_a = test_keyring();
        let kr_other = test_keyring();
        let sender = kr_a.blind_id("phone-1");

        let mut transport = LanP2pTransport::new();
        let wire = transport
            .encode_frame(
                &kr_a,
                sender,
                LanFrameKind::ClockFastLane,
                b"anchor:pomodoro",
            )
            .unwrap();

        // Wrong vault key fails AEAD authentication without poisoning replay window.
        assert!(transport.decode_frame(&kr_other, &wire).is_err());

        // Legitimate vault decrypts cleanly once.
        let decoded = transport.decode_frame(&kr_a, &wire).unwrap();
        assert_eq!(decoded.kind, LanFrameKind::ClockFastLane);
        assert_eq!(decoded.sender_blind, sender);
        assert_eq!(decoded.payload, b"anchor:pomodoro");

        // Exact replay is rejected immediately.
        assert!(matches!(
            transport.decode_frame(&kr_a, &wire),
            Err(SyncError::ReplayDetected { .. })
        ));
    }

    #[test]
    fn udp_loopback_propagates_live_clock_under_100ms() {
        let keyring = test_keyring();
        let node_a = LanUdpNode::bind_loopback(keyring.blind_id("desktop")).unwrap();
        let mut node_b = LanUdpNode::bind_loopback(keyring.blind_id("phone")).unwrap();

        let start = std::time::Instant::now();
        node_a
            .send_frame_to(
                &keyring,
                node_b.local_addr().unwrap(),
                LanFrameKind::ClockFastLane,
                b"dismiss:alarm-0700",
            )
            .unwrap();
        let (_src, frame) = node_b.recv_frame(&keyring).unwrap().unwrap();
        let elapsed = start.elapsed();

        assert_eq!(frame.payload, b"dismiss:alarm-0700");
        assert!(
            elapsed < Duration::from_millis(100),
            "expected <100ms LAN propagation, got {elapsed:?}"
        );
    }
}
