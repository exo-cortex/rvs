//! Files effects ask for (images, fonts), resolved for a preset.
//!
//! ```text
//! image("x.bmp") ─► <preset dir>/x.bmp (BMP or PNG) ─► else the built-in texture
//! font("Arial")  ─► the built-in font (Liberation Sans)
//! ```
//!
//! The built-ins come from `rvs/assets/` and are compiled in (see
//! `assets/README.md`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rvs_core::frame::{ResourceError, Resources};
use rvs_core::{Image, Px, Size};

const FONT: &[u8] = include_bytes!("../../../assets/fonts/LiberationSans-Regular.ttf");
const TEXTURE: &[u8] = include_bytes!("../../../assets/textures/dot-soft-21.bmp");

#[derive(Debug, Clone)]
pub struct Assets {
    preset_dir: Option<PathBuf>,
    font: Arc<[u8]>,
}

impl Assets {
    /// Only the built-ins.
    pub fn builtin() -> Self {
        Assets {
            preset_dir: None,
            font: Arc::from(FONT),
        }
    }

    /// Images are looked up next to `preset` first.
    pub fn for_preset(preset: &Path) -> Self {
        Assets {
            preset_dir: preset.parent().map(Path::to_path_buf),
            ..Self::builtin()
        }
    }

    /// The built-in texture (always decodes).
    pub fn default_texture() -> Image {
        decode(TEXTURE).unwrap_or_else(|_| Image {
            size: Size { w: 1, h: 1 },
            data: vec![Px(0xff_ffff)],
        })
    }
}

impl Resources for Assets {
    fn image(&self, name: &str) -> Result<Image, ResourceError> {
        // Preset paths use Windows separators.
        let rel: PathBuf = name.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
        if let Some(dir) = &self.preset_dir
            && !name.is_empty()
            && let Some(path) = find_case_insensitive(dir, &rel)
            && let Ok(bytes) = std::fs::read(path)
            && let Ok(img) = decode(&bytes)
        {
            return Ok(img);
        }
        Ok(Self::default_texture())
    }

    fn file(&self, name: &str) -> Result<Vec<u8>, ResourceError> {
        let rel: PathBuf = name.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
        self.preset_dir
            .as_ref()
            .and_then(|dir| find_case_insensitive(dir, &rel))
            .and_then(|p| std::fs::read(p).ok())
            .ok_or_else(|| ResourceError {
                name: name.into(),
                reason: "not found next to the preset".into(),
            })
    }

    fn font(&self, _name: &str) -> Result<Arc<[u8]>, ResourceError> {
        Ok(Arc::clone(&self.font))
    }
}

/// `dir/rel`, matching each path component case-insensitively when the
/// exact name doesn't exist (presets come from Windows).
fn find_case_insensitive(dir: &Path, rel: &Path) -> Option<PathBuf> {
    let exact = dir.join(rel);
    if exact.exists() {
        return Some(exact);
    }
    let mut cur = dir.to_path_buf();
    for part in rel.components() {
        let want = part.as_os_str().to_string_lossy().to_lowercase();
        let entry = std::fs::read_dir(&cur)
            .ok()?
            .flatten()
            .find(|e| e.file_name().to_string_lossy().to_lowercase() == want)?;
        cur = entry.path();
    }
    Some(cur)
}

/// BMP or PNG by signature.
pub fn decode(bytes: &[u8]) -> Result<Image, String> {
    if bytes.starts_with(b"BM") {
        decode_bmp(bytes)
    } else if bytes.starts_with(b"\x89PNG") {
        decode_png(bytes)
    } else {
        Err("not a BMP or PNG file".into())
    }
}

/// Uncompressed BMP (`BITMAPINFOHEADER` or later): 8-bit palettised,
/// 24- or 32-bit, bottom-up or top-down.
#[expect(
    clippy::many_single_char_names,
    reason = "file-format field names (b, w, h, x, y)"
)]
fn decode_bmp(b: &[u8]) -> Result<Image, String> {
    let u16_at = |o: usize| b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]]));
    let u32_at = |o: usize| {
        b.get(o..o + 4)
            .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    };
    let bad = || "truncated BMP".to_string();
    let offset = u32_at(10).ok_or_else(bad)? as usize;
    let header = u32_at(14).ok_or_else(bad)? as usize;
    let w = u32_at(18).ok_or_else(bad)?.cast_signed();
    let h = u32_at(22).ok_or_else(bad)?.cast_signed();
    let bpp = u16_at(28).ok_or_else(bad)?;
    let compression = u32_at(30).ok_or_else(bad)?;
    if w <= 0 || h == 0 || compression != 0 && compression != 3 {
        return Err(format!(
            "unsupported BMP ({w}×{h}, compression {compression})"
        ));
    }
    let (wu, hu) = (w.unsigned_abs() as usize, h.unsigned_abs() as usize);
    let stride = (wu * usize::from(bpp)).div_ceil(32) * 4;
    let palette = 14 + header;
    let mut data = vec![Px(0); wu * hu];
    for y in 0..hu {
        // Positive height: rows stored bottom-up.
        let src_row = if h > 0 { hu - 1 - y } else { y };
        let row = b
            .get(offset + src_row * stride..offset + src_row * stride + stride)
            .ok_or_else(bad)?;
        for x in 0..wu {
            let bgr = |o: usize| {
                u32::from(row[o]) | u32::from(row[o + 1]) << 8 | u32::from(row[o + 2]) << 16
            };
            data[y * wu + x] = Px(match bpp {
                24 => bgr(x * 3),
                32 => bgr(x * 4),
                8 => {
                    let i = palette + usize::from(row[x]) * 4;
                    let p = b.get(i..i + 3).ok_or_else(bad)?;
                    u32::from(p[0]) | u32::from(p[1]) << 8 | u32::from(p[2]) << 16
                }
                _ => return Err(format!("unsupported BMP depth {bpp}")),
            });
        }
    }
    Ok(Image {
        size: Size {
            w: w.unsigned_abs(),
            h: h.unsigned_abs(),
        },
        data,
    })
}

fn decode_png(bytes: &[u8]) -> Result<Image, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("PNG too large")?];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let channels = info.color_type.samples();
    let data = buf[..info.buffer_size()]
        .chunks(channels)
        .map(|p| {
            let (r, g, b) = if channels >= 3 {
                (p[0], p[1], p[2])
            } else {
                (p[0], p[0], p[0])
            };
            Px(u32::from(b) | u32::from(g) << 8 | u32::from(r) << 16)
        })
        .collect();
    Ok(Image {
        size: Size {
            w: info.width,
            h: info.height,
        },
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_texture_is_a_soft_dot() {
        let t = Assets::default_texture();
        assert_eq!((t.size.w, t.size.h), (21, 21));
        // Bright centre, black corner, grey (equal channels).
        let centre = t.data[10 * 21 + 10].0;
        assert!(centre & 0xff > 240 && centre == (centre & 0xff) * 0x01_0101);
        assert_eq!(t.data[0].0, 0);
    }

    #[test]
    fn missing_images_fall_back_and_fonts_resolve() {
        let a = Assets::for_preset(Path::new("/nonexistent/preset.avs"));
        assert_eq!(a.image("nope.bmp").unwrap().size.w, 21);
        assert!(a.font("Arial").unwrap().len() > 100_000);
    }
}
