//! Dynamic Distance Modifier (original `r_ddm.cpp`): EEL code maps the
//! distance from the centre (`d`, 0..1) to a new distance; pixels read from
//! that distance along their own direction (radial zoom per ring).
//!
//! The per-ring table is rebuilt every frame (`imax_d − 32` runs of the
//! code, the last 32 entries repeat); distances use the original's table
//! square root (`isqrt`).

#![expect(
    clippy::cast_precision_loss,
    clippy::needless_range_loop,
    clippy::explicit_counter_loop,
    reason = "a literal port: names, index loops and counters as in the original"
)]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{CodeLang, ParamKind, ParamPath, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared};
use rvs_eel::{Code, VarId, Vm};
use rvs_preset::text::{decode_win1252, encode_win1252};
use serde::{Deserialize, Serialize};

use crate::blend::{avg, blend4_mmx};
use crate::codec::Payload;
use crate::eel::{FrameHost, x86_int};

const SQ_TABLE: [u32; 256] = [
    0, 16, 22, 27, 32, 35, 39, 42, 45, 48, 50, 53, 55, 57, 59, 61, 64, 65, 67, 69, 71, 73, 75, 76,
    78, 80, 81, 83, 84, 86, 87, 89, 90, 91, 93, 94, 96, 97, 98, 99, 101, 102, 103, 104, 106, 107,
    108, 109, 110, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 128,
    128, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141, 142, 143, 144, 144, 145,
    146, 147, 148, 149, 150, 150, 151, 152, 153, 154, 155, 155, 156, 157, 158, 159, 160, 160, 161,
    162, 163, 163, 164, 165, 166, 167, 167, 168, 169, 170, 170, 171, 172, 173, 173, 174, 175, 176,
    176, 177, 178, 178, 179, 180, 181, 181, 182, 183, 183, 184, 185, 185, 186, 187, 187, 188, 189,
    189, 190, 191, 192, 192, 193, 193, 194, 195, 195, 196, 197, 197, 198, 199, 199, 200, 201, 201,
    202, 203, 203, 204, 204, 205, 206, 206, 207, 208, 208, 209, 209, 210, 211, 211, 212, 212, 213,
    214, 214, 215, 215, 216, 217, 217, 218, 218, 219, 219, 220, 221, 221, 222, 222, 223, 224, 224,
    225, 225, 226, 226, 227, 227, 228, 229, 229, 230, 230, 231, 231, 232, 232, 233, 234, 234, 235,
    235, 236, 236, 237, 237, 238, 238, 239, 240, 240, 241, 241, 242, 242, 243, 243, 244, 244, 245,
    245, 246, 246, 247, 247, 248, 248, 249, 249, 250, 250, 251, 251, 252, 252, 253, 253, 254, 254,
    255,
];

/// `isqrt` (`r_ddm.cpp:74`), literally (the branches below 0x100 are never
/// reached here: the loop keeps `n ≥ 256`).
fn isqrt(n: u32) -> u32 {
    let t = |i: u32| SQ_TABLE[(i as usize).min(255)];
    if n >= 0x1_0000 {
        if n >= 0x100_0000 {
            if n >= 0x1000_0000 {
                if n >= 0x4000_0000 {
                    t(n >> 24) << 8
                } else {
                    t(n >> 22) << 7
                }
            } else if n >= 0x400_0000 {
                t(n >> 20) << 6
            } else {
                t(n >> 18) << 5
            }
        } else if n >= 0x10_0000 {
            if n >= 0x40_0000 {
                t(n >> 16) << 4
            } else {
                t(n >> 14) << 3
            }
        } else if n >= 0x4_0000 {
            t(n >> 12) << 2
        } else {
            t(n >> 10) << 1
        }
    } else if n >= 0x100 {
        if n >= 0x1000 {
            if n >= 0x4000 {
                t(n >> 8)
            } else {
                t(n >> 6) >> 1
            }
        } else if n >= 0x400 {
            t(n >> 4) >> 2
        } else {
            t(n >> 2) >> 3
        }
    } else if n >= 0x10 {
        if n >= 0x40 { t(n) >> 4 } else { t(n << 2) << 5 }
    } else if n >= 0x4 {
        t(n >> 4) << 6
    } else {
        t(n >> 6) << 7
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DistanceModifierConfig {
    pub init: String,
    pub frame: String,
    pub beat: String,
    /// Per distance ring.
    pub distance: String,
    /// 50/50 with the frame.
    pub blend: bool,
    pub subpixel: bool,
}

impl Default for DistanceModifierConfig {
    fn default() -> Self {
        DistanceModifierConfig {
            init: "u=1;t=0".into(),
            frame: "t=t+u;t=min(100,t);t=max(0,t);u=if(equal(t,100),-1,u);u=if(equal(t,0),1,u)"
                .into(),
            beat: String::new(),
            distance: "d=d-sigmoid((t-50)/100,2)".into(),
            blend: false,
            subpixel: false,
        }
    }
}

const CODE: ParamKind = ParamKind::Text {
    code: Some(CodeLang::Eel2),
};
const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "init",
        label: "Init",
        help: None,
        kind: CODE,
        group: None,
    },
    ParamSpec {
        key: "frame",
        label: "Frame",
        help: None,
        kind: CODE,
        group: None,
    },
    ParamSpec {
        key: "beat",
        label: "Beat",
        help: None,
        kind: CODE,
        group: None,
    },
    ParamSpec {
        key: "distance",
        label: "Distance",
        help: None,
        kind: CODE,
        group: None,
    },
    ParamSpec {
        key: "blend",
        label: "Blend",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "subpixel",
        label: "Bilinear Filtering",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
];
rvs_core::impl_params_via_serde!(DistanceModifierConfig, SCHEMA);

impl DistanceModifierConfig {
    /// `load_config`: distance, frame, beat, init code (new format, or two
    /// 512-byte halves each read if present), blend, subpixel.
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut p = Payload::new(data);
        let mut c = Self::default();
        if data.first() == Some(&1) {
            [c.distance, c.frame, c.beat, c.init] = p.code_blocks();
        } else {
            let cut =
                |s: &[u8]| decode_win1252(s.iter().position(|&b| b == 0).map_or(s, |k| &s[..k]));
            if let Some(b) = p.bytes(512) {
                (c.distance, c.frame) = (cut(&b[..256]), cut(&b[256..]));
            }
            if let Some(b) = p.bytes(512) {
                (c.beat, c.init) = (cut(&b[..256]), cut(&b[256..]));
            }
        }
        if let Some(v) = p.i32() {
            c.blend = v != 0;
        }
        if let Some(v) = p.i32() {
            c.subpixel = v != 0;
        }
        c
    }
}

#[derive(Debug)]
pub struct DistanceModifier {
    vm: Vm,
    d: VarId,
    b: VarId,
    /// distance, frame, beat, init.
    code: [Code; 4],
    inited: bool,
}

impl DistanceModifier {
    fn compile(&mut self, c: &DistanceModifierConfig) {
        let src = [&c.distance, &c.frame, &c.beat, &c.init];
        self.code = src.map(|s| self.vm.compile(&encode_win1252(s)));
    }
}

#[derive(Debug, Clone)]
pub struct DdmFrame {
    tab: Vec<i32>,
    blend: bool,
    subpixel: bool,
}

impl Effect for DistanceModifier {
    type Config = DistanceModifierConfig;
    type Frame = DdmFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/dynamic-distance-modifier",
        group: Group::Trans,
        name: "Dynamic Distance Modifier",
        help: "Zooms each ring around the centre by code.",
        legacy: Some(LegacyId::Builtin(35)),
        reference: rvs_core::Reference::Original("r_ddm.cpp"),
        can_have_children: false,
    };

    fn new(c: &DistanceModifierConfig, _: &mut SetupCx<'_>) -> Self {
        let mut vm = Vm::new();
        let (d, b) = (vm.var("d"), vm.var("b"));
        let code = std::array::from_fn(|_| vm.compile(b""));
        let mut s = DistanceModifier {
            vm,
            d,
            b,
            code,
            inited: false,
        };
        s.compile(c);
        s
    }

    fn reconfigure(&mut self, c: &DistanceModifierConfig, _: &ParamPath, _: &mut SetupCx<'_>) {
        self.compile(c);
    }

    fn prepare(&mut self, c: &DistanceModifierConfig, cx: &mut FrameCx<'_>) -> Prepared<DdmFrame> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let (w, h) = (i64::from(cx.size.w), i64::from(cx.size.h));
        let max_d = (((w * w + h * h) / 4) as f64).sqrt();
        let imax_d = x86_int(max_d + 32.9).max(33);
        let vm = &mut self.vm;
        vm.set(self.b, if cx.beat { 1.0 } else { 0.0 });
        let mut host = FrameHost {
            audio: cx.audio,
            time: cx.time,
        };
        let globals = &mut *cx.globals;
        let [dist, frame, beat, init] = &self.code;
        if !init.is_empty() && !self.inited {
            vm.run(init, globals, &mut host);
            self.inited = true;
        }
        vm.run(frame, globals, &mut host);
        if cx.beat {
            vm.run(beat, globals, &mut host);
        }
        let n = usize::try_from(imax_d).unwrap_or(33);
        let mut tab = vec![0i32; n];
        if !dist.is_empty() {
            for x in 0..n - 32 {
                let xf = x as f64;
                vm.set(self.d, xf / (max_d - 1.0));
                vm.run(dist, globals, &mut host);
                tab[x] = x86_int(vm.get(self.d) * 256.0 * max_d / (xf + 1.0));
            }
            for x in n - 32..n {
                tab[x] = tab[x - 1];
            }
        }
        Prepared::Render(DdmFrame {
            tab,
            blend: c.blend,
            subpixel: c.subpixel,
        })
    }
}

impl Pixels<Cpu> for DistanceModifier {
    type State = ();
    fn create_state(_: &DistanceModifierConfig, _: &mut rvs_core::backend::CpuDevice) {}

    #[expect(
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap,
        reason = "frame sizes and fixed point as in the original"
    )]
    fn render((): &mut (), f: &DdmFrame, target: &mut CpuTarget<'_>) {
        let (w, h) = (target.size.w as i32, target.size.h as i32);
        if w < 2 || h < 2 {
            return;
        }
        let wu = w as usize;
        let (src, dst) = target.src_dst();
        let (w2, h2) = (w / 2, h / 2);
        let qd_of = |x2: i32| f.tab.get(isqrt(x2 as u32) as usize).copied().unwrap_or(0);
        let mut o = 0usize;
        for y in 0..h {
            let ty = y - h2;
            let mut x2 = w2 * w2 + w2 + ty * ty + 256;
            let mut dx2 = -2 * w2;
            let yysc = ty;
            let mut xxsc = -w2;
            for _ in 0..w {
                let qd = qd_of(x2);
                x2 += dx2;
                dx2 += 2;
                let xpart = qd.wrapping_mul(xxsc).wrapping_add(128);
                let ypart = qd.wrapping_mul(yysc).wrapping_add(128);
                let mut ow = w2 + (xpart >> 8);
                let mut oh = h2 + (ypart >> 8);
                xxsc += 1;
                let moved = if f.subpixel {
                    if ow < 0 {
                        ow = 0;
                    } else if ow >= w - 1 {
                        ow = w - 2;
                    }
                    if oh < 0 {
                        oh = 0;
                    } else if oh >= h - 1 {
                        oh = h - 2;
                    }
                    let (fx, fy) = ((xpart & 0xff) as u32, (ypart & 0xff) as u32);
                    blend4_mmx(src, (ow + oh * w) as usize, wu, fx, fy)
                } else {
                    src[(ow.clamp(0, w - 1) + oh.clamp(0, h - 1) * w) as usize]
                };
                dst[o] = if f.blend { avg(moved, src[o]) } else { moved };
                o += 1;
            }
        }
        target.swap();
    }
}

#[cfg(test)]
mod tests {
    use super::isqrt;

    #[test]
    fn table_square_root() {
        // A table approximation: 10 000 gives 99, as in the original.
        assert_eq!([isqrt(256), isqrt(10_000), isqrt(1 << 20)], [16, 99, 1024]);
    }
}
