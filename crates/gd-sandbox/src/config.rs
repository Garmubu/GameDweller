//! Configuration of the disposable test boxes.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Prefix of the boxes created by GameDweller.
pub const BOX_PREFIX: &str = "GD_Test_";

/// Longest box name accepted by Sandboxie.
const MAX_BOX_NAME: usize = 32;

/// Templates of `Templates.ini` written in every test box. `ConfigLevel=10` keeps
/// Sandboxie from adding its default templates without our knowledge, so the ones that
/// help games are listed here (see the table in `docs/security-rules.md`).
pub const TEMPLATES: [&str; 2] = [
    // Lets programs query the Bluetooth service of Windows (`bthserv`), with a short
    // timeout. Without it, Unity games wait about 30 seconds at startup for an answer
    // that never comes (Sandboxie-Plus 0.6.5; the setting `OpenBluetooth=y` of that
    // version was replaced by this template in 0.7.3).
    "OpenBluetooth",
    // Access to the network quality driver (qWave) used by some games; it cannot send
    // anything while the network is blocked.
    "qWave",
];

/// Name of the box of a test (`GD_Test_42`).
pub fn box_name(test_id: i64) -> String {
    format!("{BOX_PREFIX}{test_id}")
}

/// Whether a name is a valid Sandboxie box name (letters, digits and underscores).
pub fn is_valid_box_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_BOX_NAME
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether a box was created by GameDweller.
pub fn is_gamedweller_box(name: &str) -> bool {
    name.starts_with(BOX_PREFIX) && is_valid_box_name(name)
}

/// How the programs of a box are kept from the network.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkMode {
    /// The network devices are closed: every network call of the programs fails. A few of
    /// them do not expect it, and freeze or stop when they start.
    #[default]
    Strict,
    /// The connections are blocked by the Windows filter of Sandboxie (see
    /// [`crate::filter`]) and the name resolution is closed: the programs see a computer
    /// whose network does not answer.
    Filter,
}

impl NetworkMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Strict => "strict",
            Self::Filter => "filter",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Strict, Self::Filter]
            .into_iter()
            .find(|mode| mode.as_str() == text)
    }
}

/// Settings of a test box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoxConfig {
    /// Folder under which the content of the box is stored (one sub-folder per box).
    pub root: PathBuf,
    /// Folders the sandboxed programs may read but never modify (the download).
    pub read_only: Vec<PathBuf>,
    /// How the network is blocked: it always is.
    pub network: NetworkMode,
    /// Largest file of the real machine, in kilobytes, that the sandboxed programs may change:
    /// Sandboxie copies it into the box first, and refuses beyond this size. Without it, the
    /// limit is the one of the version installed: none for the recent ones, 48 MB for the old
    /// ones, less than the files of a game.
    pub copy_limit_kb: Option<u64>,
}

/// One `Sandboxie.ini` line: `setting=value`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setting {
    pub name: &'static str,
    pub value: String,
}

fn setting(name: &'static str, value: impl Into<String>) -> Setting {
    Setting {
        name,
        value: value.into(),
    }
}

fn windows_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_owned()
}

impl BoxConfig {
    /// `Sandboxie.ini` settings of the box, in order. Settings that appear several times
    /// (such as `ReadFilePath`) are appended.
    ///
    /// Only features of the free Sandboxie core are used.
    pub fn settings(&self) -> Vec<Setting> {
        let mut settings = vec![
            setting("Enabled", "y"),
            // Mark the box as configured so that Sandboxie Control does not add its
            // default templates and recovery folders.
            setting("ConfigLevel", "10"),
            setting(
                "FileRootPath",
                format!("{}\\%SANDBOX%", windows_path(&self.root)),
            ),
            // Installers believe they are administrators and do not ask for elevation,
            // while the real administrator rights are removed.
            setting("FakeAdminRights", "y"),
            setting("DropAdminRights", "y"),
            setting("BlockNetworkFiles", "y"),
            setting("AutoRecover", "n"),
            setting("AutoDelete", "n"),
            setting("NeverDelete", "n"),
            setting("NotifyInternetAccessDenied", "y"),
            setting("NotifyStartRunAccessDenied", "y"),
            // Trace the denied accesses to IPC objects and the RPC bindings, read by the
            // collector to name the Windows service a frozen game waits for.
            setting("IpcTrace", "D"),
        ];
        settings.extend(TEMPLATES.iter().map(|name| setting("Template", *name)));
        // Applied by the network filter, when it is on.
        settings.push(setting("AllowNetworkAccess", "n"));
        match self.network {
            NetworkMode::Strict => {
                settings.push(setting("ClosedFilePath", "InternetAccessDevices"));
            }
            // The service that resolves the names runs outside of the box: a program could
            // send data in the names it looks for.
            NetworkMode::Filter => {
                settings.push(setting("ClosedIpcPath", r"\RPC Control\DNSResolver"));
            }
        }
        if let Some(limit) = self.copy_limit_kb {
            settings.push(setting("CopyLimitKb", limit.to_string()));
            // The refusal is a message read by the collector, not a question to the user.
            settings.push(setting("PromptForFileMigration", "n"));
        }
        for path in &self.read_only {
            settings.push(setting("ReadFilePath", windows_path(path)));
        }
        settings
    }

    /// Folder holding the content of a box.
    pub fn box_folder(&self, box_name: &str) -> PathBuf {
        self.root.join(box_name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_names() {
        assert_eq!(box_name(42), "GD_Test_42");
        assert!(is_gamedweller_box("GD_Test_42"));
        assert!(!is_gamedweller_box("DefaultBox"));
        assert!(!is_valid_box_name("GD Test"));
        assert!(!is_valid_box_name(""));
        assert!(!is_valid_box_name(&"a".repeat(33)));
    }

    #[test]
    fn settings_of_a_test_box() {
        let config = BoxConfig {
            root: PathBuf::from("C:/Users/me/AppData/Roaming/gamedweller/sandbox/"),
            read_only: vec![PathBuf::from(r"D:\Downloads\Game-GROUP")],
            network: NetworkMode::Strict,
            copy_limit_kb: None,
        };
        let settings = config.settings();
        let get = |name: &str| -> Vec<&str> {
            settings
                .iter()
                .filter(|s| s.name == name)
                .map(|s| s.value.as_str())
                .collect()
        };
        assert_eq!(settings[0].name, "Enabled");
        assert_eq!(
            get("FileRootPath"),
            vec![r"C:\Users\me\AppData\Roaming\gamedweller\sandbox\%SANDBOX%"]
        );
        assert_eq!(get("FakeAdminRights"), vec!["y"]);
        assert_eq!(get("DropAdminRights"), vec!["y"]);
        assert_eq!(get("ClosedFilePath"), vec!["InternetAccessDevices"]);
        assert_eq!(get("AllowNetworkAccess"), vec!["n"]);
        assert_eq!(get("ReadFilePath"), vec![r"D:\Downloads\Game-GROUP"]);
        assert_eq!(get("ConfigLevel"), vec!["10"]);
        assert_eq!(get("Template"), vec!["OpenBluetooth", "qWave"]);
        assert_eq!(get("IpcTrace"), vec!["D"]);

        // Only the test of an update changes files of the real machine.
        assert!(get("CopyLimitKb").is_empty());

        let filtered = BoxConfig {
            network: NetworkMode::Filter,
            copy_limit_kb: Some(5_000_000),
            ..config
        };
        let settings = filtered.settings();
        assert!(settings.iter().all(|s| s.name != "ClosedFilePath"));
        assert!(settings.contains(&setting("AllowNetworkAccess", "n")));
        assert!(settings.contains(&setting("ClosedIpcPath", r"\RPC Control\DNSResolver")));
        assert!(settings.contains(&setting("CopyLimitKb", "5000000")));
        assert!(settings.contains(&setting("PromptForFileMigration", "n")));
    }
}
