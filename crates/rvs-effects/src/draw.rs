//! Line drawing as the original AVS does it (`linedraw.cpp`, `line()`):
//! a Bresenham variant with thickness, used by every line-drawing effect.
//!
//! Traits kept on purpose (bit-exact with the original):
//!
//! * the end point is **exclusive** (the last pixel isn't drawn);
//! * thickness `lw` (1..=255) extends across the minor axis, starting `lw/2`
//!   before the line;
//! * vertical and horizontal lines take their own clipped fast paths (the
//!   vertical one never reaches the last row when clipped against it);
//! * every pixel goes through the line blend mode (`BLEND_LINE`).

use rvs_core::{BlendMode, Px};

use crate::blend::line_blend;

/// The target of a draw call: a frame and the blend mode for its pixels.
#[derive(Debug)]
pub struct Canvas<'a> {
    pub fb: &'a mut [Px],
    pub width: i32,
    pub height: i32,
    pub mode: BlendMode,
}

impl Canvas<'_> {
    #[inline]
    fn plot(&mut self, x: i32, y: i32, color: Px) {
        // Callers clip; the check only guards against arithmetic slips.
        if let Ok(i) = usize::try_from(y * self.width + x)
            && let Some(p) = self.fb.get_mut(i)
        {
            *p = line_blend(self.mode, *p, color);
        }
    }

    /// `line(fb, x1, y1, x2, y2, width, height, color, lw)`.
    #[expect(
        clippy::too_many_lines,
        reason = "one function, names as in the original"
    )]
    pub fn line(&mut self, mut x1: i32, mut y1: i32, mut x2: i32, mut y2: i32, color: Px, lw: i32) {
        let (width, height) = (self.width, self.height);
        let dy = (y2 - y1).abs();
        let dx = (x2 - x1).abs();
        let mut lw = lw.clamp(1, 255);
        let lw2 = lw / 2;

        if dx == 0 {
            // Vertical: rows min(y)..min(max(y), height−1), exclusive.
            x1 -= lw2;
            if x1 + lw >= 0 && x1 < width {
                let d = y1.min(y2).max(0);
                let ye = y1.max(y2).min(height - 1);
                if x1 < 0 {
                    lw += x1;
                    x1 = 0;
                }
                if x1 + lw >= width {
                    lw = width - x1;
                }
                if lw > 0 {
                    for y in d..ye {
                        for x in x1..x1 + lw {
                            self.plot(x, y, color);
                        }
                    }
                }
            }
            return;
        }
        if y1 == y2 {
            // Horizontal: columns min(x)..min(max(x), width−1), exclusive.
            y1 -= lw2;
            if y1 + lw >= 0 && y1 < height {
                let d = x1.min(x2).max(0);
                let xe = x1.max(x2).min(width - 1);
                if y1 < 0 {
                    lw += y1;
                    y1 = 0;
                }
                if y1 + lw >= height {
                    lw = height - y1;
                }
                for y in y1..y1 + lw.max(0) {
                    for x in d..xe {
                        self.plot(x, y, color);
                    }
                }
            }
            return;
        }
        if dy <= dx {
            // x major: one column of `lw` pixels per x.
            if x2 < x1 {
                std::mem::swap(&mut x1, &mut x2);
                std::mem::swap(&mut y1, &mut y2);
            }
            let yincr = if y2 > y1 { 1 } else { -1 };
            y1 -= lw2;
            let mut d = dy + dy - dx;
            let e_incr = dy + dy;
            let ne_incr = d - dx;
            if x2 >= 0 && x1 < width {
                if x1 < 0 {
                    let mut v = yincr * -x1;
                    v = v * dy / dx;
                    y1 += v;
                    x1 = 0;
                }
                x2 = x2.min(width);
                while x1 < x2 {
                    for y in y1.max(0)..(y1 + lw).min(height) {
                        self.plot(x1, y, color);
                    }
                    if d < 0 {
                        d += e_incr;
                    } else {
                        d += ne_incr;
                        y1 += yincr;
                    }
                    x1 += 1;
                }
            }
        } else {
            // y major: one row of `lw` pixels per y.
            if y2 < y1 {
                std::mem::swap(&mut x1, &mut x2);
                std::mem::swap(&mut y1, &mut y2);
            }
            let xincr = if x2 > x1 { 1 } else { -1 };
            let mut d = dx + dx - dy;
            let e_incr = dx + dx;
            let ne_incr = d - dy;
            x1 -= lw2;
            if y2 >= 0 && y1 < height {
                if y1 < 0 {
                    let mut v = xincr * -y1;
                    v = v * dx / dy;
                    x1 += v;
                    y1 = 0;
                }
                y2 = y2.min(height);
                while y1 < y2 {
                    for x in x1.max(0)..(x1 + lw).min(width) {
                        self.plot(x, y1, color);
                    }
                    if d < 0 {
                        d += e_incr;
                    } else {
                        d += ne_incr;
                        x1 += xincr;
                    }
                    y1 += 1;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draw on a w×h black canvas and return it as rows of '#' / '.'.
    fn draw(w: i32, h: i32, f: impl FnOnce(&mut Canvas<'_>)) -> Vec<String> {
        let mut fb = vec![Px(0); (w * h) as usize];
        f(&mut Canvas {
            fb: &mut fb,
            width: w,
            height: h,
            mode: BlendMode::Replace,
        });
        fb.chunks(w as usize)
            .map(|r| r.iter().map(|p| if p.0 != 0 { '#' } else { '.' }).collect())
            .collect()
    }

    #[test]
    fn end_point_is_exclusive() {
        assert_eq!(draw(6, 1, |c| c.line(1, 0, 4, 0, Px(1), 1)), [".###.."]);
        assert_eq!(
            draw(1, 4, |c| c.line(0, 0, 0, 3, Px(1), 1)),
            ["#", "#", "#", "."]
        );
    }

    #[test]
    fn diagonal_and_thickness() {
        assert_eq!(
            draw(4, 4, |c| c.line(0, 0, 4, 4, Px(1), 1)),
            ["#...", ".#..", "..#.", "...#"]
        );
        // Width 3 spreads across the minor axis, starting lw/2 = 1 above.
        assert_eq!(
            draw(5, 3, |c| c.line(0, 1, 4, 1, Px(1), 3)),
            ["####.", "####.", "####."]
        );
    }

    #[test]
    fn clipping() {
        // A shallow line entering from the left: the original jumps to x = 0 at
        // y = 0 + 4·2/8 = 1 without adjusting its error term.
        assert_eq!(
            draw(4, 2, |c| c.line(-4, 0, 4, 2, Px(1), 1)),
            ["....", "##.."]
        );
        // Fully outside: nothing.
        assert_eq!(
            draw(3, 3, |c| c.line(5, 5, 9, 7, Px(1), 1)),
            ["...", "...", "..."]
        );
    }

    #[test]
    fn blends_with_the_line_mode() {
        let mut fb = vec![Px(0x0010_1010); 2];
        Canvas {
            fb: &mut fb,
            width: 2,
            height: 1,
            mode: BlendMode::Additive,
        }
        .line(0, 0, 2, 0, Px(0x0001_0101), 1);
        assert_eq!((fb[0].0, fb[1].0), (0x0011_1111, 0x0010_1010));
    }
}
