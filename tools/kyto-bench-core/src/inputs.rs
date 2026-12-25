//! Whether a run plan can run on a bench, from the documents alone: the rules
//! that a run applies to them before it reads a payload or opens a device,
//! for anyone who wants to know before the run.

use std::fmt;

use crate::board::Board;
use crate::instance::{Instance, InstanceError};
use crate::plan::{PlanError, RunPlan};

/// The reason given when a run plan holds a value to hide.
const IN_PLAN: &str = "the run plan holds this value to hide; choose another";

/// Which document cannot be used, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputError {
    Instance(InstanceError),
    Plan(PlanError),
}

impl fmt::Display for InputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InputError::Instance(error) => error.fmt(f),
            InputError::Plan(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for InputError {}

/// Checks `instance` and `plan`, each of any version, against the description
/// `board` and each other: the instance is for that board and passes its
/// checks against the description ([`Instance::check_board`]); the plan
/// passes its own against the description, the pinned sets
/// ([`RunPlan::check`]) and what the bench has and can do
/// ([`RunPlan::check_bench`]); and no value to hide of the instance occurs in
/// the plan, which a receipt records verbatim. What these documents do not
/// tell is left to the run: whether the files of the payloads and the
/// pictures are what the plan says, and whether the injector can send its
/// keys.
pub fn check(board: &Board, instance: &Instance, plan: &RunPlan) -> Result<(), InputError> {
    instance.check_board(board).map_err(InputError::Instance)?;
    let pins = &instance.parameters().pins;
    plan.check(board, pins).map_err(InputError::Plan)?;
    plan.check_bench(board, instance)
        .map_err(InputError::Plan)?;
    instance
        .check_text(plan.text(), IN_PLAN)
        .map_err(InputError::Instance)
}
