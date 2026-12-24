//! Network activity of an isolated test. Internet access is blocked in the box, so what
//! matters is which program tried to reach the network and where: the attempts are
//! grouped by program and destination, the programs are classified (program of the game,
//! system tool, program of a temporary folder, other program) and the destinations are
//! compared with a local indicator list (`network-indicators.toml`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::IpAddr;
use std::sync::OnceLock;

use gd_common::files::base_name;
use gd_common::win::path_in_folder;
use serde::Serialize;
use serde_json::json;

use crate::boxfs::{BoxFile, LoggedMessage};
use crate::model::{BLOCK_CHECK, MonitorEvent, MonitorOutput};
use crate::rules::{Observation, Source};

/// Embedded indicator list.
pub const INDICATORS_TOML: &str = include_str!("../network-indicators.toml");

/// Sandboxie message of a blocked Internet access (`… - game.exe [Box]`).
pub const INTERNET_BLOCKED: u32 = 1307;

/// System tools whose network access is reported as a high-severity behaviour.
const SYSTEM_TOOLS: [&str; 10] = [
    "powershell.exe",
    "pwsh.exe",
    "cmd.exe",
    "rundll32.exe",
    "mshta.exe",
    "wscript.exe",
    "cscript.exe",
    "certutil.exe",
    "bitsadmin.exe",
    "regsvr32.exe",
];

/// Extensions of the programs and scripts whose execution after a network attempt is
/// reported.
const EXECUTABLE_EXTENSIONS: [&str; 13] = [
    ".exe", ".dll", ".scr", ".com", ".ps1", ".vbs", ".vbe", ".js", ".jse", ".wsf", ".hta", ".bat",
    ".cmd",
];

/// Redistributable packages that installers commonly extract and run (not reported as a
/// program executed after a network attempt).
const REDISTRIBUTABLES: [&str; 13] = [
    "vcredist",
    "vc_redist",
    "vcrun",
    "dxsetup",
    "dxwebsetup",
    "directx",
    "physx",
    "oalinst",
    "dotnet",
    "ndp4",
    "ue4prereq",
    "ueprereq",
    "xnafx",
];

/// Address to which the programs based on Chromium open a socket, without sending anything, to
/// know whether IPv6 works: it says nothing about the game.
const CONNECTIVITY_CHECK: (&str, u16) = ("2001:4860:4860::8888", 53);

/// Distinct destinations within [`BURST_WINDOW_MS`] above which the activity is reported.
const BURST_DESTINATIONS: usize = 20;
const BURST_WINDOW_MS: i64 = 60_000;

/// Destinations kept in the evidence of a program.
const MAX_EVIDENCE_TARGETS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkKind {
    /// Name resolution.
    Dns,
    /// Connection to an address.
    Connection,
    /// Access blocked by Sandboxie (message 1307, without destination).
    Blocked,
}

/// Which program tried to reach the network.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkRole {
    /// Program of the game folder, or of the downloaded files (installer).
    Game,
    SystemTool,
    /// Program started from a temporary folder or from AppData.
    TempProgram,
    Other,
}

impl NetworkRole {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Game => "game",
            Self::SystemTool => "system_tool",
            Self::TempProgram => "temp_program",
            Self::Other => "other",
        }
    }
}

/// Attempts of one program towards one destination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkAttempt {
    /// File name of the program.
    pub process: String,
    /// Full path of the program, or its file name when unknown.
    pub path: String,
    pub role: NetworkRole,
    /// File name of the program that started it, when known.
    pub parent: Option<String>,
    pub kind: NetworkKind,
    /// Name or address; empty for an access blocked by Sandboxie.
    pub target: String,
    pub port: Option<u16>,
    pub count: u32,
    pub first_seen: Option<i64>,
    /// Category of the indicator list matched by the destination.
    pub indicator: Option<String>,
    /// Connection to a public address without any name resolution before it.
    pub direct_ip: bool,
}

/// Indicator list: category → host names.
pub type Indicators = BTreeMap<String, Vec<String>>;

/// Parses an indicator list.
pub fn parse_indicators(text: &str) -> Result<Indicators, String> {
    toml::from_str(text).map_err(|error| error.to_string())
}

/// The embedded indicator list (empty if it cannot be read, which a test prevents).
pub fn indicators() -> &'static Indicators {
    static LIST: OnceLock<Indicators> = OnceLock::new();
    LIST.get_or_init(|| parse_indicators(INDICATORS_TOML).unwrap_or_default())
}

/// Category of the indicator list matching a host name (the name or a parent domain).
pub fn indicator_category(name: &str, list: &Indicators) -> Option<String> {
    let name = name.trim().trim_end_matches('.').to_lowercase();
    list.iter()
        .find(|(_, hosts)| {
            hosts.iter().any(|host| {
                name == *host
                    || name
                        .strip_suffix(host.as_str())
                        .is_some_and(|rest| rest.ends_with('.'))
            })
        })
        .map(|(category, _)| category.clone())
}

/// Loopback, local network, link-local, multicast or unspecified address.
pub fn is_private_address(address: &str) -> bool {
    let trimmed = address.trim_start_matches('[').trim_end_matches(']');
    match trimmed.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_multicast()
                || ip.is_broadcast()
                || ip.is_unspecified()
        }
        Ok(IpAddr::V6(ip)) => {
            let first = ip.segments()[0];
            ip.is_loopback()
                || ip.is_multicast()
                || ip.is_unspecified()
                // Unique local (fc00::/7) and link-local (fe80::/10).
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
                || ip
                    .to_ipv4_mapped()
                    .is_some_and(|v4| is_private_address(&v4.to_string()))
        }
        Err(_) => false,
    }
}

/// Program of the network activity.
fn role(path: &str, game_folders: &[String]) -> NetworkRole {
    let lower = path.to_lowercase();
    if game_folders
        .iter()
        .any(|folder| path_in_folder(&lower, folder))
    {
        NetworkRole::Game
    } else if SYSTEM_TOOLS.contains(&base_name(&lower)) {
        NetworkRole::SystemTool
    } else if lower.contains(r"\temp\") || lower.contains(r"\appdata\") {
        NetworkRole::TempProgram
    } else {
        NetworkRole::Other
    }
}

/// Program named in a Sandboxie message (`… - game.exe [GD_Test_1]`).
fn message_program(text: &str) -> Option<String> {
    let before_box = text.rsplit_once(" [").map_or(text, |(before, _)| before);
    let name = match before_box.rsplit_once(" - ") {
        Some((_, name)) => name.trim(),
        // Older formats: the program is the last word.
        None => before_box
            .split_whitespace()
            .last()
            .filter(|word| word.to_lowercase().ends_with(".exe"))?,
    };
    (!name.is_empty()).then(|| name.to_owned())
}

/// What the analysis needs to know about the network activity.
pub struct NetworkInput<'a> {
    pub monitor: Option<&'a MonitorOutput>,
    pub messages: &'a [LoggedMessage],
    pub files: &'a [BoxFile],
    /// Game folder and downloaded files: their programs belong to the game.
    pub game_folders: &'a [String],
}

/// Network attempts and the observations given to the rules.
#[derive(Debug, Default)]
pub struct NetworkAnalysis {
    pub attempts: Vec<NetworkAttempt>,
    pub observations: Vec<Observation>,
}

#[derive(Default)]
struct Programs {
    /// Process id → full program path.
    by_pid: HashMap<u32, String>,
    /// Process id → parent process id.
    parents: HashMap<u32, u32>,
    /// Lower-case file name → full paths seen.
    by_name: HashMap<String, Vec<String>>,
}

impl Programs {
    fn add(&mut self, pid: Option<u32>, path: &str) {
        if path.is_empty() {
            return;
        }
        if let Some(pid) = pid {
            self.by_pid.entry(pid).or_insert_with(|| path.to_owned());
        }
        let paths = self
            .by_name
            .entry(base_name(path).to_lowercase())
            .or_default();
        if !paths.iter().any(|known| known.eq_ignore_ascii_case(path)) {
            paths.push(path.to_owned());
        }
    }

    /// File name of the parent program of a process.
    fn parent(&self, pid: u32) -> Option<String> {
        let parent = self.parents.get(&pid)?;
        self.by_pid
            .get(parent)
            .map(|path| base_name(path).to_owned())
    }

    /// Full path of a program known by its file name, preferring the game folder.
    fn resolve(&self, name: &str, game_folders: &[String]) -> String {
        let Some(paths) = self.by_name.get(&name.to_lowercase()) else {
            return name.to_owned();
        };
        paths
            .iter()
            .find(|path| role(path, game_folders) == NetworkRole::Game)
            .or_else(|| paths.first())
            .cloned()
            .unwrap_or_else(|| name.to_owned())
    }
}

/// One network attempt, before grouping.
struct Seen {
    path: String,
    parent: Option<String>,
    kind: NetworkKind,
    target: String,
    port: Option<u16>,
    time: Option<i64>,
    direct: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Key {
    path: String,
    kind: NetworkKind,
    target: String,
    port: Option<u16>,
}

/// Groups the network attempts, classifies the programs and builds the observations.
pub fn analyze_network(input: &NetworkInput<'_>) -> NetworkAnalysis {
    let mut programs = Programs::default();
    let events: &[MonitorEvent] = input
        .monitor
        .map_or(&[][..], |monitor| monitor.events.as_slice());
    for event in events {
        if let MonitorEvent::ProcessStart {
            pid,
            parent_pid,
            image,
            command_line,
            ..
        } = event
        {
            programs.parents.insert(*pid, *parent_pid);
            programs.add(
                Some(*pid),
                &crate::report::program_path(command_line, image),
            );
        }
    }
    for sample in input
        .monitor
        .map_or(&[][..], |monitor| monitor.samples.as_slice())
    {
        programs.add(Some(sample.pid), &sample.image);
    }
    for file in input.files {
        let lower = file.path.to_lowercase();
        if EXECUTABLE_EXTENSIONS.iter().any(|ext| lower.ends_with(ext)) {
            programs.add(None, &file.path);
        }
    }

    // Name resolutions by process, to recognise connections made without one.
    let mut first_dns: HashMap<u32, i64> = HashMap::new();
    for event in events {
        if let MonitorEvent::DnsQuery { time, pid, .. } = event {
            let first = first_dns.entry(*pid).or_insert(*time);
            *first = (*first).min(*time);
        }
    }

    let mut grouped: BTreeMap<Key, NetworkAttempt> = BTreeMap::new();
    let mut record = |seen: Seen| {
        let key = Key {
            path: seen.path.to_lowercase(),
            kind: seen.kind,
            target: seen.target.to_lowercase(),
            port: seen.port,
        };
        let entry = grouped.entry(key).or_insert_with(|| NetworkAttempt {
            process: base_name(&seen.path).to_owned(),
            role: role(&seen.path, input.game_folders),
            parent: seen.parent,
            indicator: (seen.kind == NetworkKind::Dns)
                .then(|| indicator_category(&seen.target, indicators()))
                .flatten(),
            path: seen.path,
            kind: seen.kind,
            target: seen.target,
            port: seen.port,
            count: 0,
            first_seen: seen.time,
            direct_ip: false,
        });
        entry.count += 1;
        entry.direct_ip |= seen.direct;
        entry.first_seen = match (entry.first_seen, seen.time) {
            (Some(known), Some(time)) => Some(known.min(time)),
            (known, time) => known.or(time),
        };
    };
    for event in events {
        match event {
            MonitorEvent::DnsQuery { time, pid, name } => record(Seen {
                path: programs.by_pid.get(pid).cloned().unwrap_or_default(),
                parent: programs.parent(*pid),
                kind: NetworkKind::Dns,
                target: name.clone(),
                port: None,
                time: Some(*time),
                direct: false,
            }),
            MonitorEvent::NetworkConnect {
                time,
                pid,
                address,
                port,
            } => {
                // Recognised by their destination: the name of a program proves nothing.
                let is_block_check =
                    *address == BLOCK_CHECK.ip().to_string() && *port == BLOCK_CHECK.port();
                if is_block_check || (address.as_str(), *port) == CONNECTIVITY_CHECK {
                    continue;
                }
                let path = programs.by_pid.get(pid).cloned().unwrap_or_default();
                let resolved_before = first_dns.get(pid).is_some_and(|first| first <= time);
                record(Seen {
                    path,
                    parent: programs.parent(*pid),
                    kind: NetworkKind::Connection,
                    target: address.clone(),
                    port: Some(*port),
                    time: Some(*time),
                    direct: !resolved_before && !is_private_address(address),
                });
            }
            _ => {}
        }
    }
    let mut blocked_messages = Vec::new();
    for (index, message) in input.messages.iter().enumerate() {
        if message.code != INTERNET_BLOCKED {
            continue;
        }
        let path = message_program(&message.text)
            .map(|name| programs.resolve(&name, input.game_folders))
            .unwrap_or_default();
        blocked_messages.push((index, path.clone()));
        record(Seen {
            path,
            parent: None,
            kind: NetworkKind::Blocked,
            target: String::new(),
            port: None,
            time: message.time,
            direct: false,
        });
    }
    let attempts: Vec<NetworkAttempt> = grouped.into_values().collect();

    let mut observations = Vec::new();
    for attempt in &attempts {
        let mut tags = vec![attempt.role.tag().to_owned()];
        if attempt.indicator.is_some() {
            tags.push("indicator".to_owned());
        }
        if attempt.direct_ip {
            tags.push("direct_ip".to_owned());
        }
        if attempt.kind == NetworkKind::Connection && is_private_address(&attempt.target) {
            tags.push("private".to_owned());
        }
        let source = match attempt.kind {
            NetworkKind::Dns => Source::Dns,
            NetworkKind::Connection => Source::Network,
            // Reported through the Sandboxie message itself (below).
            NetworkKind::Blocked => continue,
        };
        let mut observation = Observation::new(
            source,
            json!({
                "image": attempt.process,
                "path": attempt.path,
                "parent": attempt.parent,
                "target": attempt.target,
                "port": attempt.port,
                "count": attempt.count,
                "indicator": attempt.indicator,
            }),
        );
        observation.image = attempt.process.to_lowercase();
        observation.path = attempt.target.to_lowercase();
        observation.tags = tags;
        observations.push(observation);
    }
    // Sandboxie messages: the program named in the message decides the tags.
    for (index, message) in input.messages.iter().enumerate() {
        let mut observation = Observation::new(
            Source::Message,
            json!({ "code": message.code, "text": message.text }),
        );
        observation.code = Some(message.code);
        observation.data = message.text.to_lowercase();
        if let Some((_, path)) = blocked_messages.iter().find(|(i, _)| *i == index) {
            observation.image = base_name(path).to_lowercase();
            observation.tags = vec![role(path, input.game_folders).tag().to_owned()];
        }
        observations.push(observation);
    }

    // One summary per program.
    let mut by_program: BTreeMap<String, Vec<&NetworkAttempt>> = BTreeMap::new();
    for attempt in &attempts {
        by_program
            .entry(attempt.path.to_lowercase())
            .or_default()
            .push(attempt);
    }
    for list in by_program.values() {
        let Some(first) = list.first() else {
            continue;
        };
        let targets: BTreeSet<&str> = list
            .iter()
            .map(|attempt| attempt.target.as_str())
            .filter(|target| !target.is_empty())
            .collect();
        let mut tags = vec![first.role.tag().to_owned()];
        if is_burst(list) {
            tags.push("burst".to_owned());
        }
        let mut observation = Observation::new(
            Source::NetworkActivity,
            json!({
                "image": first.process,
                "path": first.path,
                "targets": targets.iter().take(MAX_EVIDENCE_TARGETS).collect::<Vec<_>>(),
                "destinations": targets.len(),
                "attempts": list.iter().map(|attempt| attempt.count).sum::<u32>(),
            }),
        );
        observation.image = first.process.to_lowercase();
        observation.path = first.path.to_lowercase();
        observation.tags = tags;
        observations.push(observation);
    }

    if let Some(sequence) = network_then_execute(events, &attempts, input) {
        observations.push(sequence);
    }
    NetworkAnalysis {
        attempts,
        observations,
    }
}

/// More than [`BURST_DESTINATIONS`] distinct destinations within one minute.
fn is_burst(attempts: &[&NetworkAttempt]) -> bool {
    let mut first: HashMap<&str, i64> = HashMap::new();
    for attempt in attempts {
        if attempt.target.is_empty() {
            continue;
        }
        if let Some(time) = attempt.first_seen {
            let known = first.entry(attempt.target.as_str()).or_insert(time);
            *known = (*known).min(time);
        }
    }
    let mut times: Vec<i64> = first.into_values().collect();
    times.sort_unstable();
    times
        .windows(BURST_DESTINATIONS + 1)
        .any(|window| window[BURST_DESTINATIONS] - window[0] < BURST_WINDOW_MS)
}

/// A program or script written in the box (outside the game) executed after the first
/// network attempt.
fn network_then_execute(
    events: &[MonitorEvent],
    attempts: &[NetworkAttempt],
    input: &NetworkInput<'_>,
) -> Option<Observation> {
    let first = attempts
        .iter()
        .filter(|attempt| attempt.kind != NetworkKind::Blocked)
        .filter_map(|attempt| attempt.first_seen.map(|time| (time, attempt)))
        .min_by_key(|(time, _)| *time)?;
    let written: Vec<String> = input
        .files
        .iter()
        .map(|file| file.path.to_lowercase())
        .filter(|path| EXECUTABLE_EXTENSIONS.iter().any(|ext| path.ends_with(ext)))
        .filter(|path| role(path, input.game_folders) != NetworkRole::Game)
        .filter(|path| {
            let name = base_name(path);
            !REDISTRIBUTABLES.iter().any(|redist| name.contains(redist))
        })
        .collect();
    if written.is_empty() {
        return None;
    }
    events.iter().find_map(|event| {
        let MonitorEvent::ProcessStart {
            time,
            image,
            command_line,
            ..
        } = event
        else {
            return None;
        };
        if *time < first.0 {
            return None;
        }
        let program = crate::report::program_path(command_line, image).to_lowercase();
        let command = command_line.to_lowercase();
        let executed = written
            .iter()
            .find(|path| program == **path || command.contains(path.as_str()))?;
        let mut observation = Observation::new(
            Source::NetworkActivity,
            json!({
                "image": first.1.process,
                "target": first.1.target,
                "executed": executed,
                "commandLine": command_line,
            }),
        );
        observation.image = base_name(executed).to_owned();
        observation.path = executed.clone();
        observation.tags = vec!["then_execute".to_owned()];
        Some(observation)
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const GAME: &str = r"D:\Games\Undertale";

    fn folders() -> Vec<String> {
        vec![GAME.to_owned(), r"D:\Downloads\Undertale".to_owned()]
    }

    fn start(time: i64, pid: u32, path: &str) -> MonitorEvent {
        MonitorEvent::ProcessStart {
            time,
            pid,
            parent_pid: 1,
            image: base_name(path).to_owned(),
            command_line: format!("\"{path}\""),
        }
    }

    fn monitor(events: Vec<MonitorEvent>) -> MonitorOutput {
        MonitorOutput {
            box_name: "GD_Test_1".into(),
            etw: true,
            events,
            ..MonitorOutput::default()
        }
    }

    fn file(path: &str) -> BoxFile {
        BoxFile {
            path: path.to_owned(),
            box_path: PathBuf::new(),
            size: 1,
        }
    }

    fn blocked(name: &str) -> LoggedMessage {
        LoggedMessage {
            code: INTERNET_BLOCKED,
            text: format!(
                "SBIE1307 Program cannot access the Internet due to restrictions - {name} [GD_Test_1]"
            ),
            time: None,
        }
    }

    fn tags_of(analysis: &NetworkAnalysis, source: Source) -> Vec<Vec<String>> {
        analysis
            .observations
            .iter()
            .filter(|observation| observation.source == source)
            .map(|observation| observation.tags.clone())
            .collect()
    }

    #[test]
    fn the_indicator_list_is_valid() {
        let list = parse_indicators(INDICATORS_TOML).unwrap();
        assert!(list.len() >= 7);
        let docs = include_str!("../../../docs/security-rules.md");
        let mut seen = BTreeSet::new();
        for (category, hosts) in &list {
            assert!(docs.contains(&format!("`{category}`")), "{category}");
            for host in hosts {
                assert_eq!(host, &host.to_lowercase());
                assert!(!host.contains('/') && !host.contains(':'), "{host}");
                assert!(seen.insert(host.clone()), "duplicate {host}");
            }
        }
        assert_eq!(indicators(), &list);
    }

    #[test]
    fn indicator_categories() {
        let list = indicators();
        assert_eq!(
            indicator_category("pastebin.com", list).as_deref(),
            Some("paste_site")
        );
        assert_eq!(
            indicator_category("abc.eu.ngrok.io.", list).as_deref(),
            Some("tunnel")
        );
        assert_eq!(
            indicator_category("API.Telegram.org", list).as_deref(),
            Some("telegram_api")
        );
        assert_eq!(indicator_category("notpastebin.com", list), None);
        assert_eq!(indicator_category("store.steampowered.com", list), None);
    }

    #[test]
    fn private_addresses() {
        for address in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.10",
            "169.254.1.1",
            "::1",
            "fe80::1",
            "fd00::5",
            "239.255.255.250",
            "[::1]",
        ] {
            assert!(is_private_address(address), "{address}");
        }
        for address in ["8.8.8.8", "2606:4700::1111", "steam.example"] {
            assert!(!is_private_address(address), "{address}");
        }
    }

    #[test]
    fn programs_named_in_messages() {
        assert_eq!(
            message_program("SBIE1307 Program cannot access the Internet due to restrictions - UNDERTALE.exe [GD_Test_1]").as_deref(),
            Some("UNDERTALE.exe")
        );
        assert_eq!(
            message_program("SBIE1307 … powershell.exe [GD_Test_7]").as_deref(),
            Some("powershell.exe")
        );
        assert_eq!(message_program("SBIE1307 nothing"), None);
    }

    #[test]
    fn only_the_checks_of_the_network_are_left_out() {
        let connect = |pid: u32, address: &str, port: u16| MonitorEvent::NetworkConnect {
            time: 20,
            pid,
            address: address.to_owned(),
            port,
        };
        let events = monitor(vec![
            start(10, 4, r"C:\gd-probe-1\gd-probe.exe"),
            start(10, 5, r"D:\Games\Undertale\UNDERTALE.exe"),
            start(10, 6, r"C:\Users\A\AppData\Local\Temp\WerFault.exe"),
            connect(4, "192.0.2.1", 443),
            connect(5, "2001:4860:4860::8888", 53),
            connect(6, "203.0.113.7", 443),
        ]);
        let analysis = analyze_network(&NetworkInput {
            monitor: Some(&events),
            messages: &[],
            files: &[],
            game_folders: &folders(),
        });
        let seen: Vec<(&str, &str)> = analysis
            .attempts
            .iter()
            .map(|attempt| (attempt.process.as_str(), attempt.target.as_str()))
            .collect();
        // a program that takes the name of a helper of Windows is still seen
        assert_eq!(seen, [("WerFault.exe", "203.0.113.7")]);
        assert_eq!(analysis.attempts[0].role, NetworkRole::TempProgram);
    }

    #[test]
    fn the_game_blocked_by_sandboxie_is_information() {
        // Undertale: Sandboxie blocks the game, nothing else happens.
        let events = monitor(vec![start(10, 4, r"D:\Games\Undertale\UNDERTALE.exe")]);
        let messages = [blocked("UNDERTALE.exe")];
        let analysis = analyze_network(&NetworkInput {
            monitor: Some(&events),
            messages: &messages,
            files: &[],
            game_folders: &folders(),
        });
        assert_eq!(analysis.attempts.len(), 1);
        assert_eq!(analysis.attempts[0].role, NetworkRole::Game);
        assert_eq!(analysis.attempts[0].kind, NetworkKind::Blocked);
        assert_eq!(
            tags_of(&analysis, Source::Message),
            vec![vec!["game".to_owned()]]
        );
        assert_eq!(
            tags_of(&analysis, Source::NetworkActivity),
            vec![vec!["game".to_owned()]]
        );
    }

    #[test]
    fn the_game_is_recognised_without_events() {
        // No ETW: the program named by Sandboxie is found among the files of the box.
        let messages = [blocked("UNDERTALE.exe")];
        let files = [file(r"D:\Games\Undertale\UNDERTALE.exe")];
        let analysis = analyze_network(&NetworkInput {
            monitor: None,
            messages: &messages,
            files: &files,
            game_folders: &folders(),
        });
        assert_eq!(analysis.attempts[0].role, NetworkRole::Game);
        assert_eq!(
            analysis.attempts[0].path,
            r"D:\Games\Undertale\UNDERTALE.exe"
        );
    }

    #[test]
    fn attempts_are_grouped_and_classified() {
        let events = monitor(vec![
            start(10, 4, r"D:\Games\Undertale\UNDERTALE.exe"),
            start(
                20,
                5,
                r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
            ),
            start(30, 6, r"C:\Users\A\AppData\Local\Temp\svc.exe"),
            start(40, 7, r"C:\Program Files\Tool\tool.exe"),
            MonitorEvent::DnsQuery {
                time: 11,
                pid: 4,
                name: "api.steampowered.com".into(),
            },
            MonitorEvent::DnsQuery {
                time: 12,
                pid: 4,
                name: "api.steampowered.com".into(),
            },
            MonitorEvent::NetworkConnect {
                time: 13,
                pid: 4,
                address: "203.0.113.5".into(),
                port: 443,
            },
            MonitorEvent::NetworkConnect {
                time: 14,
                pid: 4,
                address: "192.168.1.255".into(),
                port: 6000,
            },
            MonitorEvent::DnsQuery {
                time: 21,
                pid: 5,
                name: "pastebin.com".into(),
            },
            MonitorEvent::NetworkConnect {
                time: 31,
                pid: 6,
                address: "198.51.100.7".into(),
                port: 80,
            },
            MonitorEvent::DnsQuery {
                time: 41,
                pid: 7,
                name: "update.tool.example".into(),
            },
        ]);
        let analysis = analyze_network(&NetworkInput {
            monitor: Some(&events),
            messages: &[],
            files: &[],
            game_folders: &folders(),
        });
        let steam = analysis
            .attempts
            .iter()
            .find(|attempt| attempt.target == "api.steampowered.com")
            .unwrap();
        assert_eq!(
            (steam.count, steam.first_seen, steam.role),
            (2, Some(11), NetworkRole::Game)
        );
        let paste = analysis
            .attempts
            .iter()
            .find(|attempt| attempt.target == "pastebin.com")
            .unwrap();
        assert_eq!(paste.role, NetworkRole::SystemTool);
        // Its parent (process 1) is unknown.
        assert_eq!(paste.parent, None);
        assert_eq!(paste.indicator.as_deref(), Some("paste_site"));
        let temp = analysis
            .attempts
            .iter()
            .find(|attempt| attempt.process == "svc.exe")
            .unwrap();
        assert_eq!(temp.role, NetworkRole::TempProgram);
        assert!(temp.direct_ip);
        // The game resolved a name before its connection: not a direct address.
        let game_connection = analysis
            .attempts
            .iter()
            .find(|attempt| attempt.target == "203.0.113.5")
            .unwrap();
        assert!(!game_connection.direct_ip);
        let lan = analysis
            .attempts
            .iter()
            .find(|attempt| attempt.target == "192.168.1.255")
            .unwrap();
        assert!(!lan.direct_ip);
        let other = analysis
            .attempts
            .iter()
            .find(|attempt| attempt.process == "tool.exe")
            .unwrap();
        assert_eq!(other.role, NetworkRole::Other);
        assert_eq!(tags_of(&analysis, Source::NetworkActivity).len(), 4);
    }

    #[test]
    fn the_parent_program_is_recorded() {
        let events = monitor(vec![
            start(10, 4, r"D:\Games\Undertale\UNDERTALE.exe"),
            MonitorEvent::ProcessStart {
                time: 20,
                pid: 5,
                parent_pid: 4,
                image: "powershell.exe".into(),
                command_line: "powershell.exe -c x".into(),
            },
            MonitorEvent::DnsQuery {
                time: 21,
                pid: 5,
                name: "cdn.example".into(),
            },
        ]);
        let analysis = analyze_network(&NetworkInput {
            monitor: Some(&events),
            messages: &[],
            files: &[],
            game_folders: &folders(),
        });
        assert_eq!(analysis.attempts[0].process, "powershell.exe");
        assert_eq!(
            analysis.attempts[0].parent.as_deref(),
            Some("UNDERTALE.exe")
        );
    }

    #[test]
    fn many_destinations_in_a_minute_are_a_burst() {
        let mut events = vec![start(1, 4, r"C:\Program Files\Tool\scan.exe")];
        for i in 0..21 {
            events.push(MonitorEvent::NetworkConnect {
                time: 1_000 + i * 1_000,
                pid: 4,
                address: format!("203.0.113.{i}"),
                port: 445,
            });
        }
        let events = monitor(events);
        let analysis = analyze_network(&NetworkInput {
            monitor: Some(&events),
            messages: &[],
            files: &[],
            game_folders: &folders(),
        });
        let activity = tags_of(&analysis, Source::NetworkActivity);
        assert!(activity[0].contains(&"burst".to_owned()));

        // The same destinations spread over several minutes are not.
        let mut slow = vec![start(1, 4, r"C:\Program Files\Tool\scan.exe")];
        for i in 0..21 {
            slow.push(MonitorEvent::NetworkConnect {
                time: 1_000 + i * 10_000,
                pid: 4,
                address: format!("203.0.113.{i}"),
                port: 445,
            });
        }
        let slow = monitor(slow);
        let analysis = analyze_network(&NetworkInput {
            monitor: Some(&slow),
            messages: &[],
            files: &[],
            game_folders: &folders(),
        });
        assert!(!tags_of(&analysis, Source::NetworkActivity)[0].contains(&"burst".to_owned()));
    }

    #[test]
    fn a_program_written_then_executed_after_a_network_attempt() {
        let events = monitor(vec![
            start(10, 4, r"D:\Games\Undertale\UNDERTALE.exe"),
            MonitorEvent::DnsQuery {
                time: 11,
                pid: 4,
                name: "cdn.example".into(),
            },
            start(20, 5, r"C:\Users\A\AppData\Roaming\upd\payload.exe"),
        ]);
        let files = [
            file(r"C:\Users\A\AppData\Roaming\upd\payload.exe"),
            file(r"D:\Games\Undertale\data.win"),
        ];
        let analysis = analyze_network(&NetworkInput {
            monitor: Some(&events),
            messages: &[],
            files: &files,
            game_folders: &folders(),
        });
        let sequence: Vec<_> = analysis
            .observations
            .iter()
            .filter(|observation| observation.tags.contains(&"then_execute".to_owned()))
            .collect();
        assert_eq!(sequence.len(), 1);
        assert_eq!(
            sequence[0].path,
            r"c:\users\a\appdata\roaming\upd\payload.exe"
        );

        // Executed before any network attempt: not reported.
        let before = monitor(vec![
            start(5, 5, r"C:\Users\A\AppData\Roaming\upd\payload.exe"),
            start(10, 4, r"D:\Games\Undertale\UNDERTALE.exe"),
            MonitorEvent::DnsQuery {
                time: 11,
                pid: 4,
                name: "cdn.example".into(),
            },
        ]);
        let analysis = analyze_network(&NetworkInput {
            monitor: Some(&before),
            messages: &[],
            files: &files,
            game_folders: &folders(),
        });
        assert!(
            !analysis
                .observations
                .iter()
                .any(|observation| observation.tags.contains(&"then_execute".to_owned()))
        );
    }
}
