//! Headers of a program file: whether Windows can run it, and the libraries it needs. Only the
//! headers and the import table are read, whatever the size of the file.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// Position, in a program, of the address of its Windows header.
const WINDOWS_HEADER: u64 = 0x3C;
/// `IMAGE_FILE_MACHINE_AMD64`.
const MACHINE_X64: u16 = 0x8664;
/// Magic number of the optional header of a 64-bit program.
const OPTIONAL_64: u16 = 0x20B;
/// Size of the file header, between the signature and the optional header.
const FILE_HEADER: usize = 20;
/// Size of a section header and of an entry of the import table.
const SECTION_HEADER: usize = 40;
const IMPORT_ENTRY: usize = 20;
/// Libraries read at most.
const MAX_LIBRARIES: usize = 500;
/// Longest name of a library.
const MAX_NAME: usize = 260;

/// What the headers of a Windows program say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Program {
    pub is_x64: bool,
    /// Version of the linker: `(14, 38)` for Visual C++ 2022 17.8.
    pub linker: (u8, u8),
    /// Libraries loaded with the program, in lower case. It does not start without them.
    pub libraries: Vec<String>,
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    bytes.try_into().ok().map(u16::from_le_bytes)
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    bytes.try_into().ok().map(u32::from_le_bytes)
}

/// Reads up to `size` bytes at a position; fewer at the end of the file.
fn read_at(file: &mut File, position: u64, size: usize) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(position))?;
    let mut data = Vec::new();
    file.take(size as u64).read_to_end(&mut data)?;
    Ok(data)
}

/// Position of the Windows header of a program (`MZ`): `None` for a program that only runs on
/// DOS, which has no Windows part or one of 16 bits.
fn windows_header(file: &mut File) -> io::Result<Option<u64>> {
    let start = read_at(file, 0, WINDOWS_HEADER as usize + 4)?;
    if !start.starts_with(b"MZ") {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let Some(position) = u32_at(&start, WINDOWS_HEADER as usize).map(u64::from) else {
        return Err(io::ErrorKind::UnexpectedEof.into());
    };
    let signature = read_at(file, position, 4)?;
    Ok((signature == b"PE\0\0").then_some(position))
}

/// Whether a program only runs on DOS: Windows cannot start it.
pub fn is_dos_program(path: &Path) -> bool {
    File::open(path)
        .and_then(|mut file| windows_header(&mut file))
        .is_ok_and(|header| header.is_none())
}

/// Reads the headers of a Windows program or library.
pub fn read(path: &Path) -> io::Result<Program> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidData);
    let mut file = File::open(path)?;
    let header = windows_header(&mut file)?.ok_or_else(invalid)?;
    let data = read_at(&mut file, header + 4, FILE_HEADER)?;
    let machine = u16_at(&data, 0).ok_or_else(invalid)?;
    let section_count = usize::from(u16_at(&data, 2).ok_or_else(invalid)?);
    let optional_size = usize::from(u16_at(&data, 16).ok_or_else(invalid)?);
    let size = optional_size + section_count * SECTION_HEADER;
    let data = read_at(&mut file, header + 4 + FILE_HEADER as u64, size)?;
    if data.len() < size {
        return Err(invalid());
    }
    let mut program = Program {
        is_x64: machine == MACHINE_X64,
        linker: match data.get(2..4) {
            Some(&[major, minor]) => (major, minor),
            _ => return Err(invalid()),
        },
        libraries: Vec::new(),
    };
    // The data directories follow the fixed fields, larger in a 64-bit program; the second one
    // is the import table.
    let directories = if u16_at(&data, 0) == Some(OPTIONAL_64) {
        112
    } else {
        96
    };
    let Some(imports) =
        u32_at(&data[..optional_size], directories + 8).filter(|address| *address != 0)
    else {
        return Ok(program);
    };
    // Address in memory, size and position in the file of each section.
    let sections: Vec<(u32, u32, u32)> = data[optional_size..]
        .chunks_exact(SECTION_HEADER)
        .filter_map(|section| {
            let size = u32_at(section, 8)?.max(u32_at(section, 16)?);
            Some((u32_at(section, 12)?, size, u32_at(section, 20)?))
        })
        .collect();
    let position = |address: u32| {
        sections.iter().find_map(|(start, size, offset)| {
            let inside = address.checked_sub(*start)?;
            (inside < *size).then(|| u64::from(*offset) + u64::from(inside))
        })
    };
    let table = position(imports).ok_or_else(invalid)?;
    for entry in read_at(&mut file, table, MAX_LIBRARIES * IMPORT_ENTRY)?.chunks_exact(IMPORT_ENTRY)
    {
        let Some(name) = u32_at(entry, 12).filter(|name| *name != 0) else {
            break;
        };
        let name = read_at(&mut file, position(name).ok_or_else(invalid)?, MAX_NAME)?;
        let end = name.iter().position(|byte| *byte == 0);
        let name = String::from_utf8_lossy(&name[..end.ok_or_else(invalid)?]);
        program.libraries.push(name.to_ascii_lowercase());
    }
    Ok(program)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{program, tree};

    #[test]
    fn the_libraries_are_read() {
        let dir = tree("program", &[]);
        for is_x64 in [true, false] {
            let path = dir.join("game.exe");
            let file = program(is_x64, (14, 38), &["KERNEL32.dll", "MSVCP140.dll"]);
            std::fs::write(&path, file).unwrap();
            let read = read(&path).unwrap();
            assert_eq!(read.is_x64, is_x64);
            assert_eq!(read.linker, (14, 38));
            assert_eq!(read.libraries, ["kernel32.dll", "msvcp140.dll"]);
            assert!(!is_dos_program(&path));
        }
    }

    #[test]
    fn a_program_without_library_is_read() {
        let dir = tree("program-alone", &[]);
        let path = dir.join("game.exe");
        std::fs::write(&path, program(true, (2, 40), &[])).unwrap();
        assert_eq!(read(&path).unwrap().libraries, Vec::<String>::new());
    }

    #[test]
    fn damaged_files_are_errors() {
        let dir = tree("program-damaged", &[]);
        let path = dir.join("game.exe");
        let whole = program(true, (14, 38), &["kernel32.dll"]);
        for length in [0, 1, 0x3D, 0x42, 0x50, 0x60, whole.len() - 5] {
            std::fs::write(&path, &whole[..length]).unwrap();
            assert!(read(&path).is_err(), "{length}");
        }
        std::fs::write(&path, b"not a program").unwrap();
        assert!(read(&path).is_err());
        assert!(!is_dos_program(&path));
    }
}
