//! Legacy `.avs` → [`PresetDoc`].
//!
//! Ported effects decode their payload into their typed config. Everything
//! else keeps its raw bytes (`{"legacy_payload": [...]}`) under its effect
//! key, or under `meta/unknown` when no key is known, so nothing is lost
//! and `Registry::missing` can list what still needs porting.

use rvs_core::{Effect, EffectKey};
use rvs_preset::legacy::{LegacyBody, LegacyEffectId, LegacyNode, LegacyPreset};
use rvs_preset::{NodeDoc, PresetDoc, legacy_ids};
use serde_json::{Value, json};

use crate::meta::effect_list::{EffectList, EffectListConfig};
use crate::misc::avs_trans::{AvsTrans, AvsTransConfig};
use crate::misc::buffer_save::{BufferSave, BufferSaveConfig};
use crate::misc::comment::{Comment, CommentConfig};
use crate::misc::custom_bpm::{CustomBpm, CustomBpmConfig};
use crate::misc::framerate_limiter::{FramerateLimiter, FramerateLimiterConfig};
use crate::misc::global_variables::{GlobalVariables, GlobalVariablesConfig};
use crate::misc::set_render_mode::{SetRenderMode, SetRenderModeConfig};
use crate::render::add_borders::{AddBorders, AddBordersConfig};
use crate::render::bass_spin::{BassSpin, BassSpinConfig};
use crate::render::clear_screen::{ClearScreen, ClearScreenConfig};
use crate::render::dot_fountain::{DotFountain, DotFountainConfig};
use crate::render::dot_grid::{DotGrid, DotGridConfig};
use crate::render::dot_plane::DotPlane;
use crate::render::moving_particle::{MovingParticle, MovingParticleConfig};
use crate::render::on_beat_clear::{OnBeatClear, OnBeatClearConfig};
use crate::render::oscilloscope_star::{OscilloscopeStar, OscilloscopeStarConfig};
use crate::render::picture::{Picture, PictureConfig};
use crate::render::picture2::{Picture2, Picture2Config};
use crate::render::ring::{Ring, RingConfig};
use crate::render::rotating_stars::{RotatingStars, RotatingStarsConfig};
use crate::render::simple::{Simple, SimpleConfig};
use crate::render::starfield::{Starfield, StarfieldConfig};
use crate::render::superscope::{Superscope, SuperscopeConfig};
use crate::render::texer2::{Texer2, Texer2Config};
use crate::render::text::{Text, TextConfig};
use crate::render::timescope::{Timescope, TimescopeConfig};
use crate::render::triangle::{Triangle, TriangleConfig};
use crate::trans::blitter_feedback::{BlitterFeedback, BlitterFeedbackConfig};
use crate::trans::blur::{Blur, BlurConfig};
use crate::trans::brightness::{Brightness, BrightnessConfig};
use crate::trans::bump::{Bump, BumpConfig};
use crate::trans::channel_shift::{ChannelShift, ChannelShiftConfig};
use crate::trans::color_clip::{ColorClip, ColorClipConfig};
use crate::trans::color_map::{ColorMap, ColorMapConfig};
use crate::trans::color_modifier::{ColorModifier, ColorModifierConfig};
use crate::trans::color_reduction::{ColorReduction, ColorReductionConfig};
use crate::trans::colorfade::{Colorfade, ColorfadeConfig};
use crate::trans::convolution::{Convolution, ConvolutionConfig};
use crate::trans::distance_modifier::{DistanceModifier, DistanceModifierConfig};
use crate::trans::dynamic_movement::{DynamicMovement, DynamicMovementConfig};
use crate::trans::dynamic_shift::{DynamicShift, DynamicShiftConfig};
use crate::trans::fadeout::{Fadeout, FadeoutConfig};
use crate::trans::fast_brightness::{FastBrightness, FastBrightnessConfig};
use crate::trans::grain::{Grain, GrainConfig};
use crate::trans::interferences::{Interferences, InterferencesConfig};
use crate::trans::interleave::{Interleave, InterleaveConfig};
use crate::trans::invert::{Invert, InvertConfig};
use crate::trans::mirror::{Mirror, MirrorConfig};
use crate::trans::mosaic::{Mosaic, MosaicConfig};
use crate::trans::movement::{Movement, MovementConfig};
use crate::trans::multi_filter::{MultiFilter, MultiFilterConfig};
use crate::trans::multiplier::{Multiplier, MultiplierConfig};
use crate::trans::normalise::{Normalise, NormaliseConfig};
use crate::trans::roto_blitter::{RotoBlitter, RotoBlitterConfig};
use crate::trans::scatter::{Scatter, ScatterConfig};
use crate::trans::texer::{Texer, TexerConfig};
use crate::trans::unique_tone::{UniqueTone, UniqueToneConfig};
use crate::trans::video_delay::{VideoDelay, VideoDelayConfig};
use crate::trans::water::{Water, WaterConfig};
use crate::trans::water_bump::{WaterBump, WaterBumpConfig};

/// Key of nodes whose effect id is unknown to rvs.
pub const UNKNOWN: &str = "meta/unknown";

pub fn preset_doc(p: &LegacyPreset) -> PresetDoc {
    PresetDoc {
        meta: json!({}),
        clear_every_frame: p.clear_every_frame != 0,
        nodes: p.effects.iter().map(node_doc).collect(),
    }
}

fn node(key: &str, enabled: bool, config: Value, children: Vec<NodeDoc>) -> NodeDoc {
    NodeDoc {
        id: None,
        effect: EffectKey(key.to_owned()),
        enabled,
        comment: String::new(),
        config,
        children,
    }
}

fn to_json<T: serde::Serialize>(config: &T) -> Value {
    serde_json::to_value(config).unwrap_or_default()
}

#[expect(clippy::too_many_lines, reason = "one match arm per effect")]
fn node_doc(n: &LegacyNode) -> NodeDoc {
    let key = legacy_ids::lookup(&n.id).map(|k| k.key);
    match &n.body {
        LegacyBody::List(list) => node(
            EffectList::INFO.key,
            list.header.enabled,
            to_json(&EffectListConfig::from_legacy(&list.header)),
            list.children.iter().map(node_doc).collect(),
        ),
        LegacyBody::Payload(data) => match key {
            Some(k) if k == Comment::INFO.key => {
                node(k, true, to_json(&CommentConfig::from_legacy(data)), vec![])
            }
            Some(k) if k == SetRenderMode::INFO.key => {
                let (c, enabled) = SetRenderModeConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == CustomBpm::INFO.key => {
                let (c, enabled) = CustomBpmConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == DotFountain::INFO.key || k == DotPlane::INFO.key => node(
                k,
                true,
                to_json(&DotFountainConfig::from_legacy(data)),
                vec![],
            ),
            Some(k) if k == DotGrid::INFO.key => {
                node(k, true, to_json(&DotGridConfig::from_legacy(data)), vec![])
            }
            Some(k) if k == Timescope::INFO.key => {
                let (c, enabled) = TimescopeConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == BassSpin::INFO.key => {
                let (c, enabled) = BassSpinConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == Brightness::INFO.key => {
                let (c, enabled) = BrightnessConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == ColorClip::INFO.key => node(
                k,
                true,
                to_json(&ColorClipConfig::from_legacy(data)),
                vec![],
            ),
            Some(k) if k == Interleave::INFO.key => {
                let (c, enabled) = InterleaveConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == Colorfade::INFO.key => {
                let (c, enabled) = ColorfadeConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == Mosaic::INFO.key => {
                let (c, enabled) = MosaicConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == OnBeatClear::INFO.key => node(
                k,
                true,
                to_json(&OnBeatClearConfig::from_legacy(data)),
                vec![],
            ),
            Some(k) if k == BlitterFeedback::INFO.key => node(
                k,
                true,
                to_json(&BlitterFeedbackConfig::from_legacy(data)),
                vec![],
            ),
            Some(k) if k == RotoBlitter::INFO.key => node(
                k,
                true,
                to_json(&RotoBlitterConfig::from_legacy(data)),
                vec![],
            ),
            Some(k) if k == Bump::INFO.key => {
                let (c, enabled) = BumpConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == Starfield::INFO.key => {
                let (c, enabled) = StarfieldConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == Interferences::INFO.key => {
                let (c, enabled) = InterferencesConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == DynamicShift::INFO.key => node(
                k,
                true,
                to_json(&DynamicShiftConfig::from_legacy(data)),
                vec![],
            ),
            Some(k) if k == ColorModifier::INFO.key => node(
                k,
                true,
                to_json(&ColorModifierConfig::from_legacy(data)),
                vec![],
            ),
            Some(k) if k == DistanceModifier::INFO.key => node(
                k,
                true,
                to_json(&DistanceModifierConfig::from_legacy(data)),
                vec![],
            ),
            Some(k) if k == Grain::INFO.key => {
                let (c, enabled) = GrainConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == Scatter::INFO.key => {
                let (c, enabled) = ScatterConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == WaterBump::INFO.key => {
                let (c, enabled) = WaterBumpConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == ColorMap::INFO.key => {
                node(k, true, to_json(&ColorMapConfig::from_legacy(data)), vec![])
            }
            Some(k) if k == Convolution::INFO.key => {
                let (c, enabled) = ConvolutionConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == Texer2::INFO.key => {
                node(k, true, to_json(&Texer2Config::from_legacy(data)), vec![])
            }
            Some(k) if k == ChannelShift::INFO.key => node(
                k,
                true,
                to_json(&ChannelShiftConfig::from_legacy(data)),
                vec![],
            ),
            Some(k) if k == Text::INFO.key => {
                let (c, enabled) = TextConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == Multiplier::INFO.key => node(
                k,
                true,
                to_json(&MultiplierConfig::from_legacy(data)),
                vec![],
            ),
            Some(k) if k == ColorReduction::INFO.key => node(
                k,
                true,
                to_json(&ColorReductionConfig::from_legacy(data)),
                vec![],
            ),
            Some(k) if k == AddBorders::INFO.key => {
                let (c, enabled) = AddBordersConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == VideoDelay::INFO.key => {
                let (c, enabled) = VideoDelayConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == Picture::INFO.key => {
                let (c, enabled) = PictureConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == FramerateLimiter::INFO.key => {
                let (c, enabled) = FramerateLimiterConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == MultiFilter::INFO.key => {
                let (c, enabled) = MultiFilterConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == Texer::INFO.key => {
                node(k, true, to_json(&TexerConfig::from_legacy(data)), vec![])
            }
            Some(k) if k == Triangle::INFO.key => {
                node(k, true, to_json(&TriangleConfig::from_legacy(data)), vec![])
            }
            Some(k) if k == AvsTrans::INFO.key => {
                let (c, enabled) = AvsTransConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == GlobalVariables::INFO.key => node(
                k,
                true,
                to_json(&GlobalVariablesConfig::from_legacy(data)),
                vec![],
            ),
            Some(k) if k == Normalise::INFO.key => {
                let (c, enabled) = NormaliseConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == Picture2::INFO.key => {
                node(k, true, to_json(&Picture2Config::from_legacy(data)), vec![])
            }
            Some(k) if k == Movement::INFO.key => {
                node(k, true, to_json(&MovementConfig::from_legacy(data)), vec![])
            }
            Some(k) if k == DynamicMovement::INFO.key => node(
                k,
                true,
                to_json(&DynamicMovementConfig::from_legacy(data)),
                vec![],
            ),
            Some(k) if k == Superscope::INFO.key => node(
                k,
                true,
                to_json(&SuperscopeConfig::from_legacy(data)),
                vec![],
            ),
            Some(k) if k == Ring::INFO.key => {
                node(k, true, to_json(&RingConfig::from_legacy(data)), vec![])
            }
            Some(k) if k == OscilloscopeStar::INFO.key => node(
                k,
                true,
                to_json(&OscilloscopeStarConfig::from_legacy(data)),
                vec![],
            ),
            Some(k) if k == RotatingStars::INFO.key => node(
                k,
                true,
                to_json(&RotatingStarsConfig::from_legacy(data)),
                vec![],
            ),
            Some(k) if k == Simple::INFO.key => {
                node(k, true, to_json(&SimpleConfig::from_legacy(data)), vec![])
            }
            Some(k) if k == MovingParticle::INFO.key => {
                let (c, enabled) = MovingParticleConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == ClearScreen::INFO.key => {
                let (c, enabled) = ClearScreenConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == BufferSave::INFO.key => node(
                k,
                true,
                to_json(&BufferSaveConfig::from_legacy(data)),
                vec![],
            ),
            Some(k) if k == Blur::INFO.key => {
                let (c, enabled) = BlurConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == Fadeout::INFO.key => {
                node(k, true, to_json(&FadeoutConfig::from_legacy(data)), vec![])
            }
            Some(k) if k == FastBrightness::INFO.key => {
                let (c, enabled) = FastBrightnessConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == UniqueTone::INFO.key => {
                let (c, enabled) = UniqueToneConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == Water::INFO.key => {
                let (c, enabled) = WaterConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == Mirror::INFO.key => {
                let (c, enabled) = MirrorConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) if k == Invert::INFO.key => {
                let (c, enabled) = InvertConfig::from_legacy(data);
                node(k, enabled, to_json(&c), vec![])
            }
            Some(k) => node(k, true, json!({ "legacy_payload": data }), vec![]),
            None => {
                let id = match &n.id {
                    LegacyEffectId::Builtin(i) => json!(i),
                    LegacyEffectId::Ape { id, .. } => json!(id.to_string()),
                };
                node(
                    UNKNOWN,
                    true,
                    json!({ "legacy_id": id, "legacy_payload": data }),
                    vec![],
                )
            }
        },
    }
}
