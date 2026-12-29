//! The original's 4×4 `float` matrices (`matrix.cpp`), row-major, used by the
//! 3D dot effects (Dot Fountain, Dot Plane).

#![expect(clippy::many_single_char_names, reason = "names as in the original")]

pub type Mat4 = [f32; 16];

/// `matrixRotate(m, axis, deg)`: axis 1 = x, 2 = y, 3 = z. (The original's
/// `3.141592653589f` rounds to the same `f32` as `PI`.)
pub fn rotate(axis: usize, deg: f32) -> Mat4 {
    let rad = deg * (std::f32::consts::PI / 180.0);
    let mut m = [0.0; 16];
    m[((axis - 1) << 2) + axis - 1] = 1.0;
    m[15] = 1.0;
    let m1 = axis % 3;
    let m2 = (m1 + 1) % 3;
    let (c, s) = (rad.cos(), rad.sin());
    m[(m1 << 2) + m1] = c;
    m[(m1 << 2) + m2] = s;
    m[(m2 << 2) + m2] = c;
    m[(m2 << 2) + m1] = -s;
    m
}

/// `matrixTranslate`.
pub fn translate(x: f32, y: f32, z: f32) -> Mat4 {
    let mut m = [0.0; 16];
    m[0] = 1.0;
    m[5] = 1.0;
    m[10] = 1.0;
    m[15] = 1.0;
    m[3] = x;
    m[7] = y;
    m[11] = z;
    m
}

/// `matrixMultiply(dest, src)`: `dest = src · dest`, same summation order.
pub fn multiply(dest: &mut Mat4, src: &Mat4) {
    let t = *dest;
    for i in (0..16).step_by(4) {
        for j in 0..4 {
            dest[i + j] = src[i] * t[j]
                + src[i + 1] * t[4 + j]
                + src[i + 2] * t[8 + j]
                + src[i + 3] * t[12 + j];
        }
    }
}

/// `matrixApply`.
pub fn apply(m: &Mat4, x: f32, y: f32, z: f32) -> (f32, f32, f32) {
    (
        x * m[0] + y * m[1] + z * m[2] + m[3],
        x * m[4] + y * m[5] + z * m[6] + m[7],
        x * m[8] + y * m[9] + z * m[10] + m[11],
    )
}

/// The camera both dot effects use: rotate `r` around y, tilt `angle` around
/// x, push back 400 and up 20.
pub fn dot_camera(r: f32, angle: f32) -> Mat4 {
    let mut m = rotate(2, r);
    multiply(&mut m, &rotate(1, angle));
    multiply(&mut m, &translate(0.0, -20.0, 400.0));
    m
}

/// Project with the original's `adj = min(w·440/640, h·440/480)` scale;
/// `None` behind the camera or off screen.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the original's (int) casts"
)]
#[expect(clippy::cast_precision_loss, reason = "frame sizes are small")]
pub fn project(m: &Mat4, p: (f32, f32, f32), w: i32, h: i32) -> Option<usize> {
    let adj = (w as f32 * 440.0 / 640.0).min(h as f32 * 440.0 / 480.0);
    let (x, y, z) = apply(m, p.0, p.1, p.2);
    let z = adj / z;
    if z <= 0.000_000_1 {
        return None;
    }
    let ix = (x * z) as i32 + w / 2;
    let iy = (y * z) as i32 + h / 2;
    ((0..w).contains(&ix) && (0..h).contains(&iy))
        .then(|| usize::try_from(iy * w + ix).unwrap_or(0))
}
