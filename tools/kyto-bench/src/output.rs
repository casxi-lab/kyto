//! Writing the records of a run into its output directory, which the run
//! creates: the files of samples that the receipt names, the receipt, then
//! its public version, each a new file that nothing else has written.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::Path;

use kyto_bench_core::instance::InstanceValue;
use kyto_bench_core::public::{self, Leak};
use kyto_bench_core::receipt::Receipt;

use crate::measure::SamplesFile;

/// The file of the receipt in the output directory.
pub const RECEIPT: &str = "receipt.json";

/// The file of the public version of the receipt in the output directory.
pub const PUBLIC: &str = "receipt.public.json";

/// Creates the output directory `out`, which must not exist yet.
pub fn create(out: &Path) -> Result<(), String> {
    fs::create_dir(out).map_err(|error| format!("cannot create {}: {error}", out.display()))
}

/// Removes the output directory `out` if it is empty, as it is when the run
/// wrote nothing.
pub fn remove_empty(out: &Path) {
    // A directory that holds a file stays.
    let _ = fs::remove_dir(out);
}

/// Writes `samples` and `receipt` into `out`, then the public version of the
/// receipt with the instance values `hidden` hidden, unless the leak check
/// refuses it; why the public version was not written, if it was not: each
/// value that the leak check found, or the failure to write it. The error is
/// that of the receipt or of a file that it names, none of which is then left
/// in `out`.
pub fn write(
    out: &Path,
    receipt: &Receipt,
    samples: &[SamplesFile],
    hidden: &[InstanceValue],
) -> Result<Vec<String>, String> {
    let mut written = Vec::new();
    let mut put = |name: &str, text: &str| -> Result<(), String> {
        let path = out.join(name);
        write_new(&path, text)?;
        written.push(path);
        Ok(())
    };
    let all = samples
        .iter()
        .try_for_each(|(name, text)| put(name, text))
        .and_then(|()| put(RECEIPT, &receipt.render()));
    if let Err(error) = all {
        for path in written {
            let _ = fs::remove_file(path);
        }
        return Err(error);
    }
    let leak = |leak: &Leak| format!("{} finds a value to hide at {:?}", leak.rule, leak.field);
    Ok(match public::public_version(receipt, hidden) {
        Ok(public) => write_new(&out.join(PUBLIC), &public.render())
            .err()
            .into_iter()
            .collect(),
        Err(leaks) => leaks.iter().map(leak).collect(),
    })
}

/// Writes `text` into a new file at `path`, which must not exist; a file
/// that could not be written whole is removed.
fn write_new(path: &Path, text: &str) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("cannot write {}: {error}", path.display());
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(failed)?;
    let written = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all());
    written.map_err(|error| {
        let _ = fs::remove_file(path);
        failed(error)
    })
}
