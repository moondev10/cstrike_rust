//! The Windows BMP headers' fields (byte offsets from the file's start): `BITMAPFILEHEADER`
//! (14 bytes) and the `BITMAPINFOHEADER` after it.

pub const FILE_HEADER_SIZE: usize = 14;
/// `bfOffBits`: where the pixels start.
pub const PIXELS_AT: usize = 10;
/// `biSize`: the info header's size (the palette follows it).
pub const INFO_SIZE: usize = 14;
pub const WIDTH: usize = 18;
/// Negative for rows from the top.
pub const HEIGHT: usize = 22;
pub const PLANES: usize = 26;
pub const BIT_COUNT: usize = 28;
pub const COMPRESSION: usize = 30;
/// `biClrUsed`: the palette's entries (0: all).
pub const COLORS_USED: usize = 46;
