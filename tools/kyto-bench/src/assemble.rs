//! The receipt of a run, assembled from what the run read and recorded
//! (`docs/bench/formats.md`, receipts). Its observations, checks and
//! verdicts are made by the rules of `kyto_bench_core` from the records
//! alone, with the calls that re-derive them from the receipt.

use kyto_bench_core::capability;
use kyto_bench_core::digest::Sha256;
use kyto_bench_core::document::Version;
use kyto_bench_core::evidence;
use kyto_bench_core::instance::PinnedFile;
use kyto_bench_core::plan::{Entry, Picture};
use kyto_bench_core::receipt::{
    self, Base64, BoardText, ColdBootRecord, EntryRecord, HardwareRevision, InstanceRecord,
    PayloadFile, PayloadRecord, Receipt, Refusal, RevisionKind, Serial, Start, Text, Tool, Verdict,
};
use kyto_bench_core::records::{Capabilities, DeviceRecord, PictureRecord};
use kyto_bench_core::verdict::{self, ColdBoot};

use crate::boot::Recorded;
use crate::inputs::Inputs;
use crate::provenance::ToolRevision;

/// The receipt of a run of `inputs` before anything ran, with `nonce` and
/// the revision `tool`: the inputs of judgement, and every entry of the
/// plan not run, with the files of its payload, none read yet.
pub fn start(inputs: &Inputs, nonce: String, tool: ToolRevision) -> Receipt {
    let (plan, board, instance) = (&inputs.plan, &inputs.board, &inputs.instance);
    let simulated = instance.devices().any_simulated();
    let tool = Tool {
        commit: tool.commit,
        clean: tool.clean,
    };
    let (run_plan, board_text) = (plan.text().to_string(), board.text().to_string());
    let picture = |picture: &Picture| {
        let pixels = inputs.pictures.get(&picture.name).cloned();
        PictureRecord::new(picture, pixels.unwrap_or_default())
    };
    Receipt {
        format: receipt::FORMAT.into(),
        format_version: receipt::FORMAT_VERSION,
        nonce,
        evidence: evidence::eligibility(&tool, simulated),
        tool,
        bench: receipt::Bench {
            hardware_revision: HardwareRevision {
                kind: RevisionKind::DevicesSha256,
                value: instance.hardware_revision().clone(),
            },
            simulated,
            capabilities: Capabilities {
                version: capability::VERSION,
                names: capability::of_bench(board, instance),
            },
            inventory_sha256: instance.devices().inventory_sha256.clone(),
            devices: DeviceRecord::list(instance.devices(), |key| instance.bound_by(key)),
        },
        series: inputs.series.clone(),
        inputs: receipt::Inputs {
            run_plan: Text {
                sha256: inputs.plan_sha256.clone(),
                text: run_plan,
            },
            board_description: BoardText {
                id: board.id.clone(),
                sha256: Sha256::of(board_text.as_bytes()),
                text: board_text,
            },
            instance: InstanceRecord {
                format_version: instance.version().number(),
                sha256: inputs.instance_sha256.clone(),
                parameters: instance.parameters().clone(),
            },
            pictures: plan.pictures.iter().map(picture).collect(),
        },
        reference: plan.reference.clone(),
        refusal: None,
        start: Start { events: Vec::new() },
        entries: (0..plan.entries.len())
            .map(|index| entry(inputs, index))
            .collect(),
        verdict: None,
    }
}

/// The record of entry `index` of `inputs` before it ran, with the files of
/// its payload, none read yet.
pub fn entry(inputs: &Inputs, index: usize) -> EntryRecord {
    let entry = &inputs.plan.entries[index];
    let file = |file: &PinnedFile| PayloadFile {
        name: file.name.clone(),
        bytes: None,
        source_sha256: None,
        staged_sha256: None,
        served_sha256: None,
    };
    let (pin, generation) = (entry.payload_pin.clone(), None);
    let files = inputs.payload(entry).iter().map(file).collect();
    EntryRecord {
        index,
        name: entry.name.clone(),
        reference: entry.reference.clone(),
        payload: PayloadRecord {
            pin,
            generation,
            files,
        },
        events: Vec::new(),
        checks: Vec::new(),
        cold_boots: Vec::new(),
        verdict: Verdict::NotRun,
    }
}

/// `receipt`, refused by `refusal` before any power command: it has no
/// verdict.
pub fn refused(mut receipt: Receipt, refusal: Refusal) -> Receipt {
    (receipt.refusal, receipt.verdict) = (Some(refusal), None);
    receipt
}

/// The record of cold boot `number` of `entry` from what it `recorded`, the
/// supply having been confirmed off before it at `off_at` and
/// the signal of the display `locked_before` in the run or not.
pub fn cold_boot(
    inputs: &Inputs,
    entry: &Entry,
    number: usize,
    recorded: Recorded,
    off_at: u64,
    locked_before: bool,
) -> ColdBootRecord {
    let Recorded {
        events,
        bytes,
        index,
        display,
        measurements,
        ..
    } = recorded;
    let judged = verdict::judge(&ColdBoot {
        version: Version::V2,
        board: &inputs.board,
        entry,
        parameters: inputs.instance.parameters(),
        payload: inputs.payload(entry),
        pictures: &inputs.plan.pictures,
        transcript: &bytes,
        index: &index,
        events: &events,
        display: display.as_ref(),
        off_at: Some(off_at),
        locked_before,
    });
    // A cold boot keeps chunks of at least one byte, in order of time.
    let (observations, checks) = judged.expect("the index of a capture describes its bytes");
    let length = bytes.len() as u64;
    ColdBootRecord {
        index: number,
        boot_method: entry.boot_method.clone(),
        events,
        serial: Serial {
            length,
            bytes_base64: Base64(bytes),
            index,
        },
        display,
        measurements,
        observations,
        verdict: verdict::cold_boot(&checks),
        checks,
    }
}

/// `receipt` of a run that was not refused, with the verdict of the run.
pub fn finish(mut receipt: Receipt) -> Receipt {
    let verdicts: Vec<Verdict> = receipt.entries.iter().map(|entry| entry.verdict).collect();
    receipt.verdict = Some(verdict::run(&verdicts));
    receipt
}
