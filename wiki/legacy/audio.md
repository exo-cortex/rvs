# Audio as legacy effects see it

> Status: draft · 2026-12-26 · Source: `vis_avs/avs/vis_avs/audio.{h,cpp}`, `bpm.{h,cpp}`.

## `visdata[2][2][576]`

```text
 visdata[0][ch][i]  spectrum  ch ∈ {left, right}  i ∈ 0..576   u8 (0..255)
 visdata[1][ch][i]  waveform                                    i8 (−128..127)
```

* vis_avs fills it from float buffers: waveform `(int8)(x·127)`, spectrum
  `(uint8)(x·255)` (`Audio::to_legacy_visdata`). The FFT is `md_fft` over a
  1024-sample ring buffer (verify window and scaling vs Winamp's original).
* "Center" channel = average of left and right (`AudioChannels::average_center`).
* rvs: `rvs_core::audio::LegacyVisData`, with the spectrum kept as `u8`.

## Beat detection

* AVS' detector (`bpm.cpp`, `refineBeat`) produces one boolean per frame, then
  the BPM settings refine it (`IDD_GCFG_BPM`: advanced/simple mode, adapt).
* Effects see `is_beat`. Custom BPM rewrites it for later effects.
* The pre-init frame flag lives in bit 31 of `is_beat` (`0x80000000`); rvs uses `FrameCx::preinit`.

## Things to pin down for exactness

* [ ] Exact FFT window/scaling/log mapping so spectra match vis_avs.
* [ ] Audio-to-frame alignment (which 576 samples belong to a frame).
* [ ] Beat detector state machine, ported 1:1 with a recorded test track.
