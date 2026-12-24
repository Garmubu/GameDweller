//! Collection of the behaviour of the box processes during a test: ETW (process starts
//! with their command line, DNS queries, connections, accesses to processes outside of the box),
//! periodic samples of processor and memory usage, and the accesses refused by Sandboxie
//! (resource access monitor). Runs elevated, outside of the box.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;

use crate::model::{MonitorEvent, MonitorOutput, ResourceSample, SandboxTrace};
use crate::sandbox_trace::MAX_TRACES;

/// Most events kept.
pub const MAX_EVENTS: usize = 100_000;
/// Most resource samples kept.
pub const MAX_SAMPLES: usize = 100_000;

/// The start of a program may be read this long after what it did, or what was done to it: they
/// come from two ETW sessions.
const LATE_START_MS: i64 = 5_000;

/// A process start seen on the machine, kept to rebuild the process tree of the box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartRecord {
    pub time: i64,
    pub pid: u32,
    pub parent_pid: u32,
    pub image: String,
    pub command_line: String,
}

/// Processes of the box: the seeds (listed by Sandboxie) and every descendant.
pub fn box_tree(seeds: &HashSet<u32>, starts: &[StartRecord]) -> HashSet<u32> {
    let mut members = seeds.clone();
    // Children are always started after their parent: one pass in time order is
    // enough, but process ids are reused, so only starts after the parent count.
    let mut ordered: Vec<&StartRecord> = starts.iter().collect();
    ordered.sort_by_key(|start| start.time);
    let mut first_seen: HashMap<u32, i64> = HashMap::new();
    for start in &ordered {
        if members.contains(&start.pid) {
            first_seen.entry(start.pid).or_insert(start.time);
        }
    }
    for start in ordered {
        let parent_known = members.contains(&start.parent_pid)
            && first_seen
                .get(&start.parent_pid)
                .is_none_or(|parent_time| *parent_time <= start.time);
        if parent_known && members.insert(start.pid) {
            first_seen.insert(start.pid, start.time);
        }
    }
    members
}

/// Address and port of a `SOCKADDR` (IPv4 or IPv6).
pub fn socket_address(bytes: &[u8]) -> Option<(String, u16)> {
    const IPV4: u16 = 2;
    const IPV6: u16 = 23;
    let family = u16::from_le_bytes(bytes.get(..2)?.try_into().ok()?);
    let port = u16::from_be_bytes(bytes.get(2..4)?.try_into().ok()?);
    let address = match family {
        IPV4 => {
            let address: [u8; 4] = bytes.get(4..8)?.try_into().ok()?;
            IpAddr::from(address)
        }
        IPV6 => {
            // after the flow information
            let address: [u8; 16] = bytes.get(8..24)?.try_into().ok()?;
            IpAddr::from(address).to_canonical()
        }
        _ => return None,
    };
    Some((address.to_string(), port))
}

/// Shared state filled by the ETW callbacks and the sampler.
#[derive(Debug, Default)]
pub struct Collected {
    pub starts: Vec<StartRecord>,
    pub events: Vec<MonitorEvent>,
    pub samples: Vec<ResourceSample>,
    /// Processes known to be in the box (listed by Sandboxie or children of them).
    pub known: HashSet<u32>,
    /// Refused accesses and RPC bindings read from the Sandboxie monitor (every program
    /// of the session; those of the box are kept at the end).
    pub traces: Vec<SandboxTrace>,
    pub dropped: u64,
}

impl Collected {
    pub fn push_trace(&mut self, trace: SandboxTrace) {
        if self.traces.len() < MAX_TRACES {
            self.traces.push(trace);
        } else {
            self.dropped += 1;
        }
    }

    pub fn push_event(&mut self, event: MonitorEvent) {
        if self.events.len() < MAX_EVENTS {
            self.events.push(event);
        } else {
            self.dropped += 1;
        }
    }

    /// Builds the output: process starts of the box and the events of its processes.
    pub fn into_output(self, box_name: &str, started_at: i64, finished_at: i64) -> MonitorOutput {
        let members = box_tree(&self.known, &self.starts);
        let mut events: Vec<MonitorEvent> = self
            .starts
            .iter()
            .filter(|start| members.contains(&start.pid))
            .map(|start| MonitorEvent::ProcessStart {
                time: start.time,
                pid: start.pid,
                parent_pid: start.parent_pid,
                image: start.image.clone(),
                command_line: start.command_line.clone(),
            })
            .collect();
        // A program opens the children it starts, often before their start is read here. Only a
        // start in the box counts: Windows uses the id of an ended program again.
        let is_in_box = |pid: u32, time: i64| {
            let mut starts = self
                .starts
                .iter()
                .filter(|start| start.pid == pid)
                .peekable();
            members.contains(&pid)
                && (starts.peek().is_none()
                    || starts.any(|start| {
                        members.contains(&start.parent_pid) && start.time <= time + LATE_START_MS
                    }))
        };
        events.extend(
            self.events
                .iter()
                .filter(|event| members.contains(&event.pid()))
                .filter(|event| match event {
                    MonitorEvent::ProcessAccess {
                        time, target_pid, ..
                    } => !is_in_box(*target_pid, *time),
                    _ => true,
                })
                .cloned(),
        );
        events.sort_by_key(|event| match event {
            MonitorEvent::ProcessStart { time, .. }
            | MonitorEvent::ProcessEnd { time, .. }
            | MonitorEvent::DnsQuery { time, .. }
            | MonitorEvent::NetworkConnect { time, .. }
            | MonitorEvent::ProcessAccess { time, .. } => *time,
        });
        let traces = self
            .traces
            .into_iter()
            .filter(|trace| members.contains(&trace.pid))
            .collect();
        let mut box_pids: Vec<u32> = members.into_iter().collect();
        box_pids.sort_unstable();
        MonitorOutput {
            box_name: box_name.to_owned(),
            started_at,
            finished_at,
            box_pids,
            events,
            samples: self.samples,
            processors: std::thread::available_parallelism()
                .map(|count| u32::try_from(count.get()).unwrap_or(1))
                .unwrap_or(1),
            dropped: self.dropped,
            traces,
            ..MonitorOutput::default()
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use ferrisetw::EventRecord;
    use ferrisetw::parser::Parser;
    use ferrisetw::provider::{EventFilter, Provider, kernel_providers};
    use ferrisetw::schema_locator::SchemaLocator;
    use ferrisetw::trace::{KernelTrace, UserTrace};
    use gd_common::sync::lock;
    use gd_common::win::{OwnedHandle, process_image};
    use gd_sandbox::api::{MonitorRead, SbieApi};
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    use super::*;
    use crate::model::now_ms;

    /// `Microsoft-Windows-DNS-Client`.
    const DNS_CLIENT: u128 = 0x1c95126e_7eea_49a9_a3fe_a378b03ddb4d;
    /// `Microsoft-Windows-Winsock-AFD`.
    const SOCKETS: u128 = 0xe53c6823_7bb8_44bb_90dc_3f86090d48a6;
    /// Its events with a destination: `sendto`, `connect` and `ConnectEx`.
    const SOCKET_EVENTS: [u16; 3] = [1007, 1018, 1021];
    /// `Microsoft-Windows-Kernel-Audit-API-Calls`.
    const AUDIT_API_CALLS: u128 = 0xe02a841c_75a3_4fa7_afc8_ae09cf9b7f23;
    /// `PROCESS_CREATE_THREAD | PROCESS_VM_OPERATION | PROCESS_VM_WRITE`.
    const INJECTION_RIGHTS: u32 = 0x0002 | 0x0008 | 0x0020;
    /// Interval between two resource samples.
    const SAMPLE_INTERVAL: Duration = Duration::from_secs(2);
    /// Interval between two readings of the Sandboxie monitor (its entries are dated when
    /// read).
    const MONITOR_INTERVAL: Duration = Duration::from_millis(100);
    /// Monitor entries read at most in one go.
    const MONITOR_BATCH: usize = 1_000;

    fn open_process(pid: u32) -> Option<OwnedHandle> {
        // SAFETY: read-only query access.
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            .ok()
            .map(OwnedHandle)
    }

    fn filetime_ms(time: &FILETIME) -> u64 {
        ((u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)) / 10_000
    }

    fn cpu_and_memory(process: &OwnedHandle) -> Option<(u64, u64)> {
        let (mut creation, mut exit, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        // SAFETY: valid process handle and output pointers.
        unsafe { GetProcessTimes(process.0, &mut creation, &mut exit, &mut kernel, &mut user) }
            .ok()?;
        let mut counters = PROCESS_MEMORY_COUNTERS {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        let size = counters.cb;
        // SAFETY: the structure size is given.
        unsafe { GetProcessMemoryInfo(process.0, &mut counters, size) }.ok()?;
        Some((
            filetime_ms(&kernel) + filetime_ms(&user),
            counters.WorkingSetSize as u64,
        ))
    }

    fn processes_with_window() -> HashSet<u32> {
        gd_common::win::visible_windows()
            .into_iter()
            .map(|window| window.pid)
            .collect()
    }

    fn on_process(state: &Mutex<Collected>, record: &EventRecord, locator: &SchemaLocator) {
        // Opcode 1: process start, opcode 2: process end.
        let opcode = record.opcode();
        if opcode != 1 && opcode != 2 {
            return;
        }
        let Ok(schema) = locator.event_schema(record) else {
            return;
        };
        let parser = Parser::create(record, &schema);
        let pid: u32 = parser.try_parse("ProcessId").unwrap_or(0);
        if opcode == 2 {
            let mut state = lock(state);
            if state.known.contains(&pid) {
                state.push_event(MonitorEvent::ProcessEnd {
                    time: now_ms(),
                    pid,
                });
            }
            return;
        }
        let parent_pid: u32 = parser.try_parse("ParentId").unwrap_or(0);
        let image: String = parser.try_parse("ImageFileName").unwrap_or_default();
        let command_line: String = parser.try_parse("CommandLine").unwrap_or_default();
        let mut state = lock(state);
        if state.known.contains(&parent_pid) {
            state.known.insert(pid);
        }
        if state.starts.len() < MAX_EVENTS {
            state.starts.push(StartRecord {
                time: now_ms(),
                pid,
                parent_pid,
                image,
                command_line,
            });
        } else {
            state.dropped += 1;
        }
    }

    fn on_dns(state: &Mutex<Collected>, record: &EventRecord, locator: &SchemaLocator) {
        // Event 3006: query started.
        if record.event_id() != 3006 {
            return;
        }
        let pid = record.process_id();
        if !lock(state).known.contains(&pid) {
            return;
        }
        let Ok(schema) = locator.event_schema(record) else {
            return;
        };
        let name: String = Parser::create(record, &schema)
            .try_parse("QueryName")
            .unwrap_or_default();
        if !name.is_empty() {
            lock(state).push_event(MonitorEvent::DnsQuery {
                time: now_ms(),
                pid,
                name,
            });
        }
    }

    /// A program of the box tries to reach an address: the network filter then blocks it.
    fn on_socket(state: &Mutex<Collected>, record: &EventRecord, locator: &SchemaLocator) {
        if !SOCKET_EVENTS.contains(&record.event_id()) {
            return;
        }
        let pid = record.process_id();
        if !lock(state).known.contains(&pid) {
            return;
        }
        let Ok(schema) = locator.event_schema(record) else {
            return;
        };
        let parser = Parser::create(record, &schema);
        // The same event is written when the call starts (0) and when it ends (1).
        if parser.try_parse::<u32>("EnterExit").unwrap_or(0) != 0 {
            return;
        }
        let address: Vec<u8> = parser.try_parse("Address").unwrap_or_default();
        if let Some((address, port)) = socket_address(&address) {
            lock(state).push_event(MonitorEvent::NetworkConnect {
                time: now_ms(),
                pid,
                address,
                port,
            });
        }
    }

    fn on_audit(state: &Mutex<Collected>, record: &EventRecord, locator: &SchemaLocator) {
        // Event 5: a process handle was opened.
        if record.event_id() != 5 {
            return;
        }
        let pid = record.process_id();
        if !lock(state).known.contains(&pid) {
            return;
        }
        let Ok(schema) = locator.event_schema(record) else {
            return;
        };
        let parser = Parser::create(record, &schema);
        let target_pid: u32 = parser.try_parse("TargetProcessId").unwrap_or(0);
        let access: u32 = parser.try_parse("DesiredAccess").unwrap_or(0);
        if access & INJECTION_RIGHTS == 0 || target_pid == pid || target_pid == 0 {
            return;
        }
        if lock(state).known.contains(&target_pid) {
            return;
        }
        let target_image = process_image(target_pid).unwrap_or_default();
        lock(state).push_event(MonitorEvent::ProcessAccess {
            time: now_ms(),
            pid,
            target_pid,
            target_image,
            access,
        });
    }

    /// Collector running until `stop` is set.
    pub struct Collector {
        state: Arc<Mutex<Collected>>,
        kernel: Option<KernelTrace>,
        user: Option<UserTrace>,
        errors: Vec<String>,
        started_at: i64,
        box_name: String,
    }

    impl Collector {
        /// Starts the ETW sessions. `connections`: also records the connections, which only
        /// exist when the network of the box is blocked by the filter.
        pub fn start(box_name: &str, connections: bool) -> Collector {
            let state = Arc::new(Mutex::new(Collected::default()));
            let mut errors = Vec::new();

            let process_state = state.clone();
            let process_provider = Provider::kernel(&kernel_providers::PROCESS_PROVIDER)
                .add_callback(move |record: &EventRecord, locator: &SchemaLocator| {
                    on_process(&process_state, record, locator);
                })
                .build();
            // A session left by an interrupted test would prevent the start.
            let kernel_name = format!("GameDweller-{box_name}-Kernel");
            let user_name = format!("GameDweller-{box_name}-User");
            let _ = ferrisetw::trace::stop_trace_by_name(&kernel_name);
            let _ = ferrisetw::trace::stop_trace_by_name(&user_name);
            let kernel = KernelTrace::new()
                .named(kernel_name)
                .enable(process_provider)
                .start_and_process()
                .map_err(|error| errors.push(format!("kernel trace: {error:?}")))
                .ok();

            let dns_state = state.clone();
            let dns = Provider::by_guid(DNS_CLIENT)
                .add_callback(move |record: &EventRecord, locator: &SchemaLocator| {
                    on_dns(&dns_state, record, locator);
                })
                .build();
            let audit_state = state.clone();
            let audit = Provider::by_guid(AUDIT_API_CALLS)
                .add_callback(move |record: &EventRecord, locator: &SchemaLocator| {
                    on_audit(&audit_state, record, locator);
                })
                .build();
            let socket_state = state.clone();
            let mut user = UserTrace::new().named(user_name).enable(dns).enable(audit);
            if connections {
                let sockets = Provider::by_guid(SOCKETS)
                    .add_filter(EventFilter::ByEventIds(SOCKET_EVENTS.to_vec()))
                    .add_callback(move |record: &EventRecord, locator: &SchemaLocator| {
                        on_socket(&socket_state, record, locator);
                    })
                    .build();
                user = user.enable(sockets);
            }
            let user = user
                .start_and_process()
                .map_err(|error| errors.push(format!("user trace: {error:?}")))
                .ok();

            Collector {
                state,
                kernel,
                user,
                errors,
                started_at: now_ms(),
                box_name: box_name.to_owned(),
            }
        }

        /// Whether the main ETW session runs.
        pub fn is_running(&self) -> bool {
            self.kernel.is_some()
        }

        pub fn errors(&self) -> &[String] {
            &self.errors
        }

        /// Takes the pending entries of the Sandboxie monitor.
        fn read_monitor(&self, api: &SbieApi) {
            let time = now_ms();
            let mut traces = Vec::new();
            for _ in 0..MONITOR_BATCH {
                match api.next_monitor_entry() {
                    MonitorRead::Entry(entry) => {
                        traces.extend(crate::sandbox_trace::trace(&entry, time))
                    }
                    MonitorRead::Skipped => {}
                    MonitorRead::Empty => break,
                }
            }
            let mut state = lock(&self.state);
            for trace in traces {
                state.push_trace(trace);
            }
        }

        /// Records the box processes listed by Sandboxie, samples their resource usage
        /// and reads the Sandboxie monitor, until `should_stop` returns `true` or `max`
        /// elapses.
        pub fn watch(&self, api: Option<&SbieApi>, should_stop: &dyn Fn() -> bool, max: Duration) {
            let started = std::time::Instant::now();
            let mut images: HashMap<u32, String> = HashMap::new();
            // The monitor of the session is left running if another program reads it.
            let monitor = api.and_then(|api| api.start_monitor().map(|running| (api, running)));
            while !should_stop() && started.elapsed() < max {
                let listed = api
                    .map(|api| api.box_processes(&self.box_name))
                    .unwrap_or_default();
                let windows = processes_with_window();
                let time = now_ms();
                let mut samples = Vec::new();
                for pid in &listed {
                    let Some(process) = open_process(*pid) else {
                        continue;
                    };
                    let image = images
                        .entry(*pid)
                        .or_insert_with(|| process_image(*pid).unwrap_or_default())
                        .clone();
                    if let Some((cpu_ms, working_set)) = cpu_and_memory(&process) {
                        samples.push(ResourceSample {
                            time,
                            pid: *pid,
                            image,
                            cpu_ms,
                            working_set,
                            has_window: windows.contains(pid),
                        });
                    }
                }
                {
                    let mut state = lock(&self.state);
                    state.known.extend(listed.iter().copied());
                    for sample in samples {
                        if state.samples.len() < MAX_SAMPLES {
                            state.samples.push(sample);
                        }
                    }
                }
                let sampled = std::time::Instant::now();
                while sampled.elapsed() < SAMPLE_INTERVAL && !should_stop() {
                    if let Some((api, _)) = monitor {
                        self.read_monitor(api);
                    }
                    std::thread::sleep(MONITOR_INTERVAL);
                }
            }
            if let Some((api, already_running)) = monitor {
                self.read_monitor(api);
                if !already_running {
                    api.stop_monitor();
                }
            }
        }

        /// Stops the sessions and returns what was collected.
        pub fn finish(mut self, sandboxie_version: Option<String>) -> MonitorOutput {
            // Late events are delivered after a short delay.
            std::thread::sleep(Duration::from_secs(2));
            if let Some(kernel) = self.kernel.take() {
                let _ = kernel.stop();
            }
            if let Some(user) = self.user.take() {
                let _ = user.stop();
            }
            let collected = std::mem::take(&mut *lock(&self.state));
            let mut output = collected.into_output(&self.box_name, self.started_at, now_ms());
            output.etw = self.errors.iter().all(|error| !error.starts_with("kernel"));
            output.etw_error = (!self.errors.is_empty()).then(|| self.errors.join("; "));
            output.sandboxie_version = sandboxie_version;
            output
        }
    }

    /// Loads the Sandboxie interface used to list the box processes.
    pub fn sandboxie_api(root: &Path) -> Option<SbieApi> {
        SbieApi::load(root).ok()
    }
}

#[cfg(windows)]
pub use imp::{Collector, sandboxie_api};

#[cfg(test)]
mod tests {
    use super::*;

    fn start(time: i64, pid: u32, parent_pid: u32, image: &str) -> StartRecord {
        StartRecord {
            time,
            pid,
            parent_pid,
            image: image.into(),
            command_line: image.into(),
        }
    }

    #[test]
    fn rebuilds_the_box_tree() {
        let starts = vec![
            start(1, 100, 4, "gd-probe.exe"),
            start(2, 200, 100, "setup.exe"),
            start(3, 300, 200, "powershell.exe"),
            start(4, 400, 999, "unrelated.exe"),
            start(5, 500, 300, "conhost.exe"),
        ];
        let seeds: HashSet<u32> = [100].into_iter().collect();
        let tree = box_tree(&seeds, &starts);
        let mut members: Vec<u32> = tree.into_iter().collect();
        members.sort_unstable();
        assert_eq!(members, vec![100, 200, 300, 500]);
    }

    #[test]
    fn reused_ids_before_the_parent_are_ignored() {
        // Process 200 existed (another program) before the box process 100 started.
        let starts = vec![
            start(1, 200, 100, "old-child.exe"),
            start(5, 100, 4, "gd-probe.exe"),
        ];
        let seeds: HashSet<u32> = [100].into_iter().collect();
        assert!(!box_tree(&seeds, &starts).contains(&200));
    }

    #[test]
    fn destinations_of_the_connections() {
        let ipv4 = [2, 0, 0x01, 0xBB, 192, 0, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(socket_address(&ipv4), Some(("192.0.2.1".to_owned(), 443)));
        let mut ipv6 = vec![23, 0, 0, 53, 0, 0, 0, 0];
        ipv6.extend([
            0x20, 0x01, 0x48, 0x60, 0x48, 0x60, 0, 0, 0, 0, 0, 0, 0, 0, 0x88, 0x88,
        ]);
        ipv6.extend([0; 4]);
        let google = "2001:4860:4860::8888".to_owned();
        assert_eq!(socket_address(&ipv6), Some((google, 53)));
        assert_eq!(socket_address(&[1, 0, 0, 0, 0, 0, 0, 0]), None);
        assert_eq!(socket_address(&[2, 0, 0]), None);
    }

    #[test]
    fn only_the_programs_outside_of_the_box_are_opened_from_it() {
        let access = |time: i64, target_pid: u32| MonitorEvent::ProcessAccess {
            time,
            pid: 100,
            target_pid,
            target_image: String::new(),
            access: 0x1F_0FFF,
        };
        let mut collected = Collected::default();
        collected.known.insert(100);
        collected.starts = vec![
            start(1_000, 100, 4, "game"),
            // a child of the game, whose start is read after its parent opened it
            start(2_500, 200, 100, "game"),
            start(2_600, 300, 7, "explorer"),
            // the id of a program of the machine, used again by the box much later
            start(1_500, 400, 7, "other"),
            start(60_000, 400, 100, "game"),
        ];
        for event in [
            access(2_000, 200),
            access(3_000, 300),
            access(4_000, 400),
            access(61_000, 400),
        ] {
            collected.push_event(event);
        }
        let output = collected.into_output("GD_Test_1", 0, 70_000);
        let opened: Vec<(i64, u32)> = output
            .events
            .iter()
            .filter_map(|event| match event {
                MonitorEvent::ProcessAccess {
                    time, target_pid, ..
                } => Some((*time, *target_pid)),
                _ => None,
            })
            .collect();
        assert_eq!(opened, [(3_000, 300), (4_000, 400)]);
    }

    #[test]
    fn output_keeps_only_box_events() {
        let mut collected = Collected::default();
        collected.known.insert(100);
        collected.starts = vec![
            start(1, 100, 4, "probe"),
            start(2, 200, 100, "setup"),
            start(3, 300, 7, "other"),
        ];
        collected.push_event(MonitorEvent::DnsQuery {
            time: 4,
            pid: 200,
            name: "x.example".into(),
        });
        collected.push_event(MonitorEvent::DnsQuery {
            time: 5,
            pid: 300,
            name: "y.example".into(),
        });
        for pid in [200, 300] {
            collected.push_trace(SandboxTrace {
                time: 6,
                pid,
                kind: crate::model::TraceKind::Ipc,
                name: r"\RPC Control\bthserv".into(),
                caller: None,
                opened: false,
            });
        }
        let output = collected.into_output("GD_Test_1", 0, 10);
        assert_eq!(output.box_pids, vec![100, 200]);
        assert_eq!(output.events.len(), 3);
        assert_eq!(output.traces.len(), 1);
        assert_eq!(output.traces[0].pid, 200);
        assert!(output.processors >= 1);
    }
}
