//! Versions of games and their comparison.
//!
//! The versions of the releases are written freely. Two of them are compared only when they
//! are of the same nature (dotted numbers, builds, dates): otherwise nothing is concluded,
//! so that a release is never announced as newer by mistake.

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

/// Fewest digits of a lone number read as a build (`v11833`).
const BUILD_DIGITS: usize = 5;

/// Words that may follow the numbers of a version, all of them later than the bare version.
const LATER_SUFFIXES: [&str; 6] = ["hotfix", "hf", "fix", "patch", "rev", "r"];

/// Version and build of a game, as given by a release or by the user.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GameVersion {
    pub version: Option<String>,
    pub build: Option<String>,
}

/// How a version stands compared with the installed one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    Older,
    Same,
    Newer,
    /// Different natures, or a version that is not known.
    Unknown,
}

/// A version text read for its comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Value {
    Dotted {
        /// Numbers as they are written (`05` is not `5`).
        parts: Vec<String>,
        suffix: String,
        /// The first number is a year (`2024.1`).
        yearly: bool,
    },
    Build(u64),
    /// `20231205`.
    Date(u32),
}

fn is_year(text: &str) -> bool {
    text.len() == 4 && (text.starts_with("19") || text.starts_with("20"))
}

/// `20231205`, from its three parts.
fn date(year: &str, month: &str, day: &str) -> Option<u32> {
    let (month_number, day_number) = (month.parse::<u32>().ok()?, day.parse::<u32>().ok()?);
    if !is_year(year) || !(1..=12).contains(&month_number) || !(1..=31).contains(&day_number) {
        return None;
    }
    Some(year.parse::<u32>().ok()? * 10_000 + month_number * 100 + day_number)
}

fn read(text: &str) -> Option<Value> {
    let text = text.trim().to_ascii_lowercase();
    let end = text
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(text.len());
    let (numbers, suffix) = text.split_at(end);
    let numbers = numbers.trim_end_matches('.');
    let parts: Vec<String> = numbers.split('.').map(str::to_owned).collect();
    if parts.iter().any(String::is_empty) {
        return None;
    }
    let suffix = suffix.trim_start_matches(['-', '_', ' ']);
    if !is_later_suffix(suffix) {
        return None;
    }
    if suffix.is_empty() {
        match parts.as_slice() {
            [number] if number.len() == 8 => {
                if let Some(date) = date(&number[..4], &number[4..6], &number[6..]) {
                    return Some(Value::Date(date));
                }
            }
            [year, month, day] => {
                if let Some(date) = date(year, month, day) {
                    return Some(Value::Date(date));
                }
            }
            _ => {}
        }
    }
    if let [number] = parts.as_slice()
        && number.len() >= BUILD_DIGITS
    {
        return suffix
            .is_empty()
            .then(|| number.parse().ok())
            .flatten()
            .map(Value::Build);
    }
    Some(Value::Dotted {
        yearly: is_year(&parts[0]),
        parts,
        suffix: suffix.to_owned(),
    })
}

/// Nothing, one letter (`1.2b`), or a word such as `hotfix2`. A beta or a release candidate
/// comes before the version it is named after: it is not compared.
fn is_later_suffix(suffix: &str) -> bool {
    let word = suffix.trim_end_matches(|c: char| c.is_ascii_digit());
    suffix.is_empty()
        || (suffix.len() == 1 && suffix.chars().all(|c| c.is_ascii_lowercase()))
        || LATER_SUFFIXES.contains(&word)
}

/// Compares two numbers of a dotted version: `10` comes after `9`, but `05` before `1`
/// (`1.05`, `1.1`: the decimals of a number).
fn compare_numbers(a: &str, b: &str) -> Ordering {
    if [a, b].iter().any(|n| n.len() > 1 && n.starts_with('0')) {
        let width = a.len().max(b.len());
        return format!("{a:0<width$}").cmp(&format!("{b:0<width$}"));
    }
    // numbers without leading zeros: the longest one is the greatest
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

impl Value {
    fn compare(&self, other: &Value) -> Option<Ordering> {
        match (self, other) {
            (Value::Build(a), Value::Build(b)) => Some(a.cmp(b)),
            (Value::Date(a), Value::Date(b)) => Some(a.cmp(b)),
            (
                Value::Dotted {
                    parts: a,
                    suffix: suffix_a,
                    yearly: yearly_a,
                },
                Value::Dotted {
                    parts: b,
                    suffix: suffix_b,
                    yearly: yearly_b,
                },
            ) if yearly_a == yearly_b => {
                // The fourth number is often a build that the other name leaves out.
                let length = if (a.len() > 3) == (b.len() > 3) {
                    a.len().max(b.len())
                } else {
                    3
                };
                let number = |parts: &[String], index: usize| {
                    parts.get(index).cloned().unwrap_or_else(|| "0".to_owned())
                };
                let numbers = (0..length)
                    .map(|index| compare_numbers(&number(a, index), &number(b, index)))
                    .find(|order| order.is_ne());
                Some(numbers.unwrap_or_else(|| suffix_a.cmp(suffix_b)))
            }
            _ => None,
        }
    }
}

impl GameVersion {
    pub fn new(version: Option<String>, build: Option<String>) -> Self {
        Self { version, build }
    }

    /// Version written by the user: `1.2.3`, `v1.2.3`, `Build 12345` or `20231205`. `None`
    /// when it could not be compared with anything.
    pub fn from_input(text: &str) -> Option<Self> {
        let text = text.trim();
        let lower = text.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("build") {
            let number = rest.trim_start_matches([' ', '.', ':', '#']);
            let valid = !number.is_empty() && number.chars().all(|c| c.is_ascii_digit());
            return valid.then(|| Self::new(None, Some(number.to_owned())));
        }
        let version = lower
            .strip_prefix("version")
            .or_else(|| lower.strip_prefix('v'))
            .unwrap_or(&lower)
            .trim();
        read(version).map(|_| Self::new(Some(version.to_owned()), None))
    }

    pub fn is_known(&self) -> bool {
        self.version.is_some() || self.build.is_some()
    }

    /// Whether another version could be compared with this one.
    pub fn is_comparable(&self) -> bool {
        self.build_number().is_some() || self.version.as_deref().is_some_and(|v| read(v).is_some())
    }

    fn build_number(&self) -> Option<Value> {
        self.build.as_deref()?.parse().ok().map(Value::Build)
    }

    /// The values that can be compared, the most reliable first.
    fn values(&self) -> impl Iterator<Item = Value> {
        self.version
            .as_deref()
            .and_then(read)
            .into_iter()
            .chain(self.build_number())
    }

    /// Order of two versions, when they hold a value of the same nature. At equal version,
    /// the builds decide.
    pub fn order(&self, other: &GameVersion) -> Option<Ordering> {
        let mut same = None;
        for mine in self.values() {
            for theirs in other.values() {
                match mine.compare(&theirs) {
                    Some(Ordering::Equal) => same = Some(Ordering::Equal),
                    Some(order) => return Some(order),
                    None => {}
                }
            }
        }
        same
    }

    /// How `other` stands compared with this version, the installed one.
    pub fn relation(&self, other: &GameVersion) -> Relation {
        match self.order(other) {
            Some(Ordering::Less) => Relation::Newer,
            Some(Ordering::Equal) => Relation::Same,
            Some(Ordering::Greater) => Relation::Older,
            None => Relation::Unknown,
        }
    }

    /// `1.2.3`, or `Build 12345`.
    pub fn label(&self) -> Option<String> {
        self.version
            .clone()
            .or_else(|| self.build.as_ref().map(|build| format!("Build {build}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> GameVersion {
        GameVersion::new(Some(text.to_owned()), None)
    }

    fn build(text: &str) -> GameVersion {
        GameVersion::new(None, Some(text.to_owned()))
    }

    #[test]
    fn versions_of_the_same_nature_are_ordered() {
        use Relation::{Newer, Older, Same};
        for (installed, other, expected) in [
            ("1.9", "1.10", Newer),
            ("1.10", "1.9", Older),
            ("1.10.1", "1.9", Older),
            ("1.2", "1.2b", Newer),
            ("1.2b", "1.2", Older),
            ("1.2b", "1.2c", Newer),
            ("1.2", "1.2-hotfix1", Newer),
            ("1.2", "1.2.0", Same),
            ("2", "2.1", Newer),
            ("1.5.78", "1.5.78.11833", Same),
            ("1.5.78.11833", "1.5.78", Same),
            ("1.5.78.11833", "1.5.79", Newer),
            ("4.1.1.3735775", "4.1.1.3767641", Newer),
            ("20231205", "20240110", Newer),
            ("2023.12.05", "20240110", Newer),
            ("1.05", "1.1", Newer),
            ("1.1", "1.05", Older),
            ("1.05", "1.06", Newer),
            ("1.09", "1.10", Newer),
            ("4.04", "4.4", Newer),
            ("v11833", "11900", Relation::Unknown),
            ("11833", "11900", Newer),
        ] {
            assert_eq!(
                version(installed).relation(&version(other)),
                expected,
                "{installed} then {other}"
            );
        }
    }

    #[test]
    fn different_natures_are_never_newer() {
        for (installed, other) in [
            (version("1.2"), build("17890045")),
            (version("1.2"), version("20231205")),
            (version("1.2"), version("2024.1")),
            (build("12345"), version("1.2")),
            (version("1.2"), version("1.3beta")),
            (version("1.2"), version("final")),
            (version("1.2"), GameVersion::default()),
            (GameVersion::default(), version("1.2")),
        ] {
            assert_eq!(
                installed.relation(&other),
                Relation::Unknown,
                "{installed:?} then {other:?}"
            );
        }
    }

    #[test]
    fn builds_decide_when_the_versions_do_not() {
        let installed = GameVersion::new(Some("1.2".into()), Some("100".into()));
        let same = GameVersion::new(Some("1.2".into()), Some("120".into()));
        assert_eq!(installed.relation(&same), Relation::Newer);
        assert_eq!(installed.relation(&build("90")), Relation::Older);
        let older = GameVersion::new(Some("1.1".into()), Some("120".into()));
        assert_eq!(installed.relation(&older), Relation::Older);
    }

    #[test]
    fn versions_written_by_the_user() {
        assert_eq!(GameVersion::from_input(" v1.2.3 "), Some(version("1.2.3")));
        assert_eq!(
            GameVersion::from_input("Version 1.2b"),
            Some(version("1.2b"))
        );
        assert_eq!(
            GameVersion::from_input("Build 17890045"),
            Some(build("17890045"))
        );
        assert_eq!(
            GameVersion::from_input("20231205"),
            Some(version("20231205"))
        );
        for refused in ["", "latest", "build", "build x", "1..2", "1.2 (64bit)"] {
            assert_eq!(GameVersion::from_input(refused), None, "{refused}");
        }
    }

    #[test]
    fn labels_and_known_versions() {
        assert_eq!(version("1.2").label().as_deref(), Some("1.2"));
        assert_eq!(build("12").label().as_deref(), Some("Build 12"));
        assert_eq!(GameVersion::default().label(), None);
        assert!(!GameVersion::default().is_known());
        assert!(version("final").is_known());
        assert!(!version("final").is_comparable());
        assert!(build("12").is_comparable());
    }
}
