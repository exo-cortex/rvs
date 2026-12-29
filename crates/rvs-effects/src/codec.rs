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
