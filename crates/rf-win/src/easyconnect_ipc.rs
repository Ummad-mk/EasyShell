//! Lightweight named-pipe IPC client for the optional EasyConnect background agent (`easyconnect-agent`).
//!
//! Protocol reference: `D:\EasySystem\EasyConnect\docs\easyclip-integration.md`
//! - Pipe name: `\\.\pipe\easyconnect-<lowercase-USERNAME>-<session_id>`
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
    pub listening_port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerSummary {
    pub id: String,
    pub name: String,
    pub os: String,
    pub trusted: bool,
    pub online: bool,
    pub last_seen_unix: u64,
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
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum IpcResponse {
    Status(AgentStatus),
    Peers { peers: Vec<PeerSummary> },
    IncomingClipboard { items: Vec<IncomingClipboardItem> },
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
pub fn pipe_name_for(user: &str, session: u32) -> String {
    format!(r"\\.\pipe\easyconnect-{}-{session}", user.to_ascii_lowercase())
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
    send_request_to(&pipe_name(), req, timeout_ms)
}

fn send_request_to(name: &str, req: &IpcRequest<'_>, timeout_ms: u32) -> Result<IpcResponse, IpcError> {
    let payload = serde_json::to_vec(req).map_err(|e| IpcError::Protocol(e.to_string()))?;
    let frame = encode_frame(&payload)?;
    let pipe = open_pipe(name, timeout_ms)?;
    write_all(pipe.0, &frame)?;
    let mut header = [0u8; 4];
    read_exact(pipe.0, &mut header)?;
    let len = decode_frame_len(header)?;
    let mut body = vec![0u8; len];
    read_exact(pipe.0, &mut body)?;
    serde_json::from_slice::<IpcResponse>(&body).map_err(|e| IpcError::Protocol(e.to_string()))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipe_name_formats_lowercase_user_and_session() {
        assert_eq!(pipe_name_for("AliceSmith", 1), r"\\.\pipe\easyconnect-alicesmith-1");
        assert_eq!(pipe_name_for("USER", 2), r"\\.\pipe\easyconnect-user-2");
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
    }

    #[test]
    fn response_deserializes_contract_shapes() {
        let status_json = r#"{"kind":"status","version":1,"device_id":"abc","device_name":"MyPC","visibility":"trusted","trusted_count":1,"active_sessions":0,"pending_clipboard":2,"listening_port":44561}"#;
        let parsed: IpcResponse = serde_json::from_str(status_json).unwrap();
        assert!(matches!(parsed, IpcResponse::Status(s) if s.pending_clipboard == 2 && s.listening_port == 44561));

        let peers_json = r#"{"kind":"peers","peers":[{"id":"p1","name":"PhoneB","os":"android","trusted":true,"online":true,"last_seen_unix":100}]}"#;
        let parsed: IpcResponse = serde_json::from_str(peers_json).unwrap();
        assert!(matches!(parsed, IpcResponse::Peers { peers } if peers.len() == 1 && peers[0].last_addr.is_none()));

        let inc_json = r#"{"kind":"incoming_clipboard","items":[{"event_id":"e1","origin_device":"p1","origin_name":"Galaxy","mime_type":"text/plain;charset=utf-8","text":"hi","received_at_unix":10,"expires_at_unix":310}]}"#;
        let parsed: IpcResponse = serde_json::from_str(inc_json).unwrap();
        assert!(matches!(parsed, IpcResponse::IncomingClipboard { items } if items.len() == 1 && items[0].origin_name.as_deref() == Some("Galaxy")));
    }
}
