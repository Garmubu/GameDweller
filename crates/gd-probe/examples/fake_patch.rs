//! Harmless update used by the `e2e` example: it changes one byte in the middle of the big
//! file of the installed game, in place, and adds a file beside it. The path of the big file
//! is read in `target.txt`, beside this program. It ends without error when the file cannot
//! be changed, like the patches that hide their failures.

use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;

fn main() -> std::io::Result<()> {
    let list = std::env::current_exe()?.with_file_name("target.txt");
    let target = PathBuf::from(std::fs::read_to_string(list)?.trim());
    let patched = std::fs::File::options()
        .read(true)
        .write(true)
        .open(&target)
        .and_then(|mut file| {
            let middle = file.metadata()?.len() / 2;
            file.seek(SeekFrom::Start(middle))?;
            file.write_all(&[9])
        });
    println!("{}: {patched:?}", target.display());
    std::fs::write(target.with_file_name("added.pak"), b"new")
}
