//! What the app carries compressed (build.rs), made again when it is asked for.
use flate2::{Decompress, FlushDecompress};

/// What a build script's `pack` was given.
pub fn bytes(packed: &[u8]) -> Vec<u8> {
    let (size, rest) = packed.split_first_chunk().expect("a length");
    let mut out = Vec::with_capacity(u32::from_le_bytes(*size) as usize);
    Decompress::new(false).decompress_vec(rest, &mut out, FlushDecompress::Finish).expect("what was packed");
    out
}

pub fn text(packed: &[u8]) -> String { String::from_utf8(bytes(packed)).expect("a text") }
