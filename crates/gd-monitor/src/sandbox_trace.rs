//! Entries of the resource access monitor of Sandboxie turned into [`SandboxTrace`]:
//! IPC objects and pipes the box programs could not open, and the RPC bindings they made
//! (traced with `IpcTrace`).

use gd_sandbox::api::{MonitorEntry, monitor};

use crate::model::{SandboxTrace, TraceKind};

/// Traces kept at most for a test.
pub const MAX_TRACES: usize = 2_000;

/// Value of a `name = 'value'` field of the RPC trace message of Sandboxie
/// (`StringBinding = 'ncalrpc:', wstrPortName = '', …, caller = 'BluetoothApis.dll'`).
fn field<'a>(message: &'a str, name: &str) -> Option<&'a str> {
    let start = message.find(&format!("{name} = '"))? + name.len() + 4;
    let length = message[start..].find('\'')?;
    Some(&message[start..start + length])
}

/// The trace of a monitor entry, when it is a refused IPC or pipe access or an RPC
/// binding.
pub fn trace(entry: &MonitorEntry, time: i64) -> Option<SandboxTrace> {
    let first = entry.parts.first()?;
    let mut opened = false;
    let (kind, name, caller) = match entry.kind & monitor::TYPE_MASK {
        monitor::RPC => {
            let binding = field(first, "StringBinding")?;
            let port = field(first, "wstrPortName").filter(|port| !port.is_empty());
            let caller = field(first, "caller")
                .filter(|caller| !caller.is_empty() && *caller != "unknown")
                .map(str::to_owned);
            opened = port.is_some();
            (TraceKind::Rpc, port.unwrap_or(binding).to_owned(), caller)
        }
        kind @ (monitor::IPC | monitor::PIPE) => {
            // Trace entries carry the access as `(ID) 00000001`: `D` when denied.
            let denied = entry.kind & monitor::DENY != 0
                || entry
                    .parts
                    .get(1)
                    .is_some_and(|access| access.get(2..3) == Some("D"));
            if !denied {
                return None;
            }
            let kind = if kind == monitor::IPC {
                TraceKind::Ipc
            } else {
                TraceKind::Pipe
            };
            (kind, first.clone(), None)
        }
        _ => return None,
    };
    Some(SandboxTrace {
        time,
        pid: entry.pid,
        kind,
        name,
        caller,
        opened,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: u32, parts: &[&str]) -> MonitorEntry {
        MonitorEntry {
            kind,
            pid: 42,
            parts: parts.iter().map(|part| (*part).to_owned()).collect(),
        }
    }

    #[test]
    fn rpc_bindings_and_refused_accesses() {
        let rpc = entry(
            monitor::RPC | monitor::TRACE,
            &[
                "StringBinding = 'ncalrpc:', wstrPortName = '', BindingHandle = 0x1A2B, \
               status = 0x00000000, timeout = 1, caller = 'BluetoothApis.dll'",
            ],
        );
        let traced = trace(&rpc, 5).unwrap();
        assert_eq!(traced.kind, TraceKind::Rpc);
        assert_eq!(traced.name, "ncalrpc:");
        assert_eq!(traced.caller.as_deref(), Some("BluetoothApis.dll"));
        assert!(!traced.opened);
        assert_eq!((traced.time, traced.pid), (5, 42));

        let resolved = entry(
            monitor::RPC | monitor::TRACE,
            &[
                "StringBinding = 'ncalrpc:', wstrPortName = 'ncalrpc:[LRPC-1f2e]', \
               BindingHandle = 0x1, status = 0x00000000, timeout = 0, caller = 'unknown'",
            ],
        );
        let traced = trace(&resolved, 5).unwrap();
        assert_eq!(traced.name, "ncalrpc:[LRPC-1f2e]");
        assert_eq!(traced.caller, None);
        assert!(traced.opened);

        let denied = entry(monitor::IPC | monitor::DENY, &[r"\RPC Control\AudioSrv"]);
        assert_eq!(trace(&denied, 1).unwrap().name, r"\RPC Control\AudioSrv");
        let traced_denied = entry(
            monitor::IPC | monitor::TRACE,
            &[r"\RPC Control\bthserv", "(ID) 00000001", "ALPC Port"],
        );
        assert_eq!(trace(&traced_denied, 1).unwrap().kind, TraceKind::Ipc);
        let allowed = entry(
            monitor::IPC | monitor::TRACE,
            &[r"\RPC Control\epmapper", "(IA) 00000001", "ALPC Port"],
        );
        assert!(trace(&allowed, 1).is_none());
        assert!(trace(&entry(0x0A, &[r"C:\file.txt"]), 1).is_none());
        assert!(trace(&entry(monitor::RPC, &["garbage"]), 1).is_none());
    }
}
