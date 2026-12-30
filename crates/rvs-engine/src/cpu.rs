//! Running a preset tree on the CPU backend.
//!
//! ```text
//!  prepare (control, whole tree)              render (pixels, whole tree)
//!  ─────────────────────────────              ───────────────────────────
//!  root, and every list that runs:            root: [clear] → children
//!    local beat + RenderState::ZERO,          list Inline: children on the parent's buffers
//!    children, restore both                   list Own:    [resize/clear] → blend in →
//!  disabled effects are skipped; lists                     children on own buffer → blend out
//!    always run their control step
//! ```
//!
//! Follows the **original AVS 2.81** `C_RenderListClass::render` (`r_list.cpp`
//! in vis_avs' first commit), where the root is a list with `isroot` and
//! every effect checks its own enabled flag. vis_avs deviates (its `E_Root`
//! skips disabled children and ignores beat flags; its effects mostly don't
//! check `enabled`): see `wiki/effects/misc-meta.md`. In pre-init frames
//! only `prepare` runs.

use rvs_core::backend::CpuDevice;
use rvs_core::frame::{FrameCx, RenderState, SetupCx};
use rvs_core::{Cpu, CpuTarget, Effect, Prepared, Px, Size};
use rvs_effects::blend::list_blend;
use rvs_effects::meta::effect_list::{EffectList, EffectListConfig, ListFrame};
use rvs_effects::misc::avs_trans::{AvsTrans, AvsTransConfig};
use rvs_effects::misc::{
    buffer_save::BufferSave, comment::Comment, custom_bpm::CustomBpm,
    framerate_limiter::FramerateLimiter, global_variables::GlobalVariables,
    set_render_mode::SetRenderMode,
};
use rvs_effects::render::{
    add_borders::AddBorders, bass_spin::BassSpin, clear_screen::ClearScreen,
    dot_fountain::DotFountain, dot_grid::DotGrid, dot_plane::DotPlane,
    moving_particle::MovingParticle, on_beat_clear::OnBeatClear,
    oscilloscope_star::OscilloscopeStar, picture::Picture, picture2::Picture2, ring::Ring,
    rotating_stars::RotatingStars, simple::Simple, starfield::Starfield, superscope::Superscope,
    texer2::Texer2, text::Text, timescope::Timescope, triangle::Triangle,
};
use rvs_effects::trans::{
    blitter_feedback::BlitterFeedback, blur::Blur, brightness::Brightness, bump::Bump,
    channel_shift::ChannelShift, color_clip::ColorClip, color_map::ColorMap,
    color_modifier::ColorModifier, color_reduction::ColorReduction, colorfade::Colorfade,
    convolution::Convolution, distance_modifier::DistanceModifier,
    dynamic_movement::DynamicMovement, dynamic_shift::DynamicShift, fadeout::Fadeout,
    fast_brightness::FastBrightness, grain::Grain, interferences::Interferences,
    interleave::Interleave, invert::Invert, mirror::Mirror, mosaic::Mosaic, movement::Movement,
    multi_filter::MultiFilter, multiplier::Multiplier, normalise::Normalise,
    roto_blitter::RotoBlitter, scatter::Scatter, texer::Texer, unique_tone::UniqueTone,
    video_delay::VideoDelay, water::Water, water_bump::WaterBump,
};
use rvs_preset::{NodeDoc, PresetDoc};

use crate::{Node, Registry};

/// Every effect the CPU backend has so far (Effect List is built in).
pub fn registry() -> Registry<Cpu> {
    let mut r = Registry::default();
    r.describe(
        EffectList::INFO,
        <EffectListConfig as rvs_core::Params>::schema(),
    );
    r.register::<BufferSave>();
    r.register::<Comment>();
    r.register::<CustomBpm>();
    r.register::<SetRenderMode>();
    r.register::<ClearScreen>();
    r.register::<MovingParticle>();
    r.register::<Simple>();
    r.register::<Superscope>();
    r.register::<DynamicMovement>();
    r.register::<Movement>();
    r.register::<Brightness>();
    r.register::<ColorClip>();
    r.register::<Interleave>();
    r.register::<Colorfade>();
    r.register::<Mosaic>();
    r.register::<OnBeatClear>();
    r.register::<BlitterFeedback>();
    r.register::<RotoBlitter>();
    r.register::<Bump>();
    r.register::<Starfield>();
    r.register::<Interferences>();
    r.register::<DynamicShift>();
    r.register::<ColorModifier>();
    r.register::<DistanceModifier>();
    r.register::<Grain>();
    r.register::<Scatter>();
    r.register::<WaterBump>();
    r.register::<ColorMap>();
    r.register::<Convolution>();
    r.register::<Texer2>();
    r.register::<ChannelShift>();
    r.register::<Text>();
    r.register::<Multiplier>();
    r.register::<ColorReduction>();
    r.register::<AddBorders>();
    r.register::<VideoDelay>();
    r.register::<Picture>();
    r.register::<FramerateLimiter>();
    r.register::<MultiFilter>();
    r.register::<Texer>();
    r.register::<Triangle>();
    r.register::<AvsTrans>();
    r.register::<GlobalVariables>();
    r.register::<Normalise>();
    r.register::<Picture2>();
    r.register::<Ring>();
    r.register::<OscilloscopeStar>();
    r.register::<RotatingStars>();
    r.register::<DotGrid>();
    r.register::<DotFountain>();
    r.register::<DotPlane>();
    r.register::<Timescope>();
    r.register::<BassSpin>();
    r.register::<Blur>();
    r.register::<Fadeout>();
    r.register::<Invert>();
    r.register::<Mirror>();
    r.register::<FastBrightness>();
    r.register::<UniqueTone>();
    r.register::<Water>();
    r
}

#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    #[error("effects not available on the CPU backend: {0:?}")]
    Missing(Vec<String>),
    #[error("bad config for `{key}`: {error}")]
    Config {
        key: String,
        error: serde_json::Error,
    },
}

enum CpuNode {
    Effect {
        enabled: bool,
        node: Box<dyn Node<Cpu>>,
    },
    List(Box<ListNode>),
    /// Not ported yet: does nothing. Only in lenient builds.
    Missing {
        key: String,
    },
}

impl std::fmt::Debug for CpuNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CpuNode::Effect { node, .. } => write!(f, "Effect({})", node.key()),
            CpuNode::List(l) => f.debug_list().entries(&l.children).finish(),
            CpuNode::Missing { key, .. } => write!(f, "Missing({key})"),
        }
    }
}

struct ListNode {
    enabled: bool,
    config: EffectListConfig,
    control: EffectList,
    frame: Option<ListFrame>,
    /// `list_framebuffer`: empty when the list has none (disabled, Inline).
    buffer: Vec<Px>,
    buffer_size: Size,
    /// Second buffer for the children (vis_avs borrows the parent's `fbout`).
    scratch: Vec<Px>,
    children: Vec<CpuNode>,
}

/// A preset ready to run on the CPU.
#[derive(Debug)]
pub struct CpuTree {
    clear: bool,
    children: Vec<CpuNode>,
}

impl CpuTree {
    /// With `allow_missing`, effects the CPU backend doesn't have yet become
    /// no-ops (for porting progress); otherwise they are an error.
    pub fn build(
        doc: &PresetDoc,
        registry: &Registry<Cpu>,
        cx: &mut SetupCx<'_>,
        dev: &mut CpuDevice,
        allow_missing: bool,
    ) -> Result<Self, BuildError> {
        if !allow_missing {
            let missing = registry.missing(doc);
            let missing: Vec<String> = missing
                .into_iter()
                .filter(|k| *k != EffectList::INFO.key)
                .map(str::to_owned)
                .collect();
            if !missing.is_empty() {
                return Err(BuildError::Missing(missing));
            }
        }
        let translated = apply_avs_trans(doc, registry, cx);
        let doc = translated.as_ref().unwrap_or(doc);
        let children = build_nodes(&doc.nodes, registry, cx, dev)?;
        Ok(CpuTree {
            clear: doc.clear_every_frame,
            children,
        })
    }

    /// Keys of nodes that run as no-ops.
    pub fn missing(&self) -> Vec<&str> {
        fn walk<'t>(nodes: &'t [CpuNode], out: &mut Vec<&'t str>) {
            for n in nodes {
                match n {
                    CpuNode::Missing { key, .. } => out.push(key),
                    CpuNode::List(l) => walk(&l.children, out),
                    CpuNode::Effect { .. } => {}
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.children, &mut out);
        out
    }

    /// Control step for the whole tree (the root list's run minus pixels).
    pub fn prepare(&mut self, cx: &mut FrameCx<'_>) {
        prepare_children(&mut self.children, cx);
    }

    /// Pixel step; call after [`prepare`](CpuTree::prepare) for the same frame.
    pub fn render(&mut self, target: &mut CpuTarget<'_>) {
        if self.clear {
            target.front_mut().fill(Px::BLACK);
        }
        for child in &mut self.children {
            child.render(target);
        }
    }
}

/// Children of the root or of a running list: beat changes stay inside, the
/// render state starts at zero and is restored afterwards (`r_list.cpp`).
fn prepare_children(children: &mut [CpuNode], cx: &mut FrameCx<'_>) {
    let beat = cx.beat;
    let render = *cx.render;
    if !cx.preinit {
        *cx.render = RenderState::ZERO;
    }
    for child in children {
        child.prepare(cx);
    }
    cx.beat = beat;
    if !cx.preinit {
        *cx.render = render;
    }
}

/// AVS Trans Automation: with an enabled `misc/avs-trans` node, every EEL
/// code parameter of every effect is translated before compiling (vis_avs
/// `pre_compile_hook`). Global like there: on if any instance is enabled,
/// "first level" from the last one, the code of all instances as prefix.
/// Blocks starting with `//$notrans` stay as they are. `None`: no change.
fn apply_avs_trans(
    doc: &PresetDoc,
    registry: &Registry<Cpu>,
    cx: &SetupCx<'_>,
) -> Option<PresetDoc> {
    use rvs_preset::text::{decode_win1252, encode_win1252};
    fn collect(nodes: &[NodeDoc], out: &mut Vec<(bool, AvsTransConfig)>) {
        for n in nodes {
            if n.effect.0 == AvsTrans::INFO.key
                && let Ok(c) = serde_json::from_value::<AvsTransConfig>(n.config.clone())
            {
                out.push((n.enabled, c));
            }
            collect(&n.children, out);
        }
    }
    fn walk(nodes: &mut [NodeDoc], registry: &Registry<Cpu>, f: &dyn Fn(&str) -> Option<String>) {
        let list_keys = crate::code_keys(<EffectListConfig as rvs_core::Params>::schema());
        for n in nodes {
            let key = n.effect.0.clone();
            if key != AvsTrans::INFO.key {
                let keys: Vec<&str> = if key == EffectList::INFO.key {
                    list_keys.clone()
                } else {
                    registry.code_keys(&key).to_vec()
                };
                for k in keys {
                    if let Some(serde_json::Value::String(src)) = n.config.get(k)
                        && let Some(t) = f(src)
                    {
                        n.config[k] = serde_json::Value::String(t);
                    }
                }
            }
            walk(&mut n.children, registry, f);
        }
    }
    let mut instances = Vec::new();
    collect(&doc.nodes, &mut instances);
    if !instances.iter().any(|(enabled, _)| *enabled) {
        return None;
    }
    let first_level = instances
        .last()
        .is_some_and(|(_, c)| c.translate_first_level);
    let prefix: Vec<u8> = instances
        .iter()
        .flat_map(|(_, c)| [encode_win1252(&c.code), b"\r\n".to_vec()].concat())
        .collect();
    let include = |name: &[u8]| cx.resources.file(&decode_win1252(name)).ok();
    let translate = |src: &str| {
        let bytes = encode_win1252(src);
        (!bytes.starts_with(b"//$notrans")).then(|| {
            decode_win1252(&rvs_eel::avstrans::translate(
                &prefix,
                &bytes,
                first_level,
                &include,
            ))
        })
    };
    let mut out = doc.clone();
    walk(&mut out.nodes, registry, &translate);
    Some(out)
}

fn build_nodes(
    docs: &[NodeDoc],
    registry: &Registry<Cpu>,
    cx: &mut SetupCx<'_>,
    dev: &mut CpuDevice,
) -> Result<Vec<CpuNode>, BuildError> {
    let mut out = Vec::with_capacity(docs.len());
    for d in docs {
        let key = d.effect.0.as_str();
        let bad = |error| BuildError::Config {
            key: key.to_owned(),
            error,
        };
        let node = if key == EffectList::INFO.key {
            let config: EffectListConfig = serde_json::from_value(d.config.clone()).map_err(bad)?;
            CpuNode::List(Box::new(ListNode {
                enabled: d.enabled,
                control: EffectList::new(&config, cx),
                config,
                frame: None,
                buffer: Vec::new(),
                buffer_size: Size { w: 0, h: 0 },
                scratch: Vec::new(),
                children: build_nodes(&d.children, registry, cx, dev)?,
            }))
        } else {
            match registry.create(key, &d.config, cx, dev) {
                Some(node) => CpuNode::Effect {
                    enabled: d.enabled,
                    node: node.map_err(bad)?,
                },
                None => CpuNode::Missing {
                    key: key.to_owned(),
                },
            }
        };
        out.push(node);
    }
    Ok(out)
}

impl CpuNode {
    fn prepare(&mut self, cx: &mut FrameCx<'_>) {
        match self {
            CpuNode::Effect {
                enabled: true,
                node,
            } => {
                cx.enabled = true;
                node.prepare(cx);
            }
            CpuNode::List(l) => l.prepare(cx),
            // Original AVS effects return early when disabled.
            CpuNode::Effect { enabled: false, .. } | CpuNode::Missing { .. } => {}
        }
    }

    fn render(&mut self, target: &mut CpuTarget<'_>) {
        match self {
            CpuNode::Effect {
                enabled: true,
                node,
            } => node.render(target),
            CpuNode::List(l) => l.render(target),
            CpuNode::Effect { enabled: false, .. } | CpuNode::Missing { .. } => {}
        }
    }
}

impl ListNode {
    fn prepare(&mut self, cx: &mut FrameCx<'_>) {
        cx.enabled = self.enabled;
        self.frame = match self.control.prepare(&self.config, cx) {
            Prepared::Render(f) => Some(f),
            Prepared::Passthrough => None,
        };
        if !matches!(self.frame, Some(ListFrame::Own { .. })) {
            self.buffer = Vec::new(); // freed when disabled or Inline
        }
        if self.frame.is_some() {
            prepare_children(&mut self.children, cx);
        }
    }

    fn render(&mut self, target: &mut CpuTarget<'_>) {
        let Some(frame) = self.frame else { return };
        let ListFrame::Own {
            clear,
            input,
            output,
        } = frame
        else {
            for child in &mut self.children {
                child.render(target);
            }
            return;
        };
        let size = target.size;
        self.fit_buffer(size, clear);
        if clear {
            self.buffer.fill(Px::BLACK);
        }
        let width = size.w as usize;
        list_blend(
            input,
            target.front(),
            &mut self.buffer,
            width,
            &target.buffers[..],
        );

        self.scratch.resize(size.area(), Px::BLACK);
        let swapped = {
            let mut sub = CpuTarget::new(
                size,
                &mut self.buffer,
                &mut self.scratch,
                &mut *target.buffers,
            );
            for child in &mut self.children {
                child.render(&mut sub);
            }
            sub.swapped()
        };
        if swapped {
            self.buffer.copy_from_slice(&self.scratch);
        }
        let (front, buffers) = target.front_and_buffers();
        list_blend(output, &self.buffer, front, width, &buffers[..]);
    }

    /// Allocate or resize the list buffer (`e_effectlist.cpp:269`): a new
    /// buffer is black, unless an old one exists and the list doesn't clear,
    /// then it is resampled nearest-neighbour (`config_reuseonresize`, on by
    /// default).
    fn fit_buffer(&mut self, size: Size, clear: bool) {
        if !self.buffer.is_empty() && self.buffer_size == size {
            return;
        }
        let old = std::mem::take(&mut self.buffer);
        let (ow, oh) = (self.buffer_size.w as usize, self.buffer_size.h as usize);
        let (w, h) = (size.w as usize, size.h as usize);
        self.buffer = if old.is_empty() || ow == 0 || oh == 0 || clear || w == 0 || h == 0 {
            vec![Px::BLACK; size.area()]
        } else {
            let dx = (ow << 16) / w;
            let dy = (oh << 16) / h;
            let mut out = Vec::with_capacity(w * h);
            for y in 0..h {
                let row = ow * ((y * dy) >> 16);
                for x in 0..w {
                    out.push(old[row + ((x * dx) >> 16)]);
                }
            }
            out
        };
        self.buffer_size = size;
    }
}

/// Runs one preset frame by frame on the CPU, owning everything a frame
/// needs (buffers, globals, render state). For tools, tests and viewers;
/// the [`Engine`](crate::Engine) will own the same pieces later.
#[derive(Debug)]
pub struct CpuPlayer {
    tree: CpuTree,
    size: Size,
    front: Vec<Px>,
    back: Vec<Px>,
    buffers: [Option<rvs_core::Image>; rvs_core::types::GLOBAL_BUFFERS],
    globals: rvs_core::frame::Globals,
    render: RenderState,
    rng: rvs_core::frame::LegacyRng,
    frame: u64,
}

impl CpuPlayer {
    /// With `allow_missing`, effects that aren't ported yet are no-ops.
    /// Images and fonts: the built-ins only (see [`CpuPlayer::with_assets`]).
    pub fn new(doc: &PresetDoc, size: Size, allow_missing: bool) -> Result<Self, BuildError> {
        Self::with_assets(doc, size, allow_missing, &crate::assets::Assets::builtin())
    }

    /// Like [`CpuPlayer::new`], resolving images and fonts through `assets`.
    pub fn with_assets(
        doc: &PresetDoc,
        size: Size,
        allow_missing: bool,
        assets: &crate::assets::Assets,
    ) -> Result<Self, BuildError> {
        let mut globals = rvs_core::frame::Globals::default();
        let mut dev = CpuDevice { threads: 1 };
        let mut cx = SetupCx {
            size,
            globals: &mut globals,
            resources: assets,
        };
        let tree = CpuTree::build(doc, &registry(), &mut cx, &mut dev, allow_missing)?;
        Ok(CpuPlayer {
            tree,
            size,
            front: vec![Px::BLACK; size.area()],
            back: vec![Px::BLACK; size.area()],
            buffers: Default::default(),
            globals,
            render: RenderState::ZERO,
            rng: rvs_core::frame::LegacyRng::new(0),
            frame: 0,
        })
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// Effects running as no-ops.
    pub fn missing(&self) -> Vec<&str> {
        self.tree.missing()
    }

    /// New output size; the image starts black (list buffers resample).
    pub fn resize(&mut self, size: Size) {
        if size != self.size {
            self.size = size;
            self.front = vec![Px::BLACK; size.area()];
            self.back = vec![Px::BLACK; size.area()];
        }
    }

    /// Render the next frame and return it (`0x00RRGGBB` pixels, row-major).
    pub fn step(&mut self, audio: &rvs_core::audio::AudioFrame, seconds: f64, dt: f64) -> &[Px] {
        let mut cx = FrameCx {
            size: self.size,
            audio,
            beat: audio.beat,
            preinit: false,
            time: rvs_core::FrameTime {
                index: self.frame,
                seconds,
                dt,
            },
            enabled: true,
            render: &mut self.render,
            globals: &mut self.globals,
            rng: &mut self.rng,
        };
        self.tree.prepare(&mut cx);
        let swapped = {
            let mut target = CpuTarget::new(
                self.size,
                &mut self.front,
                &mut self.back,
                &mut self.buffers,
            );
            self.tree.render(&mut target);
            target.swapped()
        };
        if swapped {
            std::mem::swap(&mut self.front, &mut self.back);
        }
        self.frame += 1;
        &self.front
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rvs_core::audio::AudioFrame;
    use rvs_core::frame::{FrameTime, Globals, LegacyRng, ResourceError, Resources};
    use rvs_core::params::{ParamKind, ParamSpec};
    use rvs_core::{EffectInfo, EffectKey, Group, Image, Pixels};
    use serde::{Deserialize, Serialize};
    use serde_json::json;
    use std::sync::Mutex;

    /// Test effect: paints the front buffer one colour.
    #[derive(Debug, Clone, Default, Serialize, Deserialize)]
    struct FillConfig {
        color: u32,
    }
    const FILL: &[ParamSpec] = &[ParamSpec {
        key: "color",
        label: "Color",
        help: None,
        kind: ParamKind::Int {
            min: 0,
            max: 0xff_ffff,
        },
        group: None,
    }];
    rvs_core::impl_params_via_serde!(FillConfig, FILL);
    struct Fill;
    impl Effect for Fill {
        type Config = FillConfig;
        type Frame = u32;
        const INFO: EffectInfo = EffectInfo {
            key: "test/fill",
            group: Group::Render,
            name: "Fill",
            help: "",
            legacy: None,
            reference: rvs_core::Reference::Rvs,
            can_have_children: false,
        };
        fn new(_: &FillConfig, _: &mut SetupCx<'_>) -> Self {
            Fill
        }
        fn prepare(&mut self, c: &FillConfig, _: &mut FrameCx<'_>) -> Prepared<u32> {
            Prepared::Render(c.color)
        }
    }
    impl Pixels<Cpu> for Fill {
        type State = ();
        fn create_state(_: &FillConfig, _: &mut CpuDevice) {}
        fn render((): &mut (), color: &u32, t: &mut CpuTarget<'_>) {
            t.front_mut().fill(Px(*color));
        }
    }

    /// Test effect: records the beat and line width it sees.
    static SEEN: Mutex<Vec<(bool, u8)>> = Mutex::new(Vec::new());
    #[derive(Debug, Clone, Default, Serialize, Deserialize)]
    struct NoConfig {}
    rvs_core::impl_params_via_serde!(NoConfig, &[]);
    struct Probe;
    impl Effect for Probe {
        type Config = NoConfig;
        type Frame = ();
        const INFO: EffectInfo = EffectInfo {
            key: "test/probe",
            group: Group::Misc,
            name: "Probe",
            help: "",
            legacy: None,
            reference: rvs_core::Reference::Rvs,
            can_have_children: false,
        };
        fn new(_: &NoConfig, _: &mut SetupCx<'_>) -> Self {
            Probe
        }
        fn prepare(&mut self, _: &NoConfig, cx: &mut FrameCx<'_>) -> Prepared<()> {
            SEEN.lock().unwrap().push((cx.beat, cx.render.line_width));
            Prepared::Passthrough
        }
    }
    impl Pixels<Cpu> for Probe {
        type State = ();
        fn create_state(_: &NoConfig, _: &mut CpuDevice) {}
        fn render((): &mut (), (): &(), _: &mut CpuTarget<'_>) {}
    }

    #[derive(Debug)]
    struct NoFiles;
    impl Resources for NoFiles {
        fn image(&self, name: &str) -> Result<Image, ResourceError> {
            Err(ResourceError {
                name: name.into(),
                reason: "tests have no files".into(),
            })
        }
    }

    fn n(key: &str, config: serde_json::Value, children: Vec<NodeDoc>) -> NodeDoc {
        NodeDoc {
            id: None,
            effect: EffectKey(key.into()),
            enabled: true,
            comment: String::new(),
            config,
            children,
        }
    }

    fn list(config: serde_json::Value, children: Vec<NodeDoc>) -> NodeDoc {
        n("meta/effect-list", config, children)
    }

    const SIZE: Size = Size { w: 4, h: 2 };

    /// Runs frames with the given beats; returns the front buffer's first pixel each frame.
    fn run(nodes: Vec<NodeDoc>, beats: &[bool]) -> Vec<u32> {
        let mut reg = registry();
        reg.register::<Fill>();
        reg.register::<Probe>();
        let doc = PresetDoc {
            meta: json!({}),
            clear_every_frame: false,
            nodes,
        };
        let mut globals = Globals::default();
        let mut dev = CpuDevice { threads: 1 };
        let mut cx = SetupCx {
            size: SIZE,
            globals: &mut globals,
            resources: &NoFiles,
        };
        let mut tree = CpuTree::build(&doc, &reg, &mut cx, &mut dev, false).unwrap();
        let (mut front, mut back) = (
            vec![Px(0x0010_0000); SIZE.area()],
            vec![Px::BLACK; SIZE.area()],
        );
        let mut buffers: [Option<Image>; 8] = Default::default();
        let (mut render, mut rng, audio) =
            (RenderState::ZERO, LegacyRng::new(1), AudioFrame::default());
        let mut out = Vec::new();
        for &beat in beats {
            let mut fcx = FrameCx {
                size: SIZE,
                audio: &audio,
                beat,
                preinit: false,
                time: FrameTime::default(),
                enabled: true,
                render: &mut render,
                globals: &mut globals,
                rng: &mut rng,
            };
            tree.prepare(&mut fcx);
            let mut t = CpuTarget::new(SIZE, &mut front, &mut back, &mut buffers);
            tree.render(&mut t);
            out.push(t.front()[0].0);
        }
        out
    }

    #[test]
    fn own_buffer_blends_in_and_out() {
        // Input Ignore, output Additive: parent red + list blue.
        let l = list(
            json!({"output_blend": "Additive"}),
            vec![n("test/fill", json!({"color": 0x10}), vec![])],
        );
        assert_eq!(run(vec![l], &[false]), [0x0010_0010]);
        // Input Replace copies the parent in first; output 50/50 averages.
        let l = list(
            json!({"input_blend": "Replace", "output_blend": "50/50"}),
            vec![],
        );
        assert_eq!(run(vec![l], &[false]), [0x0010_0000]);
    }

    #[test]
    fn replace_replace_runs_inline() {
        let l = list(
            json!({"input_blend": "Replace", "output_blend": "Replace"}),
            vec![n("test/fill", json!({"color": 7}), vec![])],
        );
        assert_eq!(run(vec![l], &[false]), [7]);
    }

    #[test]
    fn on_beat_frames_enable_a_disabled_list_inside_a_list() {
        let mut inner = list(
            json!({"input_blend": "Replace", "output_blend": "Replace", "on_beat": true, "on_beat_frames": 2}),
            vec![n("test/fill", json!({"color": 1}), vec![])],
        );
        inner.enabled = false;
        let outer = list(
            json!({"input_blend": "Replace", "output_blend": "Replace"}),
            vec![inner],
        );
        // Background repainted every frame; the list runs on the beat frame
        // and the one after, then stops.
        let bg = n("test/fill", json!({"color": 0x0010_0000}), vec![]);
        assert_eq!(
            run(vec![bg, outer], &[false, true, false, false]),
            [0x0010_0000, 1, 1, 0x0010_0000]
        );
    }

    #[test]
    fn on_beat_enables_a_disabled_list_at_the_root_too() {
        let mut l = list(
            json!({"output_blend": "Replace", "on_beat": true}),
            vec![n("test/fill", json!({"color": 1}), vec![])],
        );
        l.enabled = false;
        // Original AVS: the root is a list; vis_avs' E_Root would skip it.
        assert_eq!(run(vec![l], &[false, true]), [0x0010_0000, 1]);
    }

    #[test]
    fn disabled_effects_are_skipped_inside_lists() {
        let mut fill = n("test/fill", json!({"color": 1}), vec![]);
        fill.enabled = false;
        let l = list(
            json!({"input_blend": "Replace", "output_blend": "Replace"}),
            vec![fill],
        );
        assert_eq!(run(vec![l], &[false]), [0x0010_0000]);
    }

    #[test]
    fn buffer_save_and_restore() {
        let fill = |c: u32| n("test/fill", json!({ "color": c }), vec![]);
        let save = |cfg: serde_json::Value| n("misc/buffer-save", cfg, vec![]);
        let nodes = vec![
            fill(0x10),
            save(json!({"action": "Save", "buffer": 3})),
            fill(0x0001_0000),
            save(json!({"action": "Restore", "buffer": 3, "blend_mode": "Additive"})),
        ];
        assert_eq!(run(nodes, &[false]), [0x0001_0010]);
        // Restoring a buffer that was never saved does nothing.
        assert_eq!(
            run(
                vec![fill(5), save(json!({"action": "Restore", "buffer": 2}))],
                &[false]
            ),
            [5]
        );
        // Alternate Save/Restore with an Invert before it (frame starts 0x100000):
        // frame 1 inverts and saves 0xefffff; frame 2 inverts back, then restores 0xefffff.
        let alt = vec![
            n("trans/invert", json!({}), vec![]),
            save(json!({"action": "Alternate Save/Restore"})),
        ];
        assert_eq!(run(alt, &[false, false]), [0x00ef_ffff, 0x00ef_ffff]);
    }

    #[test]
    fn beat_and_render_state_are_local_to_a_list() {
        SEEN.lock().unwrap().clear();
        let probe = || n("test/probe", json!({}), vec![]);
        let bpm = n(
            "misc/custom-bpm",
            json!({"mode": "Invert", "fixed_bpm": 120, "skip": 1, "skip_first_beats": 0}),
            vec![],
        );
        let srm = n(
            "misc/set-render-mode",
            json!({"blend": "Additive", "adjustable_blend": 0, "line_size": 5}),
            vec![],
        );
        let l = list(
            json!({"input_blend": "Replace", "output_blend": "Replace"}),
            vec![probe(), bpm, srm, probe()],
        );
        run(vec![probe(), l, probe()], &[true]);
        // Before: beat, width 0. In the list: reset width; after Custom BPM
        // (invert) and Set Render Mode: no beat, width 5. After the list: restored.
        assert_eq!(
            *SEEN.lock().unwrap(),
            [(true, 0), (true, 0), (false, 5), (true, 0)]
        );
    }
}
