//! Folders of games for the tests.

use std::fs;
use std::path::PathBuf;

/// A temporary folder with files of a given size.
pub fn tree(name: &str, files: &[(&str, usize)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gd-tree-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    for (relative, size) in files {
        let path = dir.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![0u8; *size]).unwrap();
    }
    dir
}

/// Start of a program: `MZ`, then the position of the second header.
fn program_bytes(signature: &[u8]) -> Vec<u8> {
    let mut data = vec![0u8; 0x80];
    data[..2].copy_from_slice(b"MZ");
    data[0x3C] = 0x80;
    data.extend_from_slice(signature);
    data.resize(1024, 0);
    data
}

pub fn windows_program_bytes() -> Vec<u8> {
    program_bytes(b"PE\0\0")
}

/// A DOS program with its memory extender (`LE`), like many games.
pub fn dos_program_bytes() -> Vec<u8> {
    program_bytes(b"LE\0\0")
}

/// A program that loads the given libraries, as read by [`crate::program::read`]: the headers,
/// one section, and the names of the libraries at its end.
pub fn program(is_x64: bool, linker: (u8, u8), libraries: &[&str]) -> Vec<u8> {
    const SECTION: u32 = 0x1000;
    const RAW: usize = 0x400;
    let mut names = Vec::new();
    let mut table = Vec::new();
    let names_at = SECTION + (libraries.len() as u32 + 1) * 20;
    for library in libraries {
        let mut entry = [0u8; 20];
        entry[12..16].copy_from_slice(&(names_at + names.len() as u32).to_le_bytes());
        table.extend_from_slice(&entry);
        names.extend_from_slice(library.as_bytes());
        names.push(0);
    }
    table.extend_from_slice(&[0u8; 20]);
    table.extend_from_slice(&names);

    let directories = if is_x64 { 112 } else { 96 };
    let mut optional = vec![0u8; directories + 128];
    optional[..2].copy_from_slice(&if is_x64 { 0x20Bu16 } else { 0x10B }.to_le_bytes());
    optional[2] = linker.0;
    optional[3] = linker.1;
    if !libraries.is_empty() {
        optional[directories + 8..directories + 12].copy_from_slice(&SECTION.to_le_bytes());
    }
    let mut section = [0u8; 40];
    section[..6].copy_from_slice(b".rdata");
    section[8..12].copy_from_slice(&(table.len() as u32).to_le_bytes());
    section[12..16].copy_from_slice(&SECTION.to_le_bytes());
    section[16..20].copy_from_slice(&(table.len() as u32).to_le_bytes());
    section[20..24].copy_from_slice(&(RAW as u32).to_le_bytes());

    let mut data = vec![0u8; 0x40];
    data[..2].copy_from_slice(b"MZ");
    data[0x3C] = 0x40;
    data.extend_from_slice(b"PE\0\0");
    data.extend_from_slice(&if is_x64 { 0x8664u16 } else { 0x14C }.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&[0u8; 12]);
    data.extend_from_slice(&(optional.len() as u16).to_le_bytes());
    data.extend_from_slice(&[0u8; 2]);
    data.extend_from_slice(&optional);
    data.extend_from_slice(&section);
    data.resize(RAW, 0);
    data.extend_from_slice(&table);
    data
}
