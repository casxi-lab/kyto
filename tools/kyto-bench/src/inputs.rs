//! The files that a run reads: the run plan, the instance configuration, the
//! pictures of the plan, the source files of each payload and, for a part of
//! a series, the receipt of the part before. Each is read once, into memory;
//! the SHA-256 that a receipt records is that of the bytes read, and the
//! document is read from the same bytes, so the two cannot differ. The board
//! description is one that the tool holds, recorded with its own SHA-256.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use kyto_bench_core::board::Board;
use kyto_bench_core::digest::Sha256;
use kyto_bench_core::inputs::{self, InputError};
use kyto_bench_core::instance::{Instance, PinnedFile};
use kyto_bench_core::plan::{Entry, RunPlan};
use kyto_bench_core::receipt::Receipt;
use kyto_bench_core::records::Series;

/// What a run reads before it opens the bench.
#[derive(Clone, Debug)]
pub struct Inputs {
    pub plan: RunPlan,
    pub plan_sha256: Sha256,
    pub instance: Instance,
    pub instance_sha256: Sha256,
    /// The directory of the instance configuration, which its local
    /// settings name paths relative to.
    pub instance_dir: PathBuf,
    /// The description of the board that the plan and the instance name.
    pub board: Board,
    /// The directory that holds the payload directory of each entry and the
    /// pictures of the plan.
    pub payload_root: PathBuf,
    /// The pixels of each picture of the plan, by its name.
    pub pictures: BTreeMap<String, Vec<u8>>,
    /// Which part of a longer run the run is; `None` from [`Inputs::read`].
    pub series: Option<Series>,
}

impl Inputs {
    /// Reads the run plan at `plan` and the instance configuration at
    /// `instance`, takes the description of the plan's board from `boards`,
    /// checks them together, as [`inputs::check`] does, and reads the
    /// pictures of the plan, which must be what it says.
    pub fn read(
        plan: &Path,
        instance: &Path,
        payload_root: &Path,
        boards: &[&str],
    ) -> Result<Self, String> {
        let (plan_sha256, text) = read_text(plan)?;
        let run_plan = RunPlan::parse(&text).map_err(|error| at(plan, error))?;
        let (instance_sha256, text) = read_text(instance)?;
        let config = Instance::parse(&text).map_err(|error| at(instance, error))?;
        let board = board(boards, &run_plan.board)?;
        inputs::check(&board, &config, &run_plan).map_err(|error| {
            let path = match error {
                InputError::Instance(_) => instance,
                InputError::Plan(_) => plan,
            };
            at(path, error)
        })?;
        let mut pictures = BTreeMap::new();
        for picture in &run_plan.pictures {
            let path = payload_root.join(picture.file.as_str());
            let bytes = read_bytes(&path)?;
            if !picture.is(&bytes) {
                let error = format!("these are not the pixels of the picture {}", picture.name);
                return Err(at(&path, error));
            }
            pictures.insert(picture.name.clone(), bytes);
        }
        Ok(Self {
            plan: run_plan,
            plan_sha256,
            instance: config,
            instance_sha256,
            instance_dir: instance.parent().map(Path::to_path_buf).unwrap_or_default(),
            board,
            payload_root: payload_root.to_path_buf(),
            pictures,
            series: None,
        })
    }

    /// The payload files of `entry`: its own or those of its pinned set.
    pub fn payload<'a>(&'a self, entry: &'a Entry) -> &'a [PinnedFile] {
        let pins = &self.instance.parameters().pins;
        entry.files(pins).unwrap_or_default()
    }

    /// The bytes of each source file of the payload of `entry`, read once
    /// from its payload directory below the payload root, or `None` for a
    /// file that cannot be read.
    pub fn sources(&self, entry: &Entry) -> Vec<Option<Vec<u8>>> {
        let dir = self.payload_root.join(entry.payload_dir.as_str());
        let read = |file: &PinnedFile| fs::read(dir.join(file.name.as_str())).ok();
        self.payload(entry).iter().map(read).collect()
    }

    /// The part of a series that follows the one whose receipt is the file at
    /// `receipt`, a run of the same plan; `unrecorded` runs were started as
    /// this part before.
    pub fn part_after(&self, receipt: &Path, unrecorded: u64) -> Result<Series, String> {
        let bytes = read_bytes(receipt)?;
        let before = Receipt::parse(&bytes).map_err(|error| at(receipt, error))?;
        let Some(series) = &before.series else {
            return Err(at(receipt, "this run is no part of a series"));
        };
        if before.inputs.run_plan.sha256 != self.plan_sha256 {
            return Err(at(
                receipt,
                "the parts of a series are runs of one run plan",
            ));
        }
        if series.count == Some(series.index.saturating_add(1)) {
            return Err(at(receipt, "this run is the last part of its series"));
        }
        let next = series.next(Sha256::of(&bytes), unrecorded);
        next.map_err(|error| at(receipt, error))
    }
}

/// An instance configuration read on its own, for a command without a run
/// plan.
#[derive(Clone, Debug)]
pub struct InstanceInputs {
    pub instance: Instance,
    pub instance_sha256: Sha256,
    /// The directory of the instance configuration.
    pub instance_dir: PathBuf,
    /// The description of the board that the instance names.
    pub board: Board,
}

/// Reads the instance configuration at `instance`, takes the description of
/// its board from `boards` and checks the instance against it, as
/// [`Inputs::read`] does.
pub fn read_instance(instance: &Path, boards: &[&str]) -> Result<InstanceInputs, String> {
    let (instance_sha256, text) = read_text(instance)?;
    let config = Instance::parse(&text).map_err(|error| at(instance, error))?;
    let board = board(boards, config.board())?;
    config
        .check_board(&board)
        .map_err(|error| at(instance, error))?;
    Ok(InstanceInputs {
        instance: config,
        instance_sha256,
        instance_dir: instance.parent().map(Path::to_path_buf).unwrap_or_default(),
        board,
    })
}

/// The description in `boards` of the board `id`.
fn board(boards: &[&str], id: &str) -> Result<Board, String> {
    let mut parsed = boards.iter().filter_map(|text| Board::parse(text).ok());
    let board = parsed.find(|board| board.id == id);
    board.ok_or_else(|| format!("no board description of this tool has the id {id}"))
}

/// `error` in the file at `path`.
fn at(path: &Path, error: impl std::fmt::Display) -> String {
    format!("{}: {error}", path.display())
}

/// The bytes of the file at `path`.
fn read_bytes(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))
}

/// The SHA-256 and the text of the file at `path`, read once.
fn read_text(path: &Path) -> Result<(Sha256, String), String> {
    let bytes = read_bytes(path)?;
    let sha256 = Sha256::of(&bytes);
    let text = String::from_utf8(bytes).map_err(|_| format!("{} is not UTF-8", path.display()))?;
    Ok((sha256, text))
}

#[cfg(test)]
mod tests {
    use kyto_bench_core::board::EMBEDDED;

    use super::*;

    #[test]
    fn an_instance_is_read_on_its_own_with_the_description_of_its_board() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/instance.toml");
        let read = read_instance(&path, &EMBEDDED).unwrap();
        assert_eq!(read.board.id, "raspberry-pi-5");
        assert_eq!(read.instance.board(), "raspberry-pi-5");
        assert_eq!(read.instance_sha256, Sha256::of(&fs::read(&path).unwrap()));
        assert_eq!(read.instance_dir, path.parent().unwrap());
        let unknown = read_instance(&path, &[]).unwrap_err();
        assert_eq!(
            unknown,
            "no board description of this tool has the id raspberry-pi-5"
        );
        let absent = read_instance(&path.with_file_name("absent.toml"), &EMBEDDED);
        assert!(absent.unwrap_err().starts_with("cannot read "));
    }
}
