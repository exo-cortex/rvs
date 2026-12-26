//! Pixels and images in the legacy AVS layout.

use crate::types::{ColorIntensity, PxRaw, ScreenCoordinate};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// One framebuffer pixel, bit-identical to AVS' `pixel_rgb0_8`: `0x00RRGGBB`.
///
/// In memory (little endian) this is `B, G, R, 0` — the same bytes as a
/// `Bgra8Unorm` texel, and the same bits as an `r32uint` texel. Keeping this
/// layout everywhere lets the GPU exact path and the CPU reference compare
/// frames with `==`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(transparent)]
pub struct Px(pub PxRaw);

impl Px {
    pub const BLACK: Px = Px(0);

    #[inline]
    pub const fn new(r: ColorIntensity, g: ColorIntensity, b: ColorIntensity) -> Px {
        Px(((r as PxRaw) << 16) | ((g as PxRaw) << 8) | b as PxRaw)
    }
    #[inline]
    pub const fn r(self) -> ColorIntensity {
        (self.0 >> 16) as u8
    }
    #[inline]
    pub const fn g(self) -> ColorIntensity {
        (self.0 >> 8) as u8
    }
    #[inline]
    pub const fn b(self) -> ColorIntensity {
        self.0 as u8
    }
    /// The colour bits only; AVS ignores (and sometimes dirties) the top byte.
    #[inline]
    #[must_use]
    pub const fn rgb(self) -> Px {
        Px(self.0 & 0x00ff_ffff)
    }
}

impl fmt::Debug for Px {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Px(#{:06x})", self.0 & 0x00ff_ffff)
    }
}

/// A colour *setting* (as opposed to a framebuffer pixel). Serialises as
/// `"#rrggbb"`, matching the vis_avs JSON preset format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rgb {
    pub r: ColorIntensity,
    pub g: ColorIntensity,
    pub b: ColorIntensity,
}

impl From<Rgb> for Px {
    fn from(c: Rgb) -> Px {
        Px::new(c.r, c.g, c.b)
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

#[derive(Debug, thiserror::Error)]
#[error("expected a colour like \"#ff8800\", got {0:?}")]
pub struct ParseRgbError(String);

impl FromStr for Rgb {
    type Err = ParseRgbError;
    fn from_str(s: &str) -> Result<Rgb, ParseRgbError> {
        let err = || ParseRgbError(s.to_owned());
        let hex = s.strip_prefix('#').ok_or_else(err)?;
        if hex.len() != 6 {
            return Err(err());
        }
        let v = u32::from_str_radix(hex, 16).map_err(|_| err())?;
        let p = Px(v);
        Ok(Rgb {
            r: p.r(),
            g: p.g(),
            b: p.b(),
        })
    }
}

impl Serialize for Rgb {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Rgb, D::Error> {
        let s = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Size {
    pub w: ScreenCoordinate,
    pub h: ScreenCoordinate,
}

impl Size {
    pub const fn area(self) -> usize {
        self.w as usize * self.h as usize
    }
}

/// An owned CPU image (framebuffer, global buffer, decoded picture).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub size: Size,
    pub data: Vec<Px>,
}

impl Image {
    pub fn new(size: Size) -> Image {
        Image {
            size,
            data: vec![Px::BLACK; size.area()],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_roundtrips_through_json() {
        let c: Rgb = serde_json::from_str("\"#ff8800\"").unwrap();
        assert_eq!(Px::from(c), Px(0x00ff_8800));
        assert_eq!(serde_json::to_string(&c).unwrap(), "\"#ff8800\"");
    }
}
