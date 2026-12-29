//! Reading legacy effect payloads (the per-effect `load_legacy` layouts).

use rvs_preset::text::decode_win1252;

/// A cursor over one effect's payload, lenient like vis_avs: reads past the
/// end yield `None` / empty strings instead of failing.
#[derive(Debug)]
pub struct Payload<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Payload<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Payload { data, pos: 0 }
    }

    /// `GET_INT()` if at least 4 bytes are left (`len - pos >= 4`).
    pub fn i32(&mut self) -> Option<i32> {
        let bytes = self.data.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        Some(i32::from_le_bytes(bytes.try_into().ok()?))
    }

    /// `GET_FLOAT` (Starfield, Interferences): the int's bits as an f32.
    pub fn f32(&mut self) -> Option<f32> {
        self.i32().map(|v| f32::from_bits(v.cast_unsigned()))
    }

    /// The next `n` bytes, if that many are left.
    pub fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let bytes = self.data.get(self.pos..self.pos + n)?;
        self.pos += n;
        Some(bytes)
    }

    /// Original `C_RBASE::load_string` (`rlib.cpp:43`): i32 size, then the
    /// bytes if at least `size` are left *after* the size field; cut at the
    /// first NUL (it's used as a C string).
    pub fn load_string(&mut self) -> String {
        let Some(size) = self.i32() else {
            return String::new();
        };
        let left = self.data.len().saturating_sub(self.pos);
        match usize::try_from(size) {
            Ok(n) if n > 0 && left >= n => {
                let s = self.bytes(n).unwrap_or_default();
                decode_win1252(s.iter().position(|&b| b == 0).map_or(s, |k| &s[..k]))
            }
            _ => String::new(),
        }
    }

    /// EEL code blocks as SuperScope, Dynamic Movement, Dynamic Shift, Color
    /// Modifier save them: byte 1, then `N` [`load_string`](Self::load_string)s;
    /// otherwise (older presets) `N` fixed 256-byte fields, each cut at NUL.
    pub fn code_blocks<const N: usize>(&mut self) -> [String; N] {
        let cut = |s: &[u8]| decode_win1252(s.iter().position(|&b| b == 0).map_or(s, |k| &s[..k]));
        if self.data.get(self.pos) == Some(&1) {
            self.pos += 1;
            std::array::from_fn(|_| self.load_string())
        } else if let Some(fields) = self.bytes(N * 256) {
            std::array::from_fn(|i| cut(&fields[i * 256..(i + 1) * 256]))
        } else {
            std::array::from_fn(|_| String::new())
        }
    }

    /// `Effect::string_load_legacy` (`vis_avs/avs/vis_avs/effect.cpp:208`):
    /// u32 length (counted against the bytes left *including* the length
    /// field), then the bytes, cut at the first NUL.
    pub fn sized_string(&mut self) -> String {
        let left = self.data.len().saturating_sub(self.pos);
        if left < 4 {
            return String::new();
        }
        let size = self.i32().map_or(0, |n| n.cast_unsigned() as usize);
        if size == 0 || left < size {
            return String::new();
        }
        let end = (self.pos + size).min(self.data.len());
        let s = &self.data[self.pos..end];
        self.pos += size;
        decode_win1252(s.iter().position(|&b| b == 0).map_or(s, |n| &s[..n]))
    }
}
