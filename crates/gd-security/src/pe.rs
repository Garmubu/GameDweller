//! Portable Executable analysis: packers and abnormal entropy.

use goblin::pe::PE;
use serde::Serialize;

/// Section names left by common packers and protectors.
const PACKER_SECTIONS: &[(&str, &str)] = &[
    ("upx0", "UPX"),
    ("upx1", "UPX"),
    ("upx2", "UPX"),
    (".aspack", "ASPack"),
    (".adata", "ASPack"),
    (".mpress1", "MPRESS"),
    (".mpress2", "MPRESS"),
    (".themida", "Themida"),
    (".winlice", "WinLicense"),
    (".vmp0", "VMProtect"),
    (".vmp1", "VMProtect"),
    (".vmp2", "VMProtect"),
    (".enigma1", "Enigma"),
    (".enigma2", "Enigma"),
    ("pec2", "PECompact"),
    ("pec1", "PECompact"),
    (".petite", "Petite"),
    (".nsp0", "NsPack"),
    (".nsp1", "NsPack"),
    (".packed", "Packer"),
    (".rlpack", "RLPack"),
    ("mew", "MEW"),
    (".perplex", "Perplex"),
    (".yp", "Y0da"),
];

/// `IMAGE_SCN_MEM_EXECUTE`.
const SECTION_EXECUTE: u32 = 0x2000_0000;
/// Entropy above which executable code is almost certainly packed or encrypted.
pub const HIGH_ENTROPY: f64 = 7.2;

/// Result of the PE analysis of a file.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeInfo {
    pub is_64_bit: bool,
    pub is_dll: bool,
    /// Packers or protectors recognized from the section names.
    pub packers: Vec<String>,
    /// Executable sections whose entropy is abnormally high.
    pub high_entropy_sections: Vec<String>,
    /// The file has an Authenticode certificate table.
    pub has_certificate: bool,
    pub section_count: usize,
}

/// Shannon entropy of a buffer, in bits per byte (0 to 8).
pub fn entropy(data: &[u8]) -> f64 {
    if data.is_empty() {
        return 0.0;
    }
    let mut counts = [0u64; 256];
    for byte in data {
        counts[usize::from(*byte)] += 1;
    }
    let total = data.len() as f64;
    counts
        .iter()
        .filter(|count| **count > 0)
        .map(|count| {
            let p = *count as f64 / total;
            -p * p.log2()
        })
        .sum()
}

/// Whether the buffer starts with the `MZ` signature of Windows executables.
pub fn is_pe_signature(header: &[u8]) -> bool {
    header.starts_with(b"MZ")
}

/// Analyses a whole PE file held in memory.
pub fn analyze_pe(bytes: &[u8]) -> Result<PeInfo, String> {
    let pe = PE::parse(bytes).map_err(|e| e.to_string())?;
    let mut info = PeInfo {
        is_64_bit: pe.is_64,
        is_dll: pe.is_lib,
        has_certificate: !pe.certificates.is_empty(),
        section_count: pe.sections.len(),
        ..PeInfo::default()
    };
    for section in &pe.sections {
        let name = section.name().unwrap_or("").to_owned();
        let lower = name.to_ascii_lowercase();
        if let Some((_, packer)) = PACKER_SECTIONS
            .iter()
            .find(|(section, _)| *section == lower)
            && !info.packers.iter().any(|known| known == packer)
        {
            info.packers.push((*packer).to_owned());
        }
        if section.characteristics & SECTION_EXECUTE != 0 {
            let start = section.pointer_to_raw_data as usize;
            let end = start.saturating_add(section.size_of_raw_data as usize);
            if let Some(data) = bytes.get(start..end.min(bytes.len()))
                && data.len() >= 4096
                && entropy(data) > HIGH_ENTROPY
            {
                info.high_entropy_sections.push(name);
            }
        }
    }
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entropy_bounds() {
        assert_eq!(entropy(&[]), 0.0);
        assert_eq!(entropy(&[7; 1000]), 0.0);
        let uniform: Vec<u8> = (0..=255u8).cycle().take(256 * 64).collect();
        assert!((entropy(&uniform) - 8.0).abs() < 1e-9);
        let two_values: Vec<u8> = [0u8, 1].iter().copied().cycle().take(1000).collect();
        assert!((entropy(&two_values) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn signatures() {
        assert!(is_pe_signature(b"MZ\x90\x00"));
        assert!(!is_pe_signature(b"%PDF-1.7"));
    }

    #[test]
    fn rejects_non_pe_data() {
        assert!(analyze_pe(b"not a pe file at all").is_err());
        assert!(analyze_pe(b"MZ").is_err());
    }
}
