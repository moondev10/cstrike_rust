//! Delta codec (docs/re/net-messages.md §4). Descriptions come from the server
//! (`svc_deltadescription`); records are encoded against C-layout byte images of the structs,
//! addressed by the field offsets the server sends.

use gs_common::layout::delta_description as dd;

use crate::bitbuf::{MsgReader, MsgWriter};

pub mod dt {
    pub const BYTE: u32 = 1;
    pub const SHORT: u32 = 2;
    pub const FLOAT: u32 = 4;
    pub const INTEGER: u32 = 8;
    pub const ANGLE: u32 = 16;
    pub const TIMEWINDOW_8: u32 = 32;
    pub const TIMEWINDOW_BIG: u32 = 64;
    pub const STRING: u32 = 128;
    pub const SIGNED: u32 = 0x8000_0000;
}

/// C struct sizes of the delta-encoded records.
pub mod size {
    use gs_common::layout;

    pub const ENTITY_STATE: usize = layout::entity_state::SIZE;
    pub const CLIENT_DATA: usize = layout::clientdata::SIZE;
    pub const WEAPON_DATA: usize = layout::weapon_data::SIZE;
    pub const USERCMD: usize = layout::usercmd::SIZE;
    pub const EVENT_ARGS: usize = layout::event_args::SIZE;
    pub const DELTA_DESCRIPTION: usize = layout::delta_description::SIZE;
}

/// Names the server describes in `svc_deltadescription`.
pub mod names {
    pub const CLIENT_DATA: &str = "clientdata_t";
    pub const ENTITY_STATE: &str = "entity_state_t";
    pub const ENTITY_STATE_PLAYER: &str = "entity_state_player_t";
    pub const CUSTOM_ENTITY_STATE: &str = "custom_entity_state_t";
    pub const USERCMD: &str = "usercmd_t";
    pub const WEAPON_DATA: &str = "weapon_data_t";
    pub const EVENT: &str = "event_t";
}

const MAX_FIELDS: usize = 64;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct DeltaField {
    pub kind: u32,
    pub name: String,
    pub offset: i32,
    pub size: i32,
    pub bits: u32,
    pub pre: f32,
    pub post: f32,
    /// `recvcount`: fields of this kind received since the description arrived (`delta_stats`).
    pub recv: std::cell::Cell<i32>,
}

impl DeltaField {
    fn base(&self) -> u32 {
        self.kind & !dt::SIGNED
    }

    fn signed(&self) -> bool {
        self.kind & dt::SIGNED != 0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Delta {
    pub name: String,
    pub fields: Vec<DeltaField>,
}

/// "≈1.0": multipliers within this range are not applied.
fn near_one(m: f32) -> bool {
    (0.9999..=1.0001).contains(&m)
}

fn get<const N: usize>(buf: &[u8], off: usize) -> [u8; N] {
    let mut out = [0u8; N];
    if let Some(s) = buf.get(off..off + N) {
        out.copy_from_slice(s);
    }
    out
}

fn put(buf: &mut [u8], off: usize, bytes: &[u8]) {
    if let Some(d) = buf.get_mut(off..off + bytes.len()) {
        d.copy_from_slice(bytes);
    }
}

fn get_f32(buf: &[u8], off: usize) -> f32 {
    f32::from_le_bytes(get(buf, off))
}

fn get_i32(buf: &[u8], off: usize) -> i32 {
    i32::from_le_bytes(get(buf, off))
}

/// Bytes a non-string field occupies.
fn width(base: u32) -> usize {
    match base {
        dt::BYTE => 1,
        dt::SHORT => 2,
        _ => 4,
    }
}

fn c_strlen(buf: &[u8], off: usize) -> usize {
    buf.get(off..).map_or(0, |s| s.iter().position(|&b| b == 0).unwrap_or(s.len()))
}

impl Delta {
    /// `DELTA_ParseDelta`: decodes one record from `r` (in bit mode) into `to`, starting from `from`.
    /// `time` is `cl.mtime[0]` for time-window fields.
    pub fn decode(&self, r: &mut MsgReader, from: &[u8], to: &mut [u8], time: f64) {
        debug_assert_eq!(from.len(), to.len());
        let size = to.len();
        let nbytes = r.read_bits(3) as usize;
        let mut mask = [0u8; 8];
        for byte in mask.iter_mut().take(nbytes) {
            *byte = r.read_bits(8) as u8;
        }
        for (i, f) in self.fields.iter().enumerate().take(MAX_FIELDS) {
            let Ok(off) = usize::try_from(f.offset) else { continue };
            if off >= size {
                continue;
            }
            let present = (mask[i / 8] >> (i % 8)) & 1 != 0;
            let base = f.base();
            if !present {
                copy_field(from, to, off, base);
                continue;
            }
            f.recv.set(f.recv.get().wrapping_add(1));
            decode_field(r, f, to, off, time);
        }
    }

    /// `DELTA_WriteDelta`: encodes `to` against `from`. Returns false (and writes nothing) when
    /// nothing changed and `force` is off.
    pub fn encode(&self, w: &mut MsgWriter, from: &[u8], to: &[u8], force: bool, time: f64) -> bool {
        let size = to.len();
        let mut send = [false; MAX_FIELDS];
        let mut highest = None;
        for (i, f) in self.fields.iter().enumerate().take(MAX_FIELDS) {
            let Ok(off) = usize::try_from(f.offset) else { continue };
            if off >= size {
                continue;
            }
            let changed = match f.base() {
                dt::TIMEWINDOW_8 => (get_f32(from, off) * 100.0) as i32 != (get_f32(to, off) * 100.0) as i32,
                dt::TIMEWINDOW_BIG => (get_f32(from, off) * 1000.0) as i32 != (get_f32(to, off) * 1000.0) as i32,
                dt::STRING => {
                    let (a, b) = (&from[off..off + c_strlen(from, off)], &to[off..off + c_strlen(to, off)]);
                    !a.eq_ignore_ascii_case(b)
                }
                base => from.get(off..off + width(base)) != to.get(off..off + width(base)),
            };
            if changed {
                send[i] = true;
                highest = Some(i);
            }
        }
        if highest.is_none() && !force {
            return false;
        }
        let nbytes = highest.map_or(0, |h| (h >> 3) + 1);
        w.write_bits(nbytes as u32, 3);
        for b in 0..nbytes {
            let byte = (0..8).fold(0u32, |acc, k| acc | (u32::from(send[b * 8 + k]) << k));
            w.write_bits(byte, 8);
        }
        for (i, f) in self.fields.iter().enumerate().take(MAX_FIELDS) {
            if send[i] {
                encode_field(w, f, to, f.offset as usize, time);
            }
        }
        true
    }

    /// The float and angle fields of `image` as the wire carries them (encoded and decoded
    /// back); the other bytes stay.
    pub fn quantize(&self, image: &mut [u8]) {
        for (f, off) in self.wire_fields(image.len(), true) {
            let q = wire_value(f, image, off);
            image[off..off + 4].copy_from_slice(&q.to_le_bytes());
        }
    }

    /// The float fields where `predicted` is not what the wire brought (`server`, decoded):
    /// neither the same bytes nor a value the wire carries as them.
    pub fn mismatches(&self, server: &[u8], predicted: &[u8]) -> Vec<&str> {
        self.wire_fields(server.len().min(predicted.len()), false)
            .filter(|&(f, off)| server[off..off + 4] != predicted[off..off + 4] && wire_value(f, predicted, off).to_le_bytes() != server[off..off + 4])
            .map(|(f, _)| f.name.as_str())
            .collect()
    }

    /// Not in the original: each float field of `predicted` the wire carries as exactly the
    /// value `seed` holds (the server's, decoded) replaces it. The server's own value lies within
    /// the wire's precision of both, so the prediction's full-precision value goes on where the
    /// wire's rounding would start the next prediction off by up to one step.
    pub fn refine(&self, seed: &mut [u8], predicted: &[u8]) {
        for (f, off) in self.wire_fields(seed.len().min(predicted.len()), false) {
            if seed[off..off + 4] != predicted[off..off + 4] && wire_value(f, predicted, off).to_le_bytes() == seed[off..off + 4] {
                seed[off..off + 4].copy_from_slice(&predicted[off..off + 4]);
            }
        }
    }

    /// The float (and with `angles` the angle) fields inside a record of `len` bytes.
    fn wire_fields(&self, len: usize, angles: bool) -> impl Iterator<Item = (&DeltaField, usize)> {
        self.fields.iter().take(MAX_FIELDS).filter_map(move |f| {
            let off = usize::try_from(f.offset).ok()?;
            (off + 4 <= len && (f.base() == dt::FLOAT || angles && f.base() == dt::ANGLE)).then_some((f, off))
        })
    }
}

fn copy_field(from: &[u8], to: &mut [u8], off: usize, base: u32) {
    if base == dt::STRING {
        let len = (c_strlen(from, off) + 1).min(to.len() - off);
        to[off..off + len].copy_from_slice(&from[off..off + len]);
        return;
    }
    let w = width(base);
    if off + w <= to.len() {
        to[off..off + w].copy_from_slice(&from[off..off + w]);
    }
}

fn decode_field(r: &mut MsgReader, f: &DeltaField, to: &mut [u8], off: usize, time: f64) {
    let (pre, post, bits) = (f.pre, f.post, f.bits);
    let scale_int = |v: i32, unsigned_conv: bool| -> i32 {
        let mut v = v;
        if !near_one(pre) {
            v = if unsigned_conv { ((v as u32) as f64 / f64::from(pre)) as i64 as i32 } else { (v as f32 / pre) as i32 };
        }
        if !near_one(post) {
            v = if unsigned_conv { ((v as u32) as f64 * f64::from(post)) as i64 as i32 } else { (v as f32 * post) as i32 };
        }
        v
    };
    match f.base() {
        dt::BYTE => {
            let v = if f.signed() { i32::from(r.read_sbitlong(bits) as i8) } else { i32::from(r.read_bits(bits) as u8) };
            put(to, off, &[scale_int(v, false) as u8]);
        }
        dt::SHORT => {
            if off + 2 > to.len() {
                return;
            }
            let v = if f.signed() { i32::from(r.read_sbitlong(bits) as i16) } else { i32::from(r.read_bits(bits) as u16) };
            put(to, off, &(scale_int(v, false) as u16).to_le_bytes());
        }
        dt::FLOAT => {
            let mut x = if f.signed() { r.read_sbitlong(bits) as f32 } else { r.read_bits(bits) as f32 };
            if !near_one(pre) {
                x /= pre;
            }
            if !near_one(post) {
                x *= post;
            }
            put(to, off, &x.to_le_bytes());
        }
        dt::INTEGER => {
            let v = if f.signed() {
                scale_int(r.read_sbitlong(bits), true)
            } else {
                let raw = r.read_bits(bits);
                let mut v = raw as i32;
                if !near_one(pre) {
                    v = (raw as f32 / pre) as i32;
                }
                if !near_one(post) {
                    v = (v as u32 as f32 * post) as i32;
                }
                v
            };
            put(to, off, &v.to_le_bytes());
        }
        dt::ANGLE => put(to, off, &r.read_bit_angle(bits).to_le_bytes()),
        dt::TIMEWINDOW_8 => {
            let d = r.read_sbitlong(8);
            let x = (((time * 100.0) as i32) as f32 - d as f32) / 100.0;
            put(to, off, &x.to_le_bytes());
        }
        dt::TIMEWINDOW_BIG => {
            let d = r.read_sbitlong(bits);
            let mut x = (f64::from(pre) * time) as f32 - d as f32;
            if !near_one(pre) {
                x /= pre;
            }
            put(to, off, &x.to_le_bytes());
        }
        dt::STRING => {
            let mut k = off;
            loop {
                let c = r.read_bits(8) as u8;
                if k >= to.len() {
                    if let Some(last) = to.last_mut() {
                        *last = 0;
                    }
                    break;
                }
                to[k] = c;
                k += 1;
                if c == 0 || r.bad() {
                    break;
                }
            }
        }
        other => log::warn!("delta field {}: unparseable type {other:#x}", f.name),
    }
}

fn encode_field(w: &mut MsgWriter, f: &DeltaField, src: &[u8], off: usize, time: f64) {
    let (pre, bits, signed) = (f.pre, f.bits, f.signed());
    match f.base() {
        dt::BYTE => {
            let raw = src[off];
            if signed {
                w.write_sbitlong(i32::from(((raw as i8) as f32 * pre) as i32 as i8), bits);
            } else {
                w.write_bits(u32::from((f32::from(raw) * pre) as i32 as u8), bits);
            }
        }
        dt::SHORT => {
            let raw = u16::from_le_bytes(get(src, off));
            if signed {
                w.write_sbitlong(i32::from(((raw as i16) as f32 * pre) as i32 as i16), bits);
            } else {
                w.write_bits(u32::from((f32::from(raw) * pre) as i32 as u16), bits);
            }
        }
        dt::FLOAT => {
            let v = (get_f32(src, off) * pre) as i32;
            if signed { w.write_sbitlong(v, bits) } else { w.write_bits(v as u32, bits) }
        }
        dt::INTEGER => {
            let raw = get_i32(src, off);
            let v = if near_one(pre) {
                raw
            } else if signed {
                (raw as f32 * pre) as i32
            } else {
                (raw as u32 as f32 * pre) as i32
            };
            if signed { w.write_sbitlong(v, bits) } else { w.write_bits(v as u32, bits) }
        }
        dt::ANGLE => w.write_bit_angle(get_f32(src, off), bits),
        dt::TIMEWINDOW_8 => {
            w.write_sbitlong((time * 100.0) as i32 - (get_f32(src, off) * 100.0) as i32, 8);
        }
        dt::TIMEWINDOW_BIG => {
            w.write_sbitlong((f64::from(pre) * time) as i32 - (get_f32(src, off) * pre) as i32, bits);
        }
        dt::STRING => {
            for &c in &src[off..off + c_strlen(src, off)] {
                w.write_bits(u32::from(c), 8);
            }
            w.write_bits(0, 8);
        }
        _ => {}
    }
}

/// A float or angle field's value after the wire: what `encode_field` then `decode_field` make
/// of it, without the bit stream.
fn wire_value(f: &DeltaField, src: &[u8], off: usize) -> f32 {
    let (pre, post, bits) = (f.pre, f.post, f.bits);
    let v = get_f32(src, off);
    if f.base() == dt::ANGLE {
        let mask = if bits >= 32 { u32::MAX } else { (1u32 << bits) - 1 };
        let k = ((v % 360.0) * (1u64 << bits) as f32) as i32 / 360;
        return (k as u32 & mask) as f32 * (360.0 / (1u64 << bits) as f32);
    }
    // `MSG_WriteBits` saturates what does not fit; `MSG_WriteSBitLong` clamps, then writes the
    // magnitude in `bits - 1` bits.
    let saturate = |x: u32, n: u32| if n < 32 && x >= 1 << n { (1u32 << n) - 1 } else { x };
    let raw = (v * pre) as i32;
    let mut x = if f.signed() {
        let clamped = if bits < 32 { i64::from(raw).clamp(1 - (1i64 << (bits - 1)), (1i64 << (bits - 1)) - 1) as i32 } else { raw };
        let magnitude = saturate(clamped.unsigned_abs(), bits.saturating_sub(1)) as i32;
        (if clamped < 0 { magnitude.wrapping_neg() } else { magnitude }) as f32
    } else {
        saturate(raw as u32, bits) as f32
    };
    if !near_one(pre) {
        x /= pre;
    }
    if !near_one(post) {
        x *= post;
    }
    x
}

/// `g_MetaDelta`: how `svc_deltadescription` encodes each `delta_description_t`.
fn meta() -> Delta {
    let field = |kind, name: &str, offset, bits, pre| DeltaField {
        kind,
        name: name.to_owned(),
        offset,
        size: 1,
        bits,
        pre,
        post: 1.0,
        recv: Default::default(),
    };
    Delta {
        name: "g_MetaDelta".to_owned(),
        fields: vec![
            field(dt::INTEGER, "fieldType", dd::FIELD_TYPE as i32, 32, 1.0),
            field(dt::STRING, "fieldName", dd::FIELD_NAME as i32, 1, 1.0),
            field(dt::INTEGER, "fieldOffset", dd::FIELD_OFFSET as i32, 16, 1.0),
            field(dt::INTEGER, "fieldSize", dd::FIELD_SIZE as i32, 8, 1.0),
            field(dt::INTEGER, "significant_bits", dd::SIGNIFICANT_BITS as i32, 8, 1.0),
            field(dt::FLOAT, "premultiply", dd::PREMULTIPLY as i32, 32, 4000.0),
            field(dt::FLOAT, "postmultiply", dd::POSTMULTIPLY as i32, 32, 4000.0),
        ],
    }
}

/// Parses the bit-stream part of `svc_deltadescription` (after the name string).
pub fn read_description(r: &mut MsgReader, name: String) -> Delta {
    let meta = meta();
    let zero = [0u8; size::DELTA_DESCRIPTION];
    r.start_bits();
    let count = r.read_bits(16) as usize;
    let mut fields = Vec::with_capacity(count.min(MAX_FIELDS * 4));
    for _ in 0..count {
        if r.bad() {
            break;
        }
        let mut raw = [0u8; size::DELTA_DESCRIPTION];
        meta.decode(r, &zero, &mut raw, 0.0);
        let name_end = raw[dd::FIELD_NAME..dd::FIELD_NAME + dd::FIELD_NAME_LEN].iter().position(|&b| b == 0).unwrap_or(dd::FIELD_NAME_LEN);
        fields.push(DeltaField {
            kind: get_i32(&raw, dd::FIELD_TYPE) as u32,
            name: String::from_utf8_lossy(&raw[dd::FIELD_NAME..dd::FIELD_NAME + name_end]).into_owned(),
            offset: get_i32(&raw, dd::FIELD_OFFSET),
            size: i32::from(i16::from_le_bytes(get(&raw, dd::FIELD_SIZE))),
            bits: get_i32(&raw, dd::SIGNIFICANT_BITS) as u32,
            pre: get_f32(&raw, dd::PREMULTIPLY),
            post: get_f32(&raw, dd::POSTMULTIPLY),
            recv: Default::default(),
        });
    }
    r.end_bits();
    Delta { name, fields }
}

/// Encodes a description the way the server does (used by tests and tools).
pub fn write_description(w: &mut MsgWriter, delta: &Delta) {
    let meta = meta();
    let zero = [0u8; size::DELTA_DESCRIPTION];
    w.write_string(&delta.name);
    w.start_bits();
    w.write_bits(delta.fields.len() as u32, 16);
    for f in &delta.fields {
        let mut raw = [0u8; size::DELTA_DESCRIPTION];
        let mut put = |at: usize, v: &[u8]| raw[at..at + v.len()].copy_from_slice(v);
        put(dd::FIELD_TYPE, &(f.kind as i32).to_le_bytes());
        let n = f.name.len().min(dd::FIELD_NAME_LEN - 1);
        put(dd::FIELD_NAME, &f.name.as_bytes()[..n]);
        put(dd::FIELD_OFFSET, &f.offset.to_le_bytes());
        put(dd::FIELD_SIZE, &f.size.to_le_bytes());
        put(dd::SIGNIFICANT_BITS, &(f.bits as i32).to_le_bytes());
        put(dd::PREMULTIPLY, &f.pre.to_le_bytes());
        put(dd::POSTMULTIPLY, &f.post.to_le_bytes());
        meta.encode(w, &zero, &raw, true, 0.0);
    }
    w.end_bits();
}

#[cfg(test)]
mod tests {
    use super::*;
    use gs_common::layout::usercmd as uc;

    fn field(kind: u32, name: &str, offset: usize, bits: u32, pre: f32) -> DeltaField {
        DeltaField { kind, name: name.into(), offset: offset as i32, size: 1, bits, pre, post: 1.0, recv: Default::default() }
    }

    /// CS delta.lst `usercmd_t` in description order.
    fn usercmd_delta() -> Delta {
        Delta {
            name: names::USERCMD.into(),
            fields: vec![
                field(dt::SHORT, "lerp_msec", uc::LERP_MSEC, 9, 1.0),
                field(dt::BYTE, "msec", uc::MSEC, 8, 1.0),
                field(dt::ANGLE, "viewangles[1]", uc::VIEWANGLES + 4, 16, 1.0),
                field(dt::ANGLE, "viewangles[0]", uc::VIEWANGLES, 16, 1.0),
                field(dt::SHORT, "buttons", uc::BUTTONS, 16, 1.0),
                field(dt::FLOAT | dt::SIGNED, "forwardmove", uc::FORWARDMOVE, 12, 1.0),
                field(dt::BYTE, "lightlevel", uc::LIGHTLEVEL, 8, 1.0),
                field(dt::FLOAT | dt::SIGNED, "sidemove", uc::SIDEMOVE, 12, 1.0),
                field(dt::FLOAT | dt::SIGNED, "upmove", uc::UPMOVE, 12, 1.0),
                field(dt::BYTE, "impulse", uc::IMPULSE, 8, 1.0),
                field(dt::ANGLE, "viewangles[2]", uc::VIEWANGLES + 8, 16, 1.0),
                field(dt::INTEGER, "impact_index", uc::IMPACT_INDEX, 6, 1.0),
                field(dt::FLOAT | dt::SIGNED, "impact_position[0]", uc::IMPACT_POSITION, 16, 8.0),
            ],
        }
    }

    #[test]
    fn description_round_trips_through_meta_delta() {
        let d = usercmd_delta();
        let mut w = MsgWriter::new();
        write_description(&mut w, &d);
        let mut r = MsgReader::new(w.as_bytes());
        let name = r.read_string();
        let parsed = read_description(&mut r, name);
        assert!(!r.bad() && r.at_end());
        assert_eq!(parsed, d);
    }

    #[test]
    fn usercmd_round_trip_and_unchanged_fields_copy() {
        let d = usercmd_delta();
        let mut cmd = [0u8; size::USERCMD];
        cmd[uc::MSEC] = 16;
        cmd[uc::VIEWANGLES + 4..uc::VIEWANGLES + 8].copy_from_slice(&90.0f32.to_le_bytes()); // yaw
        cmd[uc::FORWARDMOVE..uc::FORWARDMOVE + 4].copy_from_slice(&(-250.0f32).to_le_bytes());
        cmd[uc::BUTTONS..uc::BUTTONS + 2].copy_from_slice(&0x0401u16.to_le_bytes());
        cmd[uc::IMPACT_POSITION..uc::IMPACT_POSITION + 4].copy_from_slice(&12.5f32.to_le_bytes());
        let zero = [0u8; size::USERCMD];
        let mut w = MsgWriter::new();
        w.start_bits();
        assert!(d.encode(&mut w, &zero, &cmd, true, 0.0));
        w.end_bits();
        let mut r = MsgReader::new(w.as_bytes());
        let mut out = [0u8; size::USERCMD];
        r.start_bits();
        d.decode(&mut r, &zero, &mut out, 0.0);
        r.end_bits();
        assert!(!r.bad() && r.at_end());
        assert_eq!(out, cmd);
    }

    #[test]
    fn no_change_writes_nothing_unless_forced() {
        let d = usercmd_delta();
        let cmd = [0u8; size::USERCMD];
        let mut w = MsgWriter::new();
        assert!(!d.encode(&mut w, &cmd, &cmd, false, 0.0));
        assert!(w.is_empty());
        assert!(d.encode(&mut w, &cmd, &cmd, true, 0.0));
        w.end_bits();
        assert_eq!(w.as_bytes(), &[0], "forced empty delta is a 3-bit zero mask length");
    }

    #[test]
    fn signed_integer_with_multiplier_decodes_through_unsigned() {
        // CS weapon_data_t.iuser1 has pre 128: -1 * 128 = -128 on the wire.
        let d = Delta { name: "w".into(), fields: vec![field(dt::INTEGER | dt::SIGNED, "iuser1", 0, 10, 128.0)] };
        let mut w = MsgWriter::new();
        w.write_bits(1, 3);
        w.write_bits(1, 8);
        w.write_sbitlong(-128, 10);
        w.end_bits();
        let mut r = MsgReader::new(w.as_bytes());
        let mut out = [0u8; 4];
        d.decode(&mut r, &[0; 4], &mut out, 0.0);
        let expected = ((-128i32 as u32) as f64 / 128.0) as i64 as i32;
        assert_eq!(i32::from_le_bytes(out), expected);
        assert_eq!(expected, 33554431);
    }

    #[test]
    fn timewindow_8_is_relative_to_server_time() {
        let d = Delta { name: "e".into(), fields: vec![field(dt::TIMEWINDOW_8, "animtime", 0, 8, 1.0)] };
        let mut w = MsgWriter::new();
        w.write_bits(1, 3);
        w.write_bits(1, 8);
        w.write_sbitlong(25, 8);
        w.end_bits();
        let mut r = MsgReader::new(w.as_bytes());
        let mut out = [0u8; 4];
        d.decode(&mut r, &[0; 4], &mut out, 10.0);
        assert_eq!(f32::from_le_bytes(out), 9.75);
    }

    /// `wire_value` is the bit stream's round trip, over signs, multipliers, widths and the
    /// saturation edges.
    #[test]
    fn wire_value_matches_the_bit_stream() {
        let kinds = [dt::FLOAT, dt::FLOAT | dt::SIGNED, dt::ANGLE];
        let mut values = vec![0.0f32, -0.0, 1.0, -1.0, 0.1, -0.1, 179.99, 180.01, 359.99, 360.0, -400.5, 4095.9, -4096.3, 1e6, -1e6];
        let mut x = 0.123_456_7f32;
        for _ in 0..400 {
            x = (x * 7919.37 + 0.618).rem_euclid(9000.0) - 4500.0;
            values.push(x);
        }
        for kind in kinds {
            for (bits, pre, post) in [(16u32, 8.0f32, 1.0f32), (21, 128.0, 1.0), (22, 1000.0, 1.0), (10, 4.0, 1.0), (14, 1.0, 1.0), (16, 10.0, 1.0), (12, 1.0, 1.0), (8, 0.5, 2.0), (1, 1.0, 1.0)] {
                let f = DeltaField { kind, name: "v".into(), offset: 0, size: 4, bits, pre, post, recv: Default::default() };
                for &v in &values {
                    let mut w = MsgWriter::new();
                    encode_field(&mut w, &f, &v.to_le_bytes(), 0, 0.0);
                    let mut r = MsgReader::new(w.as_bytes());
                    let mut out = [0u8; 4];
                    decode_field(&mut r, &f, &mut out, 0, 0.0);
                    assert_eq!(wire_value(&f, &v.to_le_bytes(), 0).to_bits(), f32::from_le_bytes(out).to_bits(), "kind {kind:#x} bits {bits} pre {pre} post {post} value {v}");
                }
            }
        }
    }

    /// A prediction the wire carries as the server's value is kept; one step off is not.
    #[test]
    fn refine_keeps_predictions_the_wire_cannot_tell_apart() {
        let d = Delta {
            name: "c".into(),
            fields: vec![field(dt::FLOAT | dt::SIGNED, "velocity[0]", 0, 16, 8.0), field(dt::FLOAT | dt::SIGNED, "velocity[1]", 4, 16, 8.0), field(dt::INTEGER, "flags", 8, 32, 1.0)],
        };
        let image = |a: f32, b: f32, flags: i32| [a.to_le_bytes(), b.to_le_bytes(), flags.to_le_bytes()].concat();
        // The server ran 250.37 and -12.06: the wire brings 250.25 and -12.0.
        let mut seed = image(250.25, -12.0, 0x200);
        let predicted = image(250.37, -12.2, 0x208);
        d.refine(&mut seed, &predicted);
        assert_eq!(seed, image(250.37, -12.0, 0x200), "velocity[1] -12.2 crosses a step; flags are not floats");
        assert_eq!(d.mismatches(&image(250.25, -12.0, 0x200), &predicted), ["velocity[1]"]);
    }
}
