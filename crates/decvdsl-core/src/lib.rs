// made by CasualArclamp
//! DecVDSL measures the VDSL2 signal that leaks from a telephone line. It only receives, and it
//! does not decode the traffic of the line.
//!
//! The clause numbers in this crate are from ITU-T G.993.2.

pub mod bands;
pub mod export;
pub mod generate;
pub mod interp;
pub mod live;
pub mod map;
pub mod modulation;
pub mod reader;
pub mod scan;
pub mod source;
pub mod spectrum;

pub use decsig_dsp::C32;
pub use map::{Map, Tone};
pub use modulation::Kind;

/// The distance of the tones, Hz (clause 10.4.2).
pub const TONE: f64 = 4312.5;
/// Symbols each second, the sync symbols included (clause 10.4.4).
pub const BAUD: f64 = 4000.0;
/// The symbols of a superframe: 256 data symbols and one sync symbol (clause 10.2).
pub const FRAME: usize = 257;
