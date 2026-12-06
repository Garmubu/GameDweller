//! Language of Windows, used for the first launch.

use gd_core::settings::Language;

/// The interface language of Windows, when it is one of the five languages of GameDweller.
#[cfg(windows)]
pub fn system_language() -> Option<Language> {
    // SAFETY: GetUserDefaultUILanguage has no parameters and only returns a language id.
    let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    language_of(id)
}

#[cfg(not(windows))]
pub fn system_language() -> Option<Language> {
    std::env::var("LANG")
        .ok()
        .and_then(|value| Language::from_code(&value))
}

/// Language of a Windows language id (its primary language, the low 10 bits).
#[cfg_attr(not(windows), allow(dead_code))]
fn language_of(id: u16) -> Option<Language> {
    match id & 0x3ff {
        0x09 => Some(Language::En),
        0x0c => Some(Language::Fr),
        0x0a => Some(Language::Es),
        0x10 => Some(Language::It),
        0x07 => Some(Language::De),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_language_ids() {
        assert_eq!(language_of(0x040c), Some(Language::Fr)); // fr-FR
        assert_eq!(language_of(0x080c), Some(Language::Fr)); // fr-BE
        assert_eq!(language_of(0x0409), Some(Language::En));
        assert_eq!(language_of(0x0c0a), Some(Language::Es));
        assert_eq!(language_of(0x0410), Some(Language::It));
        assert_eq!(language_of(0x0407), Some(Language::De));
        assert_eq!(language_of(0x0411), None); // ja-JP
    }
}
