//! Small helper functions extracted from lib.rs.

/// Returns 0xFF if bits >= 8, otherwise (1u8 << bits) - 1.
#[allow(dead_code)]
#[inline]
pub(crate) fn bit_mask_u8(bits: u8) -> u8 {
    if bits >= 8 {
        0xFF
    } else {
        (1u8 << bits) - 1
    }
}

pub(crate) use libretune_session::cache_read::read_raw_value;
