//! The legacy binary `.avs` container: header, effect records, nested lists.
//!
//! ```text
//!  file   = magic(24) clear(u8) record*
//!  magic  = "Nullsoft AVS Preset 0.1\x1a" | "… 0.2\x1a"
//!  record = id(i32 LE) [ape_id(32) if id >= 0x4000] len(u32 LE) payload(len)
//!
//!  Effect List payload (id −2):
//!    mode0(u8) [mode0|0x80 → mode1..4(u8) ext(i32 × ≤8)] record*
//!    first child may be the pseudo-APE "AVS 2.8+ Effect List Config"
//!    → folded into the list header (init/frame code), not a child
//! ```
//!
//! Only the container is decoded here. Effect payloads stay raw bytes, so
//! every file round-trips and unknown effects survive. Strings are raw
//! Windows-1252 bytes; decoding happens later.
//!
//! The reader follows vis_avs literally, including its leniency: a record
//! that runs past the end of its parent ends that parent without an error
//! (`vis_avs/avs/vis_avs/e_root.cpp:110`, `e_effectlist.cpp:669`). Each such
//! stop is reported as a [`LegacyWarning`] so tools can count them.

use std::fmt;

/// `DLLRENDERBASE`: ids at or above this are APEs followed by a 32-byte id
/// string. In practice the number is a stack address of the old AVS process.
pub const APE_ID_THRESHOLD: i32 = 0x4000;

/// Length of the APE id string field.
pub const APE_ID_LEN: usize = 32;

/// Legacy id of the Effect List, the only container.
pub const EFFECT_LIST_ID: i32 = -2;

/// APE id under which AVS 2.81+ saves an Effect List's code section.
pub const EFFECT_LIST_CONFIG_APE_ID: &[u8] = b"AVS 2.8+ Effect List Config";

const MAGIC_PREFIX: &[u8] = b"Nullsoft AVS Preset 0.";
const MAGIC_LEN: usize = MAGIC_PREFIX.len() + 2;

/// Nesting limit. Legit presets nest a handful of levels; this only stops
/// crafted files from overflowing the stack.
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyVersion {
    V01,
    V02,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LegacyError {
    #[error("file too short for a legacy preset ({0} bytes)")]
    TooShort(usize),
    #[error("not a legacy AVS preset (bad magic)")]
    BadMagic,
}

/// A place where the reader stopped early, as vis_avs would. Offsets are
/// absolute file positions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyWarning {
    /// A record header or payload ran past its parent; the parent ends here.
    Truncated { offset: usize },
    /// An Effect List's mode bytes or extended header were cut off.
    ListHeaderTruncated { offset: usize },
    /// Nesting deeper than [`MAX_DEPTH`]; the list's children were skipped.
    TooDeep { offset: usize },
}

/// The 32-byte APE id field, kept verbatim (bytes after the first NUL are
/// usually zero, but not always).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ApeId(pub [u8; APE_ID_LEN]);

impl ApeId {
    /// The id up to the first NUL, which is what AVS compares.
    pub fn name(&self) -> &[u8] {
        let end = self.0.iter().position(|&b| b == 0).unwrap_or(APE_ID_LEN);
        &self.0[..end]
    }
}

impl fmt::Display for ApeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&String::from_utf8_lossy(self.name()))
    }
}

impl fmt::Debug for ApeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ApeId({self:?})", self = self.to_string())
    }
}

/// How a record names its effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LegacyEffectId {
    Builtin(i32),
    /// `number` is the (meaningless) value that was ≥ [`APE_ID_THRESHOLD`];
    /// kept for byte-exact round trips.
    Ape {
        number: i32,
        id: ApeId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyPreset {
    pub version: LegacyVersion,
    /// Root "clear every frame" byte (vis_avs keeps it as a raw byte).
    pub clear_every_frame: u8,
    pub effects: Vec<LegacyNode>,
    pub warnings: Vec<LegacyWarning>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyNode {
    pub id: LegacyEffectId,
    pub body: LegacyBody,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LegacyBody {
    List(LegacyList),
    /// Effect-specific config bytes, decoded later by the effect.
    Payload(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyList {
    pub header: ListHeader,
    pub children: Vec<LegacyNode>,
}

/// Effect List settings (`vis_avs/avs/vis_avs/e_effectlist.cpp:669`).
/// Blend modes are stored as vis_avs interprets them (output already
/// un-flipped).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListHeader {
    pub clear_every_frame: bool,
    pub enabled: bool,
    pub input_blend_mode: u8,
    pub output_blend_mode: u8,
    pub input_blend_adjustable: i32,
    pub output_blend_adjustable: i32,
    pub input_blend_buffer: i32,
    pub output_blend_buffer: i32,
    pub input_blend_buffer_invert: i32,
    pub output_blend_buffer_invert: i32,
    pub on_beat: i32,
    pub on_beat_frames: i32,
    /// Present for AVS 2.81+ lists that saved a code section.
    pub code: Option<ListCode>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListCode {
    pub use_code: u32,
    pub init: Vec<u8>,
    pub frame: Vec<u8>,
}

/// Parse a whole `.avs` file.
pub fn parse(file: &[u8]) -> Result<LegacyPreset, LegacyError> {
    // vis_avs/avs/vis_avs/instance.cpp:203 — requires at least 3 bytes after the magic.
    if file.len() <= MAGIC_LEN + 2 {
        return Err(LegacyError::TooShort(file.len()));
    }
    if !file.starts_with(MAGIC_PREFIX) || file[MAGIC_LEN - 1] != 0x1a {
        return Err(LegacyError::BadMagic);
    }
    let version = match file[MAGIC_LEN - 2] {
        b'1' => LegacyVersion::V01,
        b'2' => LegacyVersion::V02,
        _ => return Err(LegacyError::BadMagic),
    };
    let mut r = Reader {
        buf: file,
        warnings: Vec::new(),
    };
    let clear_every_frame = file[MAGIC_LEN];
    let effects = r.records(MAGIC_LEN + 1, file.len(), 0, None);
    Ok(LegacyPreset {
        version,
        clear_every_frame,
        effects,
        warnings: r.warnings,
    })
}

struct Reader<'a> {
    buf: &'a [u8],
    warnings: Vec<LegacyWarning>,
}

impl Reader<'_> {
    fn i32_at(&self, pos: usize, end: usize) -> Option<i32> {
        let bytes = self.buf.get(pos..pos + 4).filter(|_| pos + 4 <= end)?;
        Some(i32::from_le_bytes(bytes.try_into().ok()?))
    }

    /// Records in `pos..end`. With `list` set, an "AVS 2.8+ Effect List
    /// Config" record is folded into that header instead of becoming a child.
    fn records(
        &mut self,
        mut pos: usize,
        end: usize,
        depth: usize,
        mut list: Option<&mut ListHeader>,
    ) -> Vec<LegacyNode> {
        let mut nodes = Vec::new();
        while pos < end {
            let Some(number) = self.i32_at(pos, end) else {
                self.warnings.push(LegacyWarning::Truncated { offset: pos });
                break;
            };
            pos += 4;
            let id = if number >= APE_ID_THRESHOLD {
                let Some(bytes) = self
                    .buf
                    .get(pos..pos + APE_ID_LEN)
                    .filter(|_| pos + APE_ID_LEN <= end)
                else {
                    self.warnings.push(LegacyWarning::Truncated { offset: pos });
                    break;
                };
                pos += APE_ID_LEN;
                let mut id = [0; APE_ID_LEN];
                id.copy_from_slice(bytes);
                LegacyEffectId::Ape {
                    number,
                    id: ApeId(id),
                }
            } else {
                LegacyEffectId::Builtin(number)
            };
            // Negative lengths are rejected like oversized ones.
            let len = self.i32_at(pos, end).and_then(|l| usize::try_from(l).ok());
            let Some(len) = len.filter(|&l| pos + 4 + l <= end) else {
                self.warnings.push(LegacyWarning::Truncated { offset: pos });
                break;
            };
            pos += 4;
            let payload = pos..pos + len;
            pos += len;

            match (&id, list.as_deref_mut()) {
                (LegacyEffectId::Ape { id: ape, .. }, Some(header))
                    if ape.name() == EFFECT_LIST_CONFIG_APE_ID =>
                {
                    header.code = Some(self.list_code(payload));
                }
                _ => {
                    let body = if id == LegacyEffectId::Builtin(EFFECT_LIST_ID) {
                        LegacyBody::List(self.list(payload, depth + 1))
                    } else {
                        LegacyBody::Payload(self.buf[payload].to_vec())
                    };
                    nodes.push(LegacyNode { id, body });
                }
            }
        }
        nodes
    }

    /// `vis_avs/avs/vis_avs/e_effectlist.cpp:669`
    fn list(&mut self, range: std::ops::Range<usize>, depth: usize) -> LegacyList {
        let start = range.start;
        let end = range.end;
        let mut header = ListHeader {
            enabled: true,
            ..ListHeader::default()
        };
        let mut pos = start;
        let mut first = 0u8;
        if pos < end {
            first = self.buf[pos];
            pos += 1;
            header.clear_every_frame = first & 0b01 != 0;
            header.enabled = first & 0b10 == 0;
        }
        let mut mode = [0u8; 4];
        let mut ext = 5;
        if first & 0x80 != 0 {
            if pos + 4 > end {
                self.warnings
                    .push(LegacyWarning::ListHeaderTruncated { offset: pos });
                return LegacyList {
                    header,
                    children: Vec::new(),
                };
            }
            mode[0] = (first & !0x80) | self.buf[pos];
            mode[1..4].copy_from_slice(&self.buf[pos + 1..pos + 4]);
            pos += 4;
            ext = usize::from(mode[3]) + 5;
        }
        header.input_blend_mode = mode[1] & 0b11_1111;
        // The output mode is saved with its low bit flipped.
        header.output_blend_mode = (mode[2] & 0b11_1111) ^ 1;

        // Up to 8 ints while inside `ext`. AVS 2.81 saves size 36 but writes
        // 5 + 32 bytes, so `ext` overshoots by 4; vis_avs compensates on the
        // last two fields only.
        if ext > 5 {
            let mut ints = [0i32; 8];
            let mut truncated = false;
            for (i, slot) in ints.iter_mut().enumerate() {
                let slack = if i < 6 { 0 } else { 4 };
                if pos - start + slack >= ext {
                    break;
                }
                let Some(v) = self.i32_at(pos, end) else {
                    truncated = true;
                    break;
                };
                *slot = v;
                pos += 4;
            }
            [
                header.input_blend_adjustable,
                header.output_blend_adjustable,
                header.input_blend_buffer,
                header.output_blend_buffer,
                header.input_blend_buffer_invert,
                header.output_blend_buffer_invert,
                header.on_beat,
                header.on_beat_frames,
            ] = ints;
            if truncated {
                self.warnings
                    .push(LegacyWarning::ListHeaderTruncated { offset: pos });
                return LegacyList {
                    header,
                    children: Vec::new(),
                };
            }
        }

        if depth > MAX_DEPTH {
            self.warnings.push(LegacyWarning::TooDeep { offset: pos });
            return LegacyList {
                header,
                children: Vec::new(),
            };
        }
        let allow_code = ext > 5;
        let children = if allow_code {
            self.records(pos, end, depth, Some(&mut header))
        } else {
            self.records(pos, end, depth, None)
        };
        LegacyList { header, children }
    }

    /// `use_code(u32) init(sized string) frame(sized string)`, all bounded by
    /// the record (`Effect::string_load_legacy`, `vis_avs/avs/vis_avs/effect.cpp:208`).
    fn list_code(&self, range: std::ops::Range<usize>) -> ListCode {
        let mut code = ListCode::default();
        let mut pos = range.start;
        if let Some(v) = self.i32_at(pos, range.end) {
            code.use_code = v as u32;
            pos += 4;
        }
        pos = self.sized_string(pos, range.end, &mut code.init);
        self.sized_string(pos, range.end, &mut code.frame);
        code
    }

    /// Length-prefixed string; cut at the first NUL (older saves include it).
    fn sized_string(&self, pos: usize, end: usize, out: &mut Vec<u8>) -> usize {
        let Some(size) = self.i32_at(pos, end) else {
            return pos;
        };
        let size = size as u32 as usize;
        let pos = pos + 4;
        if size > 0 && end - pos >= size {
            let s = &self.buf[pos..pos + size];
            let s = s.iter().position(|&b| b == 0).map_or(s, |n| &s[..n]);
            out.extend_from_slice(s);
            pos + size
        } else {
            pos
        }
    }
}

/// Depth-first walk over every node, with its nesting depth (0 = top level).
pub fn walk<'a>(nodes: &'a [LegacyNode], f: &mut impl FnMut(&'a LegacyNode, usize)) {
    fn go<'a>(nodes: &'a [LegacyNode], depth: usize, f: &mut impl FnMut(&'a LegacyNode, usize)) {
        for node in nodes {
            f(node, depth);
            if let LegacyBody::List(list) = &node.body {
                go(&list.children, depth + 1, f);
            }
        }
    }
    go(nodes, 0, f);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: i32, payload: &[u8]) -> Vec<u8> {
        let mut v = id.to_le_bytes().to_vec();
        v.extend((payload.len() as u32).to_le_bytes());
        v.extend(payload);
        v
    }

    fn ape_record(name: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut v = 0x0012_f000_i32.to_le_bytes().to_vec();
        let mut id = [0u8; APE_ID_LEN];
        id[..name.len()].copy_from_slice(name);
        v.extend(id);
        v.extend((payload.len() as u32).to_le_bytes());
        v.extend(payload);
        v
    }

    fn file(records: &[Vec<u8>]) -> Vec<u8> {
        let mut v = b"Nullsoft AVS Preset 0.2\x1a".to_vec();
        v.push(1);
        for r in records {
            v.extend(r);
        }
        v
    }

    /// An AVS 2.81 list header: mode bytes + 36-byte extension.
    fn list_header(input: u8, output_saved: u8) -> Vec<u8> {
        let mut v = vec![0x80, 0, input, output_saved, 36];
        for i in 0..8i32 {
            v.extend((i + 10).to_le_bytes());
        }
        v
    }

    #[test]
    fn rejects_bad_magic() {
        assert_eq!(
            parse(b"Nullsoft AVS Preset 0.3\x1a\x00\x00\x00"),
            Err(LegacyError::BadMagic)
        );
        assert_eq!(parse(b"short"), Err(LegacyError::TooShort(5)));
    }

    #[test]
    fn flat_builtin_and_ape() {
        let f = file(&[record(36, b"abc"), ape_record(b"Color Map", &[9; 4])]);
        let p = parse(&f).unwrap();
        assert_eq!(p.version, LegacyVersion::V02);
        assert_eq!(p.clear_every_frame, 1);
        assert_eq!(p.warnings, []);
        assert_eq!(p.effects.len(), 2);
        assert_eq!(p.effects[0].id, LegacyEffectId::Builtin(36));
        assert_eq!(p.effects[0].body, LegacyBody::Payload(b"abc".to_vec()));
        let LegacyEffectId::Ape { id, .. } = p.effects[1].id else {
            panic!()
        };
        assert_eq!(id.name(), b"Color Map");
    }

    #[test]
    fn nested_list_with_code_section() {
        let mut code = 1u32.to_le_bytes().to_vec();
        code.extend(4u32.to_le_bytes());
        code.extend(b"a=1\0");
        code.extend(0u32.to_le_bytes());
        let mut list = list_header(3, 0);
        list.extend(ape_record(EFFECT_LIST_CONFIG_APE_ID, &code));
        list.extend(record(6, &[0; 8]));
        let f = file(&[record(EFFECT_LIST_ID, &list), record(3, &[])]);
        let p = parse(&f).unwrap();
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
        assert_eq!(p.effects.len(), 2);
        let LegacyBody::List(l) = &p.effects[0].body else {
            panic!()
        };
        assert_eq!(l.header.input_blend_mode, 3);
        assert_eq!(l.header.output_blend_mode, 1);
        assert_eq!(l.header.input_blend_adjustable, 10);
        assert_eq!(l.header.on_beat_frames, 17);
        let code = l.header.code.as_ref().unwrap();
        assert_eq!(
            (code.use_code, code.init.as_slice(), code.frame.as_slice()),
            (1, &b"a=1"[..], &b""[..])
        );
        assert_eq!(l.children.len(), 1, "code section is not a child");
        assert_eq!(l.children[0].id, LegacyEffectId::Builtin(6));
    }

    #[test]
    fn truncated_record_keeps_what_came_before() {
        let mut f = file(&[record(3, &[1, 2])]);
        f.extend(36i32.to_le_bytes());
        f.extend(100u32.to_le_bytes());
        f.extend([0; 10]);
        let p = parse(&f).unwrap();
        assert_eq!(p.effects.len(), 1);
        assert!(matches!(p.warnings[..], [LegacyWarning::Truncated { .. }]));
    }

    #[test]
    fn ancient_list_without_extension() {
        // mode byte without 0x80: no mode bytes, no extension, children follow.
        let mut list = vec![0b01];
        list.extend(record(25, &[0; 4]));
        let p = parse(&file(&[record(EFFECT_LIST_ID, &list)])).unwrap();
        let LegacyBody::List(l) = &p.effects[0].body else {
            panic!()
        };
        assert!(l.header.clear_every_frame);
        assert_eq!(l.header.output_blend_mode, 1);
        assert_eq!(l.children.len(), 1);
    }
}
