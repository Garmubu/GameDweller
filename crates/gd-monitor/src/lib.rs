//! Behaviour monitoring of the isolated tests: ETW collection of the box processes,
//! analysis of the box content (files and registry), rule engine (`rules.toml`) and
//! report.

pub mod boxfs;
pub mod collector;
pub mod diagnostic;
pub mod dump;
pub mod hive;
pub mod logs;
pub mod model;
pub mod network;
pub mod registry;
pub mod report;
pub mod rules;
pub mod sandbox_trace;

pub use model::{MonitorOutput, ProbeResult};
pub use report::{AnalysisInput, Phases, SandboxReport, analyze};
pub use rules::embedded_rules;
