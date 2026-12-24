//! The items of the library that the tools of other repositories use: a tool
//! that reads run plans, instance configurations and receipts is built
//! against a commit of kyto, so none of these is renamed or changes its type
//! without a change here.

use kyto_bench_core::board::{Board, EMBEDDED};
use kyto_bench_core::digest::Sha256;
use kyto_bench_core::inputs::{self, InputError};
use kyto_bench_core::instance::{Instance, InstanceError, Pin, PinnedFile};
use kyto_bench_core::names::{PayloadName, is_segment};
use kyto_bench_core::plan::{End, Entry, PlanError, RunPlan, Timeout};
use kyto_bench_core::receipt::{Receipt, ReceiptError, Verdict};

const PLAN: &str = include_str!("../../examples/run-plan.toml");
const INSTANCE: &str = include_str!("../../examples/instance.toml");

#[test]
fn a_plan_is_checked_against_a_board_and_the_pinned_sets() {
    let mut boards = EMBEDDED.iter().map(|text| Board::parse(text).unwrap());
    let plan = RunPlan::parse(PLAN).unwrap();
    let board = boards.find(|board| board.id == plan.board);
    let board: Board = board.unwrap();
    let instance = Instance::parse(INSTANCE).unwrap();
    let pins: &[Pin] = &instance.parameters().pins;
    let checked: Result<(), PlanError> = plan.check(&board, pins);
    checked.unwrap();
    let checked: Result<(), InstanceError> = instance.check_board(&board);
    checked.unwrap();
    let checked: Result<(), InstanceError> = instance.check_text(plan.text(), "a reason");
    checked.unwrap();
    let checked: Result<(), InputError> = inputs::check(&board, &instance, &plan);
    checked.unwrap();
    assert_eq!(plan.text(), PLAN);

    for pin in pins {
        let found: Option<&Pin> = instance.pin(&pin.name);
        let files: &[PinnedFile] = &found.unwrap().files;
        assert_eq!(files, pin.files);
    }
    assert!(instance.pin("no such set").is_none());

    let _: &Option<String> = &plan.reference;
    let [first, second]: &[Entry] = &plan.entries[..] else {
        panic!("the example has two entries");
    };
    for entry in [first, second] {
        let _: (&str, &Option<String>) = (&entry.name, &entry.reference);
        let _: &Option<String> = &entry.payload_pin;
        let files: &[PinnedFile] = entry.payload.as_deref().unwrap_or_default();
        for file in files {
            let (name, digest): (&PayloadName, &Sha256) = (&file.name, &file.sha256);
            assert_eq!(PayloadName::parse(name.as_str()).as_ref(), Ok(name));
            assert_eq!(digest.as_str().len(), 64);
        }
        assert!(entry.cold_boots >= 1);
        assert!(match &entry.end {
            End::Marker(end) => !end.marker.is_empty(),
            End::Timeout(Timeout::Timeout) => true,
        });
        assert!(entry.firmware.keys().all(|name| !name.is_empty()));
    }
    assert!(is_segment("kernel_2712.img") && !is_segment(".."));
    assert_eq!(
        Sha256::of(b"").as_str(),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

/// What a reader takes from a receipt to file it: the digests of what the run
/// used, the revision of the tool, and the result.
type Filed = (
    Option<String>,
    Option<bool>,
    [Sha256; 3],
    bool,
    Option<Verdict>,
);

fn filed(text: &[u8]) -> Result<Filed, ReceiptError> {
    let receipt = Receipt::parse(text)?;
    let digests = [
        receipt.bench.hardware_revision.value,
        receipt.inputs.instance.sha256,
        receipt.inputs.run_plan.sha256,
    ];
    let (commit, clean) = (receipt.tool.commit, receipt.tool.clean);
    let eligible = receipt.evidence.eligible;
    Ok((commit, clean, digests, eligible, receipt.verdict))
}

#[test]
fn a_receipt_is_read_from_its_bytes() {
    assert!(filed(b"{}").is_err());
}
