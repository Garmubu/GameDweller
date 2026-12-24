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
