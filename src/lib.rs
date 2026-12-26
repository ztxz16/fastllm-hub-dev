pub const PROTOCOL: u32 = 1;
#[path = "../vendor/fastllm-bench/builtin.rs"]
pub mod bench;
pub mod catalog;
pub mod control;
pub mod relay;
#[cfg(feature = "release-tools")]
pub mod release;
pub mod studio;
pub use fastllm_protocol as protocol;
