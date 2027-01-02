//! Lightweight named-pipe IPC client for the optional EasyConnect background agent (`easyconnect-agent`).
//!
//! Protocol reference: `D:\EasySystem\EasyConnect\docs\easyclip-integration.md`
//! - Pipe name: `\\.\pipe\easyconnect-<normalized-user>-<session_id>` (lowercase, ASCII `[a-z0-9_-]` only)
//! - Framing: `u32` big-endian length prefix (`1..=1 MiB`) + UTF-8 JSON body.
//! - Zero impact when absent: every function returns cleanly (`false` / `Err`) when the pipe is
//!   not running or the system is suspended. Always call these functions off the UI thread.

use std::fmt;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_BUSY, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_NONE, OPEN_EXISTING, ReadFile, WriteFile,
};
use windows::Win32::System::Pipes::WaitNamedPipeW;
use windows::core::PCWSTR;

use crate::wide::wide;

/// Maximum allowed IPC message body size (1 MiB, matching `easyconnect-agent`).
pub const MAX_FRAME_BYTES: usize = 1024 * 1024;
/// Short timeout for status / listing calls (ms).
pub const STATUS_TIMEOUT_MS: u32 = 350;
/// Timeout for outbound clipboard send calls (ms).
pub const SEND_TIMEOUT_MS: u32 = 2_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IpcError {
    Suspended,
    Unavailable,
    Timeout,
    FrameTooLarge(usize),
    EmptyFrame,
    Io(String),
    Protocol(String),
    Agent(String),
}

impl fmt::Display for IpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Suspended => write!(f, "system suspended"),
            Self::Unavailable => write!(f, "easyconnect agent unavailable"),
            Self::Timeout => write!(f, "easyconnect pipe timed out"),
            Self::FrameTooLarge(n) => write!(f, "frame too large ({n} bytes)"),
            Self::EmptyFrame => write!(f, "empty frame"),
            Self::Io(e) => write!(f, "pipe io error: {e}"),
            Self::Protocol(e) => write!(f, "protocol error: {e}"),
            Self::Agent(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for IpcError {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStatus {
    pub version: u32,
    pub device_id: String,
    pub device_name: String,
    pub visibility: String,
    pub trusted_count: usize,
    pub active_sessions: usize,
    pub pending_clipboard: usize,
    #[serde(default)]
    pub listening_port: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerSummary {
    pub id: String,
    pub name: String,
    pub os: String,
    pub trusted: bool,
    pub online: bool,
    #[serde(default)]
    pub last_seen_unix: Option<i64>,
    /// Optional socket address (`<ip:port>`) if/when EasyConnect includes it in `PeerSummary`.
    #[serde(default)]
    pub last_addr: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomingClipboardItem {
    pub event_id: String,
    pub origin_device: String,
    #[serde(default)]
    pub origin_name: Option<String>,
    pub mime_type: String,
    pub text: String,
    pub received_at_unix: u64,
    pub expires_at_unix: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceOwner {
    Easyspace,
    Easyfiles,
    Hub,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConsentDecision {
    Accept,
    Reject,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingOffer {
    pub offer_id: String,
    pub device_id: String,
    pub peer_name: String,
    pub item_count: u32,
    pub total_bytes: u64,
    pub created_at_unix: i64,
    pub expires_at_unix: i64,
    #[serde(default)]
    pub claim_owner: Option<SurfaceOwner>,
    #[serde(default)]
    pub claim_expires_at_unix: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferQueuedReceipt {
    pub request_id: String,
    pub operation_id: String,
    pub transfer_id: String,
    pub revision: u64,
    #[serde(default)]
    pub deduplicated: bool,
    #[serde(default)]
    pub state: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferDecisionReceipt {
    pub request_id: String,
    pub operation_id: String,
    pub offer_id: String,
    pub state: String,
    #[serde(default)]
    pub already_decided: bool,
}

/// Per-capability grant returned by `get_permissions`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionEntry {
    pub capability: String,
    pub decision: String,
}

#[derive(Serialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum IpcRequest<'a> {
    Status,
    ListPeers,
    ListIncomingClipboard,
    SendClipboard {
        peer_id: &'a str,
        addr: &'a str,
        text: &'a str,
        sensitive_hint: bool,
    },
    ClearIncomingClipboard,
    Revoke {
        device_id: &'a str,
    },
    GetPermissions {
        device_id: &'a str,
    },
    SetPermission {
        device_id: &'a str,
        capability: &'a str,
        decision: &'a str,
    },
    SetVisibility {
        visibility: &'a str,
    },
    ListPendingOffers {
        request_id: &'a str,
    },
    ClaimOffer {
        request_id: &'a str,
        offer_id: &'a str,
        owner: SurfaceOwner,
        lease_secs: u32,
    },
    DecideOffer {
        request_id: &'a str,
        operation_id: &'a str,
        offer_id: &'a str,
        decision: ConsentDecision,
        owner: SurfaceOwner,
    },
    SendLocalFiles {
        request_id: &'a str,
        operation_id: &'a str,
        device_id: &'a str,
        paths: &'a [String],
    },
    GetTransferByOperation {
        request_id: &'a str,
        operation_id: &'a str,
    },
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum IpcResponse {
    Status(AgentStatus),
    Peers { peers: Vec<PeerSummary> },
    Permissions {
        #[allow(dead_code)]
        device_id: String,
        entries: Vec<PermissionEntry>,
    },
    IncomingClipboard { items: Vec<IncomingClipboardItem> },
    PendingOffers {
        #[allow(dead_code)]
        request_id: String,
        offers: Vec<PendingOffer>,
    },
    OfferClaimed {
        #[allow(dead_code)]
        request_id: String,
        #[allow(dead_code)]
        offer_id: String,
        claimed: bool,
        #[allow(dead_code)]
        owner: SurfaceOwner,
        #[serde(default)]
        #[allow(dead_code)]
        claim_expires_at_unix: Option<i64>,
    },
    OfferDecided(OfferDecisionReceipt),
    TransferQueued(TransferQueuedReceipt),
    Ok { message: String },
    Error { message: String },
}

struct PipeGuard(HANDLE);
impl Drop for PipeGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Formats the per-user, per-session EasyConnect named pipe path.
///
/// Matches the EasySystem IPC v1 contract: lowercase the username and keep only
/// ASCII alphanumerics, `_`, and `-` (identity verification remains separate).
pub fn pipe_name_for(user: &str, session: u32) -> String {
    let safe_user: String = user
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    format!(r"\\.\pipe\easyconnect-{safe_user}-{session}")
}

/// Named pipe path for the current Windows user and session.
pub fn pipe_name() -> String {
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
    pipe_name_for(&user, crate::single_instance::session_id())
}

/// Encodes a JSON payload with a 4-byte big-endian length prefix.
pub fn encode_frame(payload: &[u8]) -> Result<Vec<u8>, IpcError> {
    if payload.is_empty() {
        return Err(IpcError::EmptyFrame);
    }
    if payload.len() > MAX_FRAME_BYTES {
        return Err(IpcError::FrameTooLarge(payload.len()));
    }
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

/// Validates and decodes a 4-byte big-endian frame length header.
pub fn decode_frame_len(header: [u8; 4]) -> Result<usize, IpcError> {
    let len = u32::from_be_bytes(header) as usize;
    if len == 0 {
        return Err(IpcError::EmptyFrame);
    }
    if len > MAX_FRAME_BYTES {
        return Err(IpcError::FrameTooLarge(len));
    }
    Ok(len)
}

fn open_pipe(name: &str, timeout_ms: u32) -> Result<PipeGuard, IpcError> {
    if crate::power_lifecycle::is_suspended() {
        return Err(IpcError::Suspended);
    }
    let path_w = wide(name);
    for attempt in 0..2 {
        let handle = unsafe {
            CreateFileW(
                PCWSTR(path_w.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        };
        match handle {
            Ok(h) if !h.is_invalid() => return Ok(PipeGuard(h)),
            Ok(_) => return Err(IpcError::Unavailable),
            Err(_) => {
                let err = unsafe { GetLastError() };
                if err == ERROR_PIPE_BUSY && attempt == 0 {
                    let waited = unsafe { WaitNamedPipeW(PCWSTR(path_w.as_ptr()), timeout_ms) };
                    if waited.as_bool() {
                        continue;
                    }
                    return Err(IpcError::Timeout);
                }
                return Err(IpcError::Unavailable);
            }
        }
    }
    Err(IpcError::Unavailable)
}

fn write_all(handle: HANDLE, mut buf: &[u8]) -> Result<(), IpcError> {
    while !buf.is_empty() {
        let mut written = 0u32;
        unsafe { WriteFile(handle, Some(buf), Some(&mut written), None) }
            .map_err(|e| IpcError::Io(e.to_string()))?;
        if written == 0 {
            return Err(IpcError::Io("short write (0 bytes)".into()));
        }
        buf = &buf[written as usize..];
    }
    Ok(())
}

fn read_exact(handle: HANDLE, buf: &mut [u8]) -> Result<(), IpcError> {
    let mut offset = 0usize;
    while offset < buf.len() {
        let mut read = 0u32;
        unsafe { ReadFile(handle, Some(&mut buf[offset..]), Some(&mut read), None) }
            .map_err(|e| IpcError::Io(e.to_string()))?;
        if read == 0 {
            return Err(IpcError::Io("unexpected EOF on pipe".into()));
        }
        offset += read as usize;
    }
    Ok(())
}

fn send_request(req: &IpcRequest<'_>, timeout_ms: u32) -> Result<IpcResponse, IpcError> {
    send_request_bounded(&pipe_name(), req, timeout_ms)
}

/// Sends an IPC request on a worker thread with a hard wall-clock deadline so a stalled
/// named-pipe server can never hang `ReadFile` or `WriteFile` indefinitely.
fn send_request_bounded(name: &str, req: &IpcRequest<'_>, timeout_ms: u32) -> Result<IpcResponse, IpcError> {
    if crate::power_lifecycle::is_suspended() {
        return Err(IpcError::Suspended);
    }
    let payload = serde_json::to_vec(req).map_err(|e| IpcError::Protocol(e.to_string()))?;
    let frame = encode_frame(&payload)?;
    let pipe_path = name.to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("ec-ipc".into())
        .spawn(move || {
            let res = (|| {
                let pipe = open_pipe(&pipe_path, timeout_ms)?;
                write_all(pipe.0, &frame)?;
                let mut header = [0u8; 4];
                read_exact(pipe.0, &mut header)?;
                let len = decode_frame_len(header)?;
                let mut body = vec![0u8; len];
                read_exact(pipe.0, &mut body)?;
                serde_json::from_slice::<IpcResponse>(&body).map_err(|e| IpcError::Protocol(e.to_string()))
            })();
            let _ = tx.send(res);
        });
    match rx.recv_timeout(std::time::Duration::from_millis(u64::from(timeout_ms))) {
        Ok(res) => res,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(IpcError::Timeout),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(IpcError::Unavailable),
    }
}

fn send_request_to(name: &str, req: &IpcRequest<'_>, timeout_ms: u32) -> Result<IpcResponse, IpcError> {
    send_request_bounded(name, req, timeout_ms)
}

/// Read-only discovery classification for the optional EasyConnect agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentProbeState {
    Absent,
    Ready { version: u32, trusted_count: usize, active_sessions: usize },
    Stalled,
    Outdated { version: u32 },
    Incompatible { version: Option<u32>, reason: String },
}

/// Probes the EasyConnect agent status with a hard wall-clock deadline.
///
/// Never launches the agent and never blocks the caller past `timeout_ms` even if a
/// pipe server accepts a connection and hangs before sending a reply.
pub fn probe_status_timeout(name: &str, timeout_ms: u32, supported_version: u32) -> AgentProbeState {
    if crate::power_lifecycle::is_suspended() {
        return AgentProbeState::Absent;
    }
    let pipe = name.to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("ec-probe".into())
        .spawn(move || {
            let res = send_request_to(&pipe, &IpcRequest::Status, timeout_ms);
            let _ = tx.send(res);
        });
    match rx.recv_timeout(std::time::Duration::from_millis(u64::from(timeout_ms))) {
        Ok(Ok(IpcResponse::Status(s))) if s.version < supported_version => {
            AgentProbeState::Outdated { version: s.version }
        }
        Ok(Ok(IpcResponse::Status(s))) if s.version > supported_version => {
            AgentProbeState::Incompatible {
                version: Some(s.version),
                reason: format!("agent IPC v{} newer than supported v{supported_version}", s.version),
            }
        }
        Ok(Ok(IpcResponse::Status(s))) => AgentProbeState::Ready {
            version: s.version,
            trusted_count: s.trusted_count,
            active_sessions: s.active_sessions,
        },
        Ok(Ok(IpcResponse::Error { message })) => AgentProbeState::Incompatible {
            version: None,
            reason: message,
        },
        Ok(Ok(_)) => AgentProbeState::Incompatible {
            version: None,
            reason: "unexpected response to status".into(),
        },
        Ok(Err(IpcError::Unavailable | IpcError::Suspended)) => AgentProbeState::Absent,
        Ok(Err(IpcError::Timeout)) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => AgentProbeState::Stalled,
        Ok(Err(IpcError::Protocol(e) | IpcError::Agent(e) | IpcError::Io(e))) => {
            AgentProbeState::Incompatible { version: None, reason: e }
        }
        Ok(Err(IpcError::EmptyFrame)) => AgentProbeState::Incompatible {
            version: None,
            reason: "empty frame".into(),
        },
        Ok(Err(IpcError::FrameTooLarge(n))) => AgentProbeState::Incompatible {
            version: None,
            reason: format!("frame too large ({n} bytes)"),
        },
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => AgentProbeState::Absent,
    }
}

/// Checks whether the EasyConnect agent pipe is reachable right now.
pub fn is_available() -> bool {
    !crate::power_lifecycle::is_suspended() && open_pipe(&pipe_name(), STATUS_TIMEOUT_MS).is_ok()
}

/// Queries the running EasyConnect agent status.
pub fn status() -> Result<AgentStatus, IpcError> {
    match send_request(&IpcRequest::Status, STATUS_TIMEOUT_MS)? {
        IpcResponse::Status(s) => Ok(s),
        IpcResponse::Error { message } => Err(IpcError::Agent(message)),
        _ => Err(IpcError::Protocol("unexpected response to status".into())),
    }
}

/// Lists known peers from the EasyConnect agent.
pub fn list_peers() -> Result<Vec<PeerSummary>, IpcError> {
    match send_request(&IpcRequest::ListPeers, STATUS_TIMEOUT_MS)? {
        IpcResponse::Peers { peers } => Ok(peers),
        IpcResponse::Error { message } => Err(IpcError::Agent(message)),
        _ => Err(IpcError::Protocol("unexpected response to list_peers".into())),
    }
}

/// Fetches pending incoming clipboard items queued by EasyConnect.
pub fn list_incoming_clipboard() -> Result<Vec<IncomingClipboardItem>, IpcError> {
    match send_request(&IpcRequest::ListIncomingClipboard, STATUS_TIMEOUT_MS)? {
        IpcResponse::IncomingClipboard { items } => Ok(items),
        IpcResponse::Error { message } => Err(IpcError::Agent(message)),
        _ => Err(IpcError::Protocol("unexpected response to list_incoming_clipboard".into())),
    }
}

/// Sends a text clipboard item to a paired peer via EasyConnect.
pub fn send_clipboard(peer_id: &str, addr: &str, text: &str, sensitive_hint: bool) -> Result<String, IpcError> {
    if sensitive_hint {
        return Err(IpcError::Agent("sensitive clipboard item blocked".into()));
    }
    if text.len() > MAX_FRAME_BYTES {
        return Err(IpcError::FrameTooLarge(text.len()));
    }
    match send_request(&IpcRequest::SendClipboard { peer_id, addr, text, sensitive_hint }, SEND_TIMEOUT_MS)? {
        IpcResponse::Ok { message } => Ok(message),
        IpcResponse::Error { message } => Err(IpcError::Agent(message)),
        _ => Err(IpcError::Protocol("unexpected response to send_clipboard".into())),
    }
}

/// Clears pending incoming clipboard items on the EasyConnect agent.
pub fn clear_incoming_clipboard() -> Result<String, IpcError> {
    match send_request(&IpcRequest::ClearIncomingClipboard, STATUS_TIMEOUT_MS)? {
        IpcResponse::Ok { message } => Ok(message),
        IpcResponse::Error { message } => Err(IpcError::Agent(message)),
        _ => Err(IpcError::Protocol("unexpected response to clear_incoming_clipboard".into())),
    }
}

/// Lists incoming transfer offers currently awaiting explicit user consent.
pub fn list_pending_offers(request_id: &str) -> Result<Vec<PendingOffer>, IpcError> {
    match send_request(&IpcRequest::ListPendingOffers { request_id }, STATUS_TIMEOUT_MS)? {
        IpcResponse::PendingOffers { offers, .. } => Ok(offers),
        IpcResponse::Error { message } => Err(IpcError::Agent(message)),
        _ => Err(IpcError::Protocol("unexpected response to list_pending_offers".into())),
    }
}

/// Attempts to claim single-owner presentation rights for an incoming offer.
pub fn claim_offer(request_id: &str, offer_id: &str, owner: SurfaceOwner, lease_secs: u32) -> Result<bool, IpcError> {
    match send_request(&IpcRequest::ClaimOffer { request_id, offer_id, owner, lease_secs }, STATUS_TIMEOUT_MS)? {
        IpcResponse::OfferClaimed { claimed, .. } => Ok(claimed),
        IpcResponse::Error { message } => Err(IpcError::Agent(message)),
        _ => Err(IpcError::Protocol("unexpected response to claim_offer".into())),
    }
}

/// Sends an explicit accept or reject decision for a pending incoming offer.
pub fn decide_offer(
    request_id: &str,
    operation_id: &str,
    offer_id: &str,
    decision: ConsentDecision,
    owner: SurfaceOwner,
) -> Result<OfferDecisionReceipt, IpcError> {
    match send_request(
        &IpcRequest::DecideOffer { request_id, operation_id, offer_id, decision, owner },
        SEND_TIMEOUT_MS,
    )? {
        IpcResponse::OfferDecided(receipt) => Ok(receipt),
        IpcResponse::Error { message } => Err(IpcError::Agent(message)),
        _ => Err(IpcError::Protocol("unexpected response to decide_offer".into())),
    }
}

/// Queues user-selected local regular files for a paired device with durable idempotency.
pub fn send_local_files(
    request_id: &str,
    operation_id: &str,
    device_id: &str,
    paths: &[String],
) -> Result<TransferQueuedReceipt, IpcError> {
    match send_request(
        &IpcRequest::SendLocalFiles { request_id, operation_id, device_id, paths },
        SEND_TIMEOUT_MS,
    )? {
        IpcResponse::TransferQueued(receipt) => Ok(receipt),
        IpcResponse::Error { message } => Err(IpcError::Agent(message)),
        _ => Err(IpcError::Protocol("unexpected response to send_local_files".into())),
    }
}

/// Reconciles an outgoing `send_local_files` operation after an ambiguous timeout.
pub fn get_transfer_by_operation(request_id: &str, operation_id: &str) -> Result<TransferQueuedReceipt, IpcError> {
    match send_request(&IpcRequest::GetTransferByOperation { request_id, operation_id }, STATUS_TIMEOUT_MS)? {
        IpcResponse::TransferQueued(receipt) => Ok(receipt),
        IpcResponse::Error { message } => Err(IpcError::Agent(message)),
        _ => Err(IpcError::Protocol("unexpected response to get_transfer_by_operation".into())),
    }
}

/// Revokes a trusted peer on the running EasyConnect agent and closes its active sessions.
pub fn revoke_peer(device_id: &str) -> Result<String, IpcError> {
    match send_request(&IpcRequest::Revoke { device_id }, SEND_TIMEOUT_MS)? {
        IpcResponse::Ok { message } => Ok(message),
        IpcResponse::Error { message } => Err(IpcError::Agent(message)),
        _ => Err(IpcError::Protocol("unexpected response to revoke".into())),
    }
}

/// Fetches per-capability grants for a trusted peer.
pub fn get_permissions(device_id: &str) -> Result<Vec<PermissionEntry>, IpcError> {
    match send_request(&IpcRequest::GetPermissions { device_id }, STATUS_TIMEOUT_MS)? {
        IpcResponse::Permissions { entries, .. } => Ok(entries),
        IpcResponse::Error { message } => Err(IpcError::Agent(message)),
        _ => Err(IpcError::Protocol("unexpected response to get_permissions".into())),
    }
}

/// Sets a capability grant (`deny` | `prompt` | `allow`) for a trusted peer.
pub fn set_permission(device_id: &str, capability: &str, decision: &str) -> Result<String, IpcError> {
    match send_request(&IpcRequest::SetPermission { device_id, capability, decision }, SEND_TIMEOUT_MS)? {
        IpcResponse::Ok { message } => Ok(message),
        IpcResponse::Error { message } => Err(IpcError::Agent(message)),
        _ => Err(IpcError::Protocol("unexpected response to set_permission".into())),
    }
}

/// Updates the agent's discovery visibility (`off` | `trusted` | `pairing`).
pub fn set_visibility(visibility: &str) -> Result<String, IpcError> {
    match send_request(&IpcRequest::SetVisibility { visibility }, STATUS_TIMEOUT_MS)? {
        IpcResponse::Ok { message } => Ok(message),
        IpcResponse::Error { message } => Err(IpcError::Agent(message)),
        _ => Err(IpcError::Protocol("unexpected response to set_visibility".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipe_name_formats_lowercase_user_and_session() {
        assert_eq!(pipe_name_for("AliceSmith", 1), r"\\.\pipe\easyconnect-alicesmith-1");
        assert_eq!(pipe_name_for("USER", 2), r"\\.\pipe\easyconnect-user-2");
    }

    #[test]
    fn pipe_name_matches_shared_connect_ipc_fixtures() {
        let cases = [
            ("AliceSmith", 1, r"\\.\pipe\easyconnect-alicesmith-1"),
            ("USER", 2, r"\\.\pipe\easyconnect-user-2"),
            ("Alice.Dev", 2, r"\\.\pipe\easyconnect-alicedev-2"),
            ("Ali User!", 2, r"\\.\pipe\easyconnect-aliuser-2"),
            ("Dev_Team-01", 3, r"\\.\pipe\easyconnect-dev_team-01-3"),
            ("José.Müller", 4, r"\\.\pipe\easyconnect-josmller-4"),
            ("!!!", 5, r"\\.\pipe\easyconnect--5"),
            ("Alice.Dev", 1, r"\\.\pipe\easyconnect-alicedev-1"),
            ("Alice.Dev", 9, r"\\.\pipe\easyconnect-alicedev-9"),
        ];
        for (user, session, expected) in cases {
            assert_eq!(pipe_name_for(user, session), expected, "user={user:?} session={session}");
        }
    }

    #[test]
    fn status_and_peer_match_shared_connect_ipc_nullable_fields() {
        let status_null_port = r#"{"kind":"status","version":1,"device_id":"0123456789abcdef0123","device_name":"MyPC","visibility":"off","trusted_count":0,"active_sessions":0,"pending_clipboard":0,"listening_port":null}"#;
        let parsed: IpcResponse = serde_json::from_str(status_null_port).expect("status with null listening_port");
        assert!(matches!(parsed, IpcResponse::Status(s) if s.listening_port.is_none()));

        let status_extra = r#"{"kind":"status","version":1,"device_id":"0123456789abcdef0123","device_name":"MyPC","visibility":"pairing","trusted_count":1,"active_sessions":0,"pending_clipboard":0,"listening_port":44561,"capabilities":["clipboard_text_v1"]}"#;
        let parsed: IpcResponse = serde_json::from_str(status_extra).expect("status with unknown optional field");
        assert!(matches!(parsed, IpcResponse::Status(s) if s.listening_port == Some(44561)));

        let peer_null_seen = r#"{"kind":"peers","peers":[{"id":"0123456789abcdef0123","name":"PhoneB","os":"android","trusted":true,"online":true,"last_seen_unix":null}]}"#;
        let parsed: IpcResponse = serde_json::from_str(peer_null_seen).expect("peer with null last_seen_unix");
        assert!(matches!(parsed, IpcResponse::Peers { peers } if peers.len() == 1 && peers[0].last_seen_unix.is_none()));
    }

    #[test]
    fn framing_enforces_bounds() {
        assert!(matches!(encode_frame(&[]), Err(IpcError::EmptyFrame)));
        assert!(matches!(decode_frame_len(0u32.to_be_bytes()), Err(IpcError::EmptyFrame)));
        assert!(matches!(decode_frame_len(((MAX_FRAME_BYTES + 1) as u32).to_be_bytes()), Err(IpcError::FrameTooLarge(_))));
        let frame = encode_frame(b"{\"cmd\":\"status\"}").unwrap();
        let len = decode_frame_len([frame[0], frame[1], frame[2], frame[3]]).unwrap();
        assert_eq!(len, frame.len() - 4);
    }

    #[test]
    fn absent_pipe_fails_gracefully() {
        let missing = r"\\.\pipe\easyconnect-definitely-absent-test-999999";
        let res = send_request_to(missing, &IpcRequest::Status, 50);
        assert!(matches!(res, Err(IpcError::Unavailable)));
        assert_eq!(probe_status_timeout(missing, 100, 1), AgentProbeState::Absent);
    }

    #[test]
    fn response_deserializes_contract_shapes() {
        let status_json = r#"{"kind":"status","version":1,"device_id":"abc","device_name":"MyPC","visibility":"trusted","trusted_count":1,"active_sessions":0,"pending_clipboard":2,"listening_port":44561}"#;
        let parsed: IpcResponse = serde_json::from_str(status_json).unwrap();
        assert!(matches!(parsed, IpcResponse::Status(s) if s.pending_clipboard == 2 && s.listening_port == Some(44561)));

        let peers_json = r#"{"kind":"peers","peers":[{"id":"p1","name":"PhoneB","os":"android","trusted":true,"online":true,"last_seen_unix":100}]}"#;
        let parsed: IpcResponse = serde_json::from_str(peers_json).unwrap();
        assert!(matches!(parsed, IpcResponse::Peers { peers } if peers.len() == 1 && peers[0].last_addr.is_none()));

        let inc_json = r#"{"kind":"incoming_clipboard","items":[{"event_id":"e1","origin_device":"p1","origin_name":"Galaxy","mime_type":"text/plain;charset=utf-8","text":"hi","received_at_unix":10,"expires_at_unix":310}]}"#;
        let parsed: IpcResponse = serde_json::from_str(inc_json).unwrap();
        assert!(matches!(parsed, IpcResponse::IncomingClipboard { items } if items.len() == 1 && items[0].origin_name.as_deref() == Some("Galaxy")));

        let offers_json = r#"{"kind":"pending_offers","request_id":"req-21","offers":[{"offer_id":"off-42","device_id":"fedcba9876543210fedc","peer_name":"PhoneB","item_count":2,"total_bytes":1048576,"created_at_unix":1735689600,"expires_at_unix":1735689660,"claim_owner":null,"claim_expires_at_unix":null}]}"#;
        let parsed: IpcResponse = serde_json::from_str(offers_json).unwrap();
        assert!(matches!(parsed, IpcResponse::PendingOffers { offers, .. } if offers.len() == 1 && offers[0].offer_id == "off-42"));

        let decided_json = r#"{"kind":"offer_decided","request_id":"req-24","operation_id":"op-dec-1","offer_id":"off-42","state":"rejected","already_decided":false}"#;
        let parsed: IpcResponse = serde_json::from_str(decided_json).unwrap();
        assert!(matches!(parsed, IpcResponse::OfferDecided(r) if r.state == "rejected" && !r.already_decided));

        let queued_json = r#"{"kind":"transfer_queued","request_id":"req-17","operation_id":"op-63","transfer_id":"tx-91","revision":1,"deduplicated":false}"#;
        let parsed: IpcResponse = serde_json::from_str(queued_json).unwrap();
        assert!(matches!(parsed, IpcResponse::TransferQueued(r) if r.transfer_id == "tx-91" && r.revision == 1));
    }
}
