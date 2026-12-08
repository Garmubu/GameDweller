//! Registry of a box: the `RegHive` file is loaded offline, read-only
//! (`RegLoadAppKey`), and compared with the registry of the machine so that only keys and
//! values created or changed in the box are reported.

use std::path::Path;

use serde::Serialize;

/// A key or a value written in the box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistryEntry {
    /// `HKLM\SOFTWARE\…` or `HKCU\Software\…`.
    pub key: String,
    /// Value name (`None` for the key itself, empty for the default value).
    pub value: Option<String>,
    pub data: String,
    /// The key or value does not exist on the machine, or has another data.
    pub changed: bool,
    /// The key or value does not exist on the machine.
    pub created: bool,
}

/// Most keys read from a box hive.
pub const MAX_KEYS: usize = 50_000;
/// Most values read from a box hive.
pub const MAX_VALUES: usize = 100_000;

/// Real key of a key of the box hive (`machine\SOFTWARE\X` gives `HKLM\SOFTWARE\X`).
pub fn normalize_key(relative: &str) -> Option<String> {
    let parts: Vec<&str> = relative
        .split('\\')
        .filter(|part| !part.is_empty())
        .collect();
    let join = |root: &str, rest: &[&str]| {
        if rest.is_empty() {
            root.to_owned()
        } else {
            format!("{root}\\{}", rest.join("\\"))
        }
    };
    match parts.as_slice() {
        [area, rest @ ..] if area.eq_ignore_ascii_case("machine") => Some(join("HKLM", rest)),
        [area, scope, rest @ ..] if area.eq_ignore_ascii_case("user") => {
            if scope.eq_ignore_ascii_case("current") {
                Some(join("HKCU", rest))
            } else if scope.eq_ignore_ascii_case("current_classes") {
                Some(join("HKCU\\Software\\Classes", rest))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Readable form of registry data.
pub fn format_data(kind: u32, data: &[u8]) -> String {
    let utf16 = |bytes: &[u8]| -> String {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    };
    match kind {
        // REG_SZ, REG_EXPAND_SZ
        1 | 2 => utf16(data).trim_end_matches('\0').to_owned(),
        // REG_MULTI_SZ
        7 => utf16(data)
            .split('\0')
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" | "),
        // REG_DWORD
        4 if data.len() >= 4 => {
            u32::from_le_bytes([data[0], data[1], data[2], data[3]]).to_string()
        }
        // REG_QWORD
        11 if data.len() >= 8 => {
            let mut bytes = [0u8; 8];
            bytes.copy_from_slice(&data[..8]);
            u64::from_le_bytes(bytes).to_string()
        }
        _ => data
            .iter()
            .take(64)
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    }
}

#[cfg(windows)]
mod imp {
    use gd_common::win::wide;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, REG_PROCESS_APPKEY,
        REG_VALUE_TYPE, RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegLoadAppKeyW, RegOpenKeyExW,
        RegQueryValueExW,
    };
    use windows::core::{PCWSTR, PWSTR};

    use super::*;

    struct Key(HKEY);

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: the key was opened by this module and is closed once.
            let _ = unsafe { RegCloseKey(self.0) };
        }
    }

    fn open(parent: HKEY, subkey: &str) -> Option<Key> {
        let name = wide(subkey);
        let mut key = HKEY::default();
        // SAFETY: valid parent key, null-terminated name and output pointer.
        let status = unsafe {
            RegOpenKeyExW(
                parent,
                PCWSTR(name.as_ptr()),
                None,
                KEY_READ | KEY_WOW64_64KEY,
                &raw mut key,
            )
        };
        (status == ERROR_SUCCESS).then_some(Key(key))
    }

    /// Key of the machine for a normalized key (`HKLM\…`).
    fn host_key(normalized: &str) -> Option<Key> {
        let (root, rest) = normalized.split_once('\\').unwrap_or((normalized, ""));
        let root = match root {
            "HKLM" => HKEY_LOCAL_MACHINE,
            "HKCU" => HKEY_CURRENT_USER,
            _ => return None,
        };
        open(root, rest)
    }

    fn host_value(key: &Key, name: &str) -> Option<(u32, Vec<u8>)> {
        let name = wide(name);
        let mut kind = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        // SAFETY: first call asks for the size.
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&raw mut kind),
                None,
                Some(&raw mut size),
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        // SAFETY: the buffer has the size returned above.
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&raw mut kind),
                Some(data.as_mut_ptr()),
                Some(&raw mut size),
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        data.truncate(size as usize);
        Some((kind.0, data))
    }

    fn subkeys(key: &Key) -> Vec<String> {
        let mut names = Vec::new();
        let mut buffer = vec![0u16; 256];
        for index in 0.. {
            let mut length = buffer.len() as u32;
            // SAFETY: the buffer length is given in characters.
            let status = unsafe {
                RegEnumKeyExW(
                    key.0,
                    index,
                    Some(PWSTR(buffer.as_mut_ptr())),
                    &raw mut length,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if status != ERROR_SUCCESS {
                break;
            }
            names.push(String::from_utf16_lossy(&buffer[..length as usize]));
        }
        names
    }

    fn values(key: &Key) -> Vec<(String, u32, Vec<u8>)> {
        let mut values = Vec::new();
        let mut name = vec![0u16; 16_384];
        let mut data = vec![0u8; 65_536];
        for index in 0.. {
            let mut name_length = name.len() as u32;
            let mut data_length = data.len() as u32;
            let mut kind = 0u32;
            // SAFETY: buffer lengths are given in characters and bytes.
            let status = unsafe {
                RegEnumValueW(
                    key.0,
                    index,
                    Some(PWSTR(name.as_mut_ptr())),
                    &raw mut name_length,
                    None,
                    Some(&raw mut kind),
                    Some(data.as_mut_ptr()),
                    Some(&raw mut data_length),
                )
            };
            if status != ERROR_SUCCESS {
                // ERROR_NO_MORE_ITEMS, or a value larger than the buffer (skipped).
                if status.0 == 234 {
                    continue;
                }
                break;
            }
            values.push((
                String::from_utf16_lossy(&name[..name_length as usize]),
                kind,
                data[..(data_length as usize).min(data.len())].to_vec(),
            ));
        }
        values
    }

    /// Reads the keys and values of a box hive file.
    pub fn read_box_registry(hive: &Path) -> Result<Vec<RegistryEntry>, String> {
        let path = wide(hive);
        let mut root = HKEY::default();
        // SAFETY: valid null-terminated path and output pointer; the hive is private
        // to this process and unloaded when the key is closed.
        let status = unsafe {
            RegLoadAppKeyW(
                PCWSTR(path.as_ptr()),
                &raw mut root,
                KEY_READ.0,
                REG_PROCESS_APPKEY,
                None,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(format!("RegLoadAppKey failed ({})", status.0));
        }
        let root = Key(root);
        let mut entries = Vec::new();
        let mut key_count = 0usize;
        let mut value_count = 0usize;
        // (relative path, key)
        let mut stack: Vec<(String, Key)> = subkeys(&root)
            .into_iter()
            .filter_map(|name| open(root.0, &name).map(|key| (name, key)))
            .collect();
        while let Some((relative, key)) = stack.pop() {
            key_count += 1;
            if key_count > MAX_KEYS {
                break;
            }
            if let Some(normalized) = normalize_key(&relative) {
                let host = host_key(&normalized);
                entries.push(RegistryEntry {
                    key: normalized.clone(),
                    value: None,
                    data: String::new(),
                    changed: host.is_none(),
                    created: host.is_none(),
                });
                for (name, kind, data) in values(&key) {
                    value_count += 1;
                    if value_count > MAX_VALUES {
                        break;
                    }
                    let on_host = host.as_ref().and_then(|host| host_value(host, &name));
                    let changed = match &on_host {
                        Some((host_kind, host_data)) => *host_kind != kind || *host_data != data,
                        None => true,
                    };
                    entries.push(RegistryEntry {
                        key: normalized.clone(),
                        value: Some(name),
                        data: format_data(kind, &data),
                        changed,
                        created: on_host.is_none(),
                    });
                }
            }
            for name in subkeys(&key) {
                if let Some(child) = open(key.0, &name) {
                    stack.push((format!("{relative}\\{name}"), child));
                }
            }
        }
        Ok(entries)
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn read_box_registry(_hive: &Path) -> Result<Vec<RegistryEntry>, String> {
        Err("the box registry can only be read on Windows".to_owned())
    }
}

pub use imp::read_box_registry;

/// Copies the hive (and its logs) next to `destination` before loading it, so that the
/// file used by Sandboxie is never locked by the analysis.
pub fn read_box_registry_copy(
    box_folder: &Path,
    work: &Path,
) -> Result<Vec<RegistryEntry>, String> {
    let hive = box_folder.join("RegHive");
    if !hive.is_file() {
        return Ok(Vec::new());
    }
    std::fs::create_dir_all(work).map_err(|error| error.to_string())?;
    let copy = work.join("RegHive");
    std::fs::copy(&hive, &copy).map_err(|error| format!("cannot copy the box hive: {error}"))?;
    for log in ["RegHive.LOG1", "RegHive.LOG2"] {
        let source = box_folder.join(log);
        if source.is_file() {
            let _ = std::fs::copy(&source, work.join(log));
        }
    }
    let result = read_box_registry(&copy);
    for name in ["RegHive", "RegHive.LOG1", "RegHive.LOG2"] {
        let _ = std::fs::remove_file(work.join(name));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_box_keys() {
        assert_eq!(
            normalize_key(r"machine\SOFTWARE\Microsoft\Windows\CurrentVersion\Run").as_deref(),
            Some(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run")
        );
        assert_eq!(
            normalize_key(r"user\current\Software\Game").as_deref(),
            Some(r"HKCU\Software\Game")
        );
        assert_eq!(
            normalize_key(r"user\current_classes\.game").as_deref(),
            Some(r"HKCU\Software\Classes\.game")
        );
        assert_eq!(normalize_key("machine").as_deref(), Some("HKLM"));
        assert_eq!(normalize_key(r"user\other\x"), None);
        assert_eq!(normalize_key("unknown"), None);
    }

    #[test]
    fn formats_values() {
        let text: Vec<u8> = "C:\\x.exe\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(format_data(1, &text), "C:\\x.exe");
        let multi: Vec<u8> = "a\0b\0\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(format_data(7, &multi), "a | b");
        assert_eq!(format_data(4, &0u32.to_le_bytes()), "0");
        assert_eq!(format_data(11, &5u64.to_le_bytes()), "5");
        assert_eq!(format_data(3, &[0xde, 0xad]), "dead");
    }
}
