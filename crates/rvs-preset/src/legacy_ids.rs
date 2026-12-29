//! Legacy effect id → rvs effect key.
//!
//! Bootstrap table until `rvs-effects` registers `EffectInfo::legacy` for
//! every effect; then this file shrinks to the alias list. Keys follow
//! `wiki/effects/README.md`. Sources: `vis_avs/avs/vis_avs/e_*.h`
//! (`legacy_id`, `legacy_ape_id`) and `KNOWN_BUILTIN_APES` in
//! grandchild's avs-preset-depends.

use crate::legacy::{EFFECT_LIST_ID, LegacyEffectId};

/// How the id was recognised.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Match {
    /// The id vis_avs uses.
    Native,
    /// An old APE name of an effect that later became built-in. vis_avs
    /// loads these as Unknown; rvs maps them.
    Alias,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KnownEffect {
    pub key: &'static str,
    pub name: &'static str,
    pub how: Match,
}

const BUILTIN: &[(i32, &str, &str)] = &[
    (EFFECT_LIST_ID, "meta/effect-list", "Effect List"),
    (0, "render/simple", "Simple"),
    (1, "render/dot-plane", "Dot Plane"),
    (2, "render/oscilloscope-star", "Oscilloscope Star"),
    (3, "trans/fadeout", "Fadeout"),
    (4, "trans/blitter-feedback", "Blitter Feedback"),
    (5, "render/on-beat-clear", "On Beat Clear"),
    (6, "trans/blur", "Blur"),
    (7, "render/bass-spin", "Bass Spin"),
    (8, "render/moving-particle", "Moving Particle"),
    (9, "trans/roto-blitter", "Roto Blitter"),
    (10, "render/svp", "SVP"),
    (11, "trans/colorfade", "Colorfade"),
    (12, "trans/color-clip", "Color Clip"),
    (13, "render/rotating-stars", "Rotating Stars"),
    (14, "render/ring", "Ring"),
    (15, "trans/movement", "Movement"),
    (16, "trans/scatter", "Scatter"),
    (17, "render/dot-grid", "Dot Grid"),
    (18, "misc/buffer-save", "Buffer Save"),
    (19, "render/dot-fountain", "Dot Fountain"),
    (20, "trans/water", "Water"),
    (21, "misc/comment", "Comment"),
    (22, "trans/brightness", "Brightness"),
    (23, "trans/interleave", "Interleave"),
    (24, "trans/grain", "Grain"),
    (25, "render/clear-screen", "Clear Screen"),
    (26, "trans/mirror", "Mirror"),
    (27, "render/starfield", "Starfield"),
    (28, "render/text", "Text"),
    (29, "trans/bump", "Bump"),
    (30, "trans/mosaic", "Mosaic"),
    (31, "trans/water-bump", "Water Bump"),
    (32, "render/video", "Video"),
    (33, "misc/custom-bpm", "Custom BPM"),
    (34, "render/picture", "Picture"),
    (
        35,
        "trans/dynamic-distance-modifier",
        "Dynamic Distance Modifier",
    ),
    (36, "render/superscope", "SuperScope"),
    (37, "trans/invert", "Invert"),
    (38, "trans/unique-tone", "Unique Tone"),
    (39, "render/timescope", "Timescope"),
    (40, "misc/set-render-mode", "Set Render Mode"),
    (41, "trans/interferences", "Interferences"),
    (42, "trans/dynamic-shift", "Dynamic Shift"),
    (43, "trans/dynamic-movement", "Dynamic Movement"),
    (44, "trans/fast-brightness", "Fast Brightness"),
    (45, "trans/color-modifier", "Color Modifier"),
];

const APE: &[(&[u8], &str, &str)] = &[
    (b"Acko.net: Texer II", "render/texer-ii", "Texer II"),
    (b"Channel Shift", "trans/channel-shift", "Channel Shift"),
    (b"Color Map", "trans/color-map", "Color Map"),
    (
        b"Color Reduction",
        "trans/color-reduction",
        "Color Reduction",
    ),
    (
        b"Holden03: Convolution Filter",
        "trans/convolution",
        "Convolution Filter",
    ),
    (b"Holden04: Video Delay", "trans/video-delay", "Video Delay"),
    (b"Holden05: Multi Delay", "trans/multi-delay", "Multi Delay"),
    (
        b"Jheriko: Global",
        "misc/global-variables",
        "Global Variables",
    ),
    (
        b"Jheriko : MULTIFILTER",
        "trans/multi-filter",
        "Multi Filter",
    ),
    (
        b"Misc: AVSTrans Automation",
        "misc/avs-trans",
        "AVS Trans Automation",
    ),
    (b"Multiplier", "trans/multiplier", "Multiplier"),
    (b"Picture II", "render/picture-ii", "Picture II"),
    (b"Render: Triangle", "render/triangle", "Triangle"),
    (b"Texer", "trans/texer", "Texer"),
    (b"Trans: Normalise", "trans/normalise", "Normalise"),
    (
        b"VFX FRAMERATE LIMITER",
        "misc/framerate-limiter",
        "Framerate Limiter",
    ),
    (
        b"Virtual Effect: Addborders",
        "render/add-borders",
        "Add Borders",
    ),
];

/// Old APE names of built-in effects (avs-preset-depends `KNOWN_BUILTIN_APES`).
const APE_ALIAS: &[(&[u8], i32)] = &[
    (b"Nullsoft MIRROR v1", 26),
    (b"Nullsoft Picture Rendering v1", 34),
    (b"Winamp AVIAPE v1", 32),
    (b"Winamp Brightness APE v1", 22),
    (b"Winamp Bump v1", 29),
    (b"Winamp ClearScreen APE v1", 25),
    (b"Winamp Grain APE v1", 24),
    (b"Winamp Interf APE v1", 41),
    (b"Winamp Interleave APE v1", 23),
    (b"Winamp Mosaic v1", 30),
    (b"Winamp Starfield v1", 27),
    (b"Winamp Text v1", 28),
];

fn builtin(id: i32, how: Match) -> Option<KnownEffect> {
    BUILTIN
        .iter()
        .find(|(n, ..)| *n == id)
        .map(|&(_, key, name)| KnownEffect { key, name, how })
}

/// Every legacy effect rvs knows by name: built-ins (by index), then APEs
/// (by id string), as `(id, key, name)`.
pub fn known() -> impl Iterator<Item = (String, &'static str, &'static str)> {
    let builtins = BUILTIN
        .iter()
        .map(|&(n, key, name)| (format!("builtin {n}"), key, name));
    let apes = APE
        .iter()
        .map(|&(id, key, name)| (format!("APE `{}`", String::from_utf8_lossy(id)), key, name));
    builtins.chain(apes)
}

/// Look up an effect id. `None` means unknown to vis_avs and to rvs.
pub fn lookup(id: &LegacyEffectId) -> Option<KnownEffect> {
    match id {
        LegacyEffectId::Builtin(n) => builtin(*n, Match::Native),
        LegacyEffectId::Ape { id, .. } => {
            let name = id.name();
            APE.iter()
                .find(|(ape, ..)| *ape == name)
                .map(|&(_, key, n)| KnownEffect {
                    key,
                    name: n,
                    how: Match::Native,
                })
                .or_else(|| {
                    let &(_, n) = APE_ALIAS.iter().find(|(ape, _)| *ape == name)?;
                    builtin(n, Match::Alias)
                })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::legacy::{APE_ID_LEN, ApeId};

    fn ape(name: &[u8]) -> LegacyEffectId {
        let mut id = [0; APE_ID_LEN];
        id[..name.len()].copy_from_slice(name);
        LegacyEffectId::Ape {
            number: 0x4000,
            id: ApeId(id),
        }
    }

    #[test]
    fn lookups() {
        assert_eq!(
            lookup(&LegacyEffectId::Builtin(43)).unwrap().key,
            "trans/dynamic-movement"
        );
        assert_eq!(lookup(&ape(b"Color Map")).unwrap().how, Match::Native);
        let alias = lookup(&ape(b"Winamp Mosaic v1")).unwrap();
        assert_eq!((alias.key, alias.how), ("trans/mosaic", Match::Alias));
        assert_eq!(lookup(&ape(b"FunkyFX FyrewurX v1")), None);
        assert_eq!(lookup(&LegacyEffectId::Builtin(46)), None);
    }

    #[test]
    fn keys_are_unique() {
        let mut keys: Vec<_> = BUILTIN
            .iter()
            .map(|e| e.1)
            .chain(APE.iter().map(|e| e.1))
            .collect();
        let n = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), n);
    }
}
