//! The Truevision TGA header for uncompressed true-colour images (pixels BGR or BGRA after it).

pub const HEADER_SIZE: usize = 18;
/// The header's fields (byte offsets).
const IMAGE_TYPE: usize = 2;
const WIDTH: usize = 12;
const HEIGHT: usize = 14;
const PIXEL_DEPTH: usize = 16;
const DESCRIPTOR: usize = 17;
/// `IMAGE_TYPE`: uncompressed true-colour.
const TRUE_COLOR: u8 = 2;
/// The descriptor's bit for rows from the top (else from the bottom).
pub const TOP_DOWN: u8 = 0x20;

/// The header of a `width` × `height` image of `depth` bits a pixel; `descriptor` its alpha bits
/// and row order.
pub fn header(width: u16, height: u16, depth: u8, descriptor: u8) -> [u8; HEADER_SIZE] {
    let mut h = [0u8; HEADER_SIZE];
    h[IMAGE_TYPE] = TRUE_COLOR;
    h[WIDTH..WIDTH + 2].copy_from_slice(&width.to_le_bytes());
    h[HEIGHT..HEIGHT + 2].copy_from_slice(&height.to_le_bytes());
    h[PIXEL_DEPTH] = depth;
    h[DESCRIPTOR] = descriptor;
    h
}
