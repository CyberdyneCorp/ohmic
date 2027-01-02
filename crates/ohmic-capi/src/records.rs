//! What results look like for C: structs of numbers, texts, and arrays of pointers to more structs.
//!
//! Only `ohmic.h` describes the members, as programs in C read that and not this. A program gets a
//! pointer to the first struct and follows the others from there, so members can be added at the end of
//! any of them. A number that is missing is not a number, and a pointer to nothing is null.
#![allow(missing_docs, reason = "the header describes the members, and a test compares the two")]

use std::ffi::c_char;

/// `ohmic_condition`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicCondition {
    pub corner: *const c_char,
    pub names: *const *const c_char,
    pub values: *const f64,
    pub value_count: usize,
}

/// `ohmic_limit`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicLimit {
    pub measurement: *const c_char,
    pub unit: *const c_char,
    pub line: usize,
    pub min: f64,
    pub max: f64,
    pub target: f64,
}

/// `ohmic_variable`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicVariable {
    pub name: *const c_char,
    pub min: f64,
    pub max: f64,
    pub scale: *const c_char,
    pub value: f64,
}

/// `ohmic_specification_data`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicSpecificationData {
    pub title: *const c_char,
    pub netlist: *const c_char,
    pub conditions: *const *const OhmicCondition,
    pub condition_count: usize,
    pub limits: *const *const OhmicLimit,
    pub limit_count: usize,
    pub variables: *const *const OhmicVariable,
    pub variable_count: usize,
    pub sample_count: usize,
    pub confidence: f64,
    pub required_yield: f64,
}

/// `ohmic_yield`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicYield {
    pub good: usize,
    pub samples: usize,
    pub share: f64,
    pub low: f64,
    pub high: f64,
    pub stop: i32,
}

/// `ohmic_finding`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicFinding {
    pub condition: usize,
    pub sample: u64,
    pub value: f64,
    pub margin: f64,
    pub reason: *const c_char,
}

/// `ohmic_tally`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicTally {
    pub condition: usize,
    pub points: usize,
    pub missed: usize,
    pub measured: usize,
    pub mean: f64,
    pub std_dev: f64,
    pub cpk: f64,
    pub worst: *const OhmicFinding,
}

/// `ohmic_limit_result`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicLimitResult {
    pub limit: *const OhmicLimit,
    pub verdict: i32,
    pub yield_: *const OhmicYield,
    pub worst: *const OhmicFinding,
    pub tallies: *const *const OhmicTally,
    pub tally_count: usize,
}

/// `ohmic_optimum`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicOptimum {
    pub passed: i32,
    pub ending: i32,
    pub tried: usize,
    pub simulations: usize,
    pub variables: *const *const OhmicVariable,
    pub variable_count: usize,
    pub objective: *const c_char,
    pub objective_unit: *const c_char,
    pub is_largest: i32,
    pub objective_value: f64,
    pub objective_condition: usize,
}

/// `ohmic_verification_data`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicVerificationData {
    pub specification: *const OhmicSpecificationData,
    pub json: *const c_char,
    pub verdict: i32,
    pub interrupted: i32,
    pub points: usize,
    pub failed_points: usize,
    pub yield_: *const OhmicYield,
    pub looks: usize,
    pub limits: *const *const OhmicLimitResult,
    pub limit_count: usize,
    pub failures: *const *const OhmicFinding,
    pub failure_count: usize,
    pub optimum: *const OhmicOptimum,
}

/// `ohmic_part`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicPart {
    pub name: *const c_char,
    pub value: f64,
    pub tolerance: f64,
    pub std_dev: f64,
    pub origin: i32,
}

/// `ohmic_effect`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicEffect {
    pub part: *const OhmicPart,
    pub up: f64,
    pub up_reason: *const c_char,
    pub down: f64,
    pub down_reason: *const c_char,
    pub state: i32,
    pub counted: i32,
    pub std_dev: f64,
    pub share: f64,
}

/// `ohmic_effects`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicEffects {
    pub condition: usize,
    pub value: f64,
    pub reason: *const c_char,
    pub lowest: f64,
    pub highest: f64,
    pub margin: f64,
    pub std_dev: f64,
    pub error: f64,
    pub incomplete: i32,
    pub effects: *const *const OhmicEffect,
    pub effect_count: usize,
}

/// `ohmic_ranked`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicRanked {
    pub measurement: *const c_char,
    pub unit: *const c_char,
    pub limit: *const OhmicLimit,
    pub tighten_first: *const OhmicPart,
    pub conditions: *const *const OhmicEffects,
    pub condition_count: usize,
}

/// `ohmic_ranking_data`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicRankingData {
    pub specification: *const OhmicSpecificationData,
    pub json: *const c_char,
    pub passed: i32,
    pub interrupted: i32,
    pub assumed: i32,
    pub simulations: usize,
    pub parts: *const *const OhmicPart,
    pub part_count: usize,
    pub unchanged: *const *const c_char,
    pub unchanged_count: usize,
    pub measurements: *const *const OhmicRanked,
    pub measurement_count: usize,
}

/// `ohmic_missed_limit`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicMissedLimit {
    pub limit: *const OhmicLimit,
    pub finding: *const OhmicFinding,
}

/// `ohmic_overload`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicOverload {
    pub device: *const c_char,
    pub rating: *const c_char,
    pub condition: usize,
    pub usage: f64,
    pub allowed: f64,
}

/// `ohmic_fault`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicFault {
    pub part: *const c_char,
    pub fault: *const c_char,
    pub outcome: i32,
    pub unnoticed: i32,
    pub beyond: f64,
    pub missed: *const *const OhmicMissedLimit,
    pub missed_count: usize,
    pub overloads: *const *const OhmicOverload,
    pub overload_count: usize,
    pub unknown: *const *const OhmicFinding,
    pub unknown_count: usize,
}

/// `ohmic_fault_report_data`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicFaultReportData {
    pub specification: *const OhmicSpecificationData,
    pub json: *const c_char,
    pub passed: i32,
    pub interrupted: i32,
    pub has_ratings: i32,
    pub planned: usize,
    pub simulations: usize,
    pub open_ohms: f64,
    pub short_ohms: f64,
    pub nominal: *const OhmicFault,
    pub faults: *const *const OhmicFault,
    pub fault_count: usize,
    pub left_out: *const *const c_char,
    pub left_out_count: usize,
    pub without_drift: *const *const c_char,
    pub without_drift_count: usize,
}

/// `ohmic_extracted_device`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicExtractedDevice {
    pub model: *const c_char,
    pub nets: *const *const c_char,
    pub net_count: usize,
    pub size_names: *const *const c_char,
    pub sizes: *const f64,
    pub size_count: usize,
}

/// `ohmic_extraction_data`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicExtractionData {
    pub cell: *const c_char,
    pub netlist: *const c_char,
    pub nets: *const *const c_char,
    pub net_count: usize,
    pub pins: *const *const c_char,
    pub pin_count: usize,
    pub devices: *const *const OhmicExtractedDevice,
    pub device_count: usize,
    pub not_checked: *const *const c_char,
    pub not_checked_count: usize,
}

/// `ohmic_device_class`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicDeviceClass {
    pub name: *const c_char,
    pub kind: *const c_char,
    pub drawn: [usize; 2],
    pub devices: [usize; 2],
    pub left_out: [usize; 2],
    pub compared: *const *const c_char,
    pub compared_count: usize,
    pub not_compared: *const *const c_char,
    pub not_compared_count: usize,
    pub only_pins: i32,
}

/// `ohmic_size_difference`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicSizeDifference {
    pub devices: [*const c_char; 2],
    pub size: *const c_char,
    pub numbers: [f64; 2],
    pub texts: [*const c_char; 2],
}

/// `ohmic_pin_difference`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicPinDifference {
    pub pin: *const c_char,
    pub nets: [*const c_char; 2],
}

/// `ohmic_wrong_net`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicWrongNet {
    pub net: *const c_char,
    pub parts: *const *const c_char,
    pub part_count: usize,
}

/// `ohmic_wrong_pin`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicWrongPin {
    pub devices: [*const c_char; 2],
    pub pin: *const c_char,
    pub nets: [*const c_char; 2],
}

/// `ohmic_lonely_device`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicLonelyDevice {
    pub name: *const c_char,
    pub model: *const c_char,
    pub joined: usize,
    pub pins: *const *const c_char,
    pub nets: *const *const c_char,
    pub pin_count: usize,
}

/// `ohmic_repeated_cell`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicRepeatedCell {
    pub name: *const c_char,
    pub calls: [usize; 2],
}

/// `ohmic_comparison_data`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicComparisonData {
    pub json: *const c_char,
    pub verdict: i32,
    pub warning_count: usize,
    pub extraction: *const OhmicExtractionData,
    pub cells: [*const c_char; 2],
    pub nets: [usize; 2],
    pub named_nets: usize,
    pub classes: *const *const OhmicDeviceClass,
    pub class_count: usize,
    pub sizes: *const *const OhmicSizeDifference,
    pub size_count: usize,
    pub pins: *const *const OhmicPinDifference,
    pub pin_count: usize,
    pub shorts: *const *const OhmicWrongNet,
    pub short_count: usize,
    pub opens: *const *const OhmicWrongNet,
    pub open_count: usize,
    pub wrong_pins: *const *const OhmicWrongPin,
    pub wrong_pin_count: usize,
    pub lonely_in_layout: *const *const OhmicLonelyDevice,
    pub lonely_in_layout_count: usize,
    pub lonely_in_schematic: *const *const OhmicLonelyDevice,
    pub lonely_in_schematic_count: usize,
    pub compared_once: *const *const OhmicRepeatedCell,
    pub compared_once_count: usize,
    pub not_checked: *const *const c_char,
    pub not_checked_count: usize,
}
