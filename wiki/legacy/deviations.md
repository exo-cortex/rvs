# Where rvs differs from the original AVS

> Status: living list · 2026-12-28 · **Every intentional difference goes here.**
> The reference is the original AVS 2.81 (sources: vis_avs' first commit,
> `git show $(git rev-list --max-parents=0 HEAD):avs/vis_avs/<file>`).
> A future "legacy mode" can work through this list.

Columns: **what** differs · **original** behaviour · **rvs** behaviour · **why** ·
**legacy mode needs** (what an exact mode would have to do).

## Behaviour differences

| effect | original | rvs | why | legacy mode needs |
|---|---|---|---|---|
| Mirror | fade state (`lastMode`, `divisors`, `inc`) in C `static`s, shared by **all** Mirrors in the process | each Mirror fades independently | two Mirrors interfering is a bug, not a feature (Lukas, 2026-12-28) | shared fade state per preset |
| Mirror | odd width: the row pointer advances `2·(w/2) = w−1` per row, so the image skews by one pixel per row | middle column (or row) stays, the pixels beside it are mirrored | the skew is a bug | replicate the drifting pointer |
| Mirror | "transition duration" 0 → division by zero (crash) | treated as 1 | no crashes | — |
| Mirror | on-beat random uses the process-wide MSVC `rand()` | same generator family, but the call order across effects isn't guaranteed identical | randomness quality/sequence doesn't matter here (Lukas) | identical `rand()` call order |
| Blur, Water | frames smaller than 2×2 read outside the buffer | left unchanged | no undefined behaviour | — |
| Simple | `float` arithmetic, possibly kept in x87 extended precision between steps | `f32` throughout | IEEE everywhere (as for EEL, ADR draft 0003) | x87 emulation; affects only values on rounding boundaries |
| Bass Spin | triangle span starting left of the frame: `xl -= x` lengthens it and the write runs into the next row | span clipped to the frame | out-of-row writes are a bug | replicate the long span |
| Timescope | `nbands > 576` reads past the spectrum | band index clamped to 575 | no out-of-bounds reads | — |
| Dot Fountain | quiet waveform gives colour index down to −16: reads the 16 ints *before* `color_tab` (the last fountain points, floats as ints) | index clamped to 0 | out-of-bounds read | read garbage from point memory |
| SuperScope | the last point interpolates with `fa_data[576]`, one past the end (the next channel's first sample, or stack garbage for "center") | reuses the last sample | out-of-bounds read | read the neighbouring array |
| SuperScope | lines to points beyond the int range (NaN, huge `x`/`y`) run through overflowing line arithmetic | lines with an endpoint beyond ±2²⁴ px are skipped | the original draws garbage or nothing there | wrapping line arithmetic |
| Dynamic Movement | source buffer missing: returns *before* running the frame/point code | code still runs (the frame stays unchanged as in the original) | the control step can't see buffers | skip the code when the buffer is missing |
| Dynamic Movement | the last pixels of a row (when `(w<<16)/xres` isn't exact) read 6 never-written `interptab` entries (uninitialised heap) | those entries are 0 | no uninitialised reads | — (0 is the likely value anyway) |
| Dynamic Movement | frames below 3×3: division by zero or reads outside the frame | left unchanged | no crashes | — |
| Movement | frames below 2×2: division by zero (wrap) or reads outside the frame | left unchanged | no crashes | — |
| Movement | "source mapped on beat" flips the effect's own saved setting | a runtime flag flips; the config stays | configs don't change behind the user's back | flip the setting |
| Colorfade | shifted channel looked up in `clip[]`, which covers −40..295; larger fader values read outside it | clamped to 0..255 for any value | out-of-bounds read | read neighbouring memory |
| Mosaic | quality 0 or beat duration 0: division by zero | quality ≤ 0 does nothing, duration counts as ≥ 1 | no crashes | — |
| Blitter Feedback | zoom-in with odd width and blend: the running output pointer starts at −1 (writes before the buffer) | writes outside the buffer are skipped | no out-of-bounds writes | — |
| Bump | depth buffer missing: returns before running the code; light at `x = w` or `y = h` writes past the frame | code still runs (frame unchanged); the light pixel is skipped there | control step can't see buffers; no out-of-bounds writes | skip the code |
| Interferences | `alpha` swinging outside 0..255 indexes outside `g_blendtable` | clamped | out-of-bounds read | — |
| Grain, Scatter | per-pixel random numbers from the process-wide `rand()` | the pixel stage has its own generator (same table walk for Grain) | random sequence doesn't matter (Lukas); the pixel stage can't share the frame's generator | shared `rand()` order |
| Scatter | frames under 8 rows: writes past the buffer | left unchanged | no out-of-bounds writes | — |
| Water Bump | random drop with radius too big for the frame: `rand() % m` with `m ≤ 0` (crash / negative); drop positions other than 0..2 use uninitialised x/y | no drop; other positions mean centre | no crashes or garbage | — |
| Color Modifier | the level table is only rebuilt when "recompute" is on (also after code edits) | edits rebuild the table once | editing should show the change | keep the stale table |
| Text | Windows GDI `DrawText` with the font the preset names (face, weight, italic, GDI's smoothing) | the built-in font (Liberation Sans) via `ab_glyph`, greyscale antialiasing against the key colour; size from `LOGFONT.lfHeight` | assets plan (Lukas, 2026-12-30): one font for now, bundled fonts with fallbacks later | GDI rendering |
| Text | `$(title)`, `$(playpos)`, `$(playlen)` ask Winamp | empty title, `0:00` | no Winamp | a player interface |
| Picture | `LoadImage` of a missing file fails and nothing is drawn; GDI `StretchBlt` (COLORONCOLOR) rounding | missing file → built-in texture (assets plan); nearest neighbour `x·src/dst` | assets plan (Lukas, 2026-12-30); GDI's exact rounding is unknown | draw nothing; GDI rounding |
| Framerate Limiter | sleeps to cap the frame rate | no-op (limit kept in the config) | the player sets the frame rate (Lukas, 2026-12-30) | sleep |
| AVS Trans Automation | `log_enabled` writes every translated block to files; `#include` relative to the AVS base folder | no logging; `#include` next to the preset | no file writes; rvs has no AVS folder (questions: `avs-trans.md`) | logging, base folder |
| Global Variables | loads EEL code from a `.gvm` file and saves register / gmegabuf ranges to it | not run (settings kept) | open question for the EEL owner (`avs-trans.md` #9) | file I/O |
| Picture II | vis_avs' blend library (`lut (a·b)/255`, SSE paths) | rvs' line blends (original AVS arithmetic) | one blend implementation; small rounding differences | vis_avs blends |
| Custom BPM | fixed-BPM mode uses the wall clock (`timer_ms`) | uses the engine's frame time | deterministic rendering (headless, tests) | wall clock |
| Effect List | Buffer blend: `getGlobalBuffer(…, 0)` frees a buffer whose size doesn't match the frame | a mismatched buffer is ignored, not freed | side effect only after resizes | free on mismatch |
| Effect List | 2.8+ list code (EEL: `enabled`, `clear`, `beat`, `alphain`, `alphaout`) runs every frame | decoded and kept, **not run** on `main` | EEL is on branch `eel`, pending decisions (PLAN.md "EEL") | run the code |

## Plug-in effects (reference: vis_avs)

APEs have no 2.81 source; rvs follows vis_avs (`wiki/effects/provenance.md`).
Choices where vis_avs itself is ambiguous:

| effect | vis_avs | rvs | why |
|---|---|---|---|
| Color Map | `main` bakes each gradient segment backwards (`blend_adjustable` weights swapped) | follows `dev`, where that is fixed | `dev` is the corrected code |
| Color Map | SSSE3 path (runs) and C fallback differ: 50/50 rounding, average key, C multiply keeps only blue, C SUB2 doesn't write | SSSE3 path | that is what vis_avs shows |
| Convolution | comments in the code generator name wrong instructions (two-pass "psubusw" is `paddusw`, bias adds are saturating) | the emitted bytes | the bytes are what runs |
| Texer II | non-scaling Adjustable multiplies by `mm6`, which that code path never sets (leftover register) | uses the alpha the comment names (`mm2`) | reading an unset register is a bug | — |
| Texer II | the built-in sprite (21×21 blurred circle from the APE) when no image is set; missing image files fall back to it | rvs' built-in texture `assets/textures/dot-soft-21.bmp` (generated soft dot, same size) | assets plan (Lukas, 2026-12-30): one texture for now, a generated vocabulary later | the APE's sprite |
| Channel Shift | "on-beat random" writes the new order into its own setting | runtime state; the setting stays | configs don't change behind the user's back | — |
| Video Delay | after loading, the delay stays at the constructor's 10 frames until it is edited (the loaded value only applies through the edit callback) | the saved delay applies from the start | looks like a vis_avs bug | 10 frames until edited |
| Add Borders | sizes above 50 % write outside the frame | border clamped to the frame | no out-of-bounds writes | — |
| Triangle | one depth buffer shared by all Triangle instances (`static`) | each Triangle has its own | effects are independent (Lukas, 2026-12-28) | a shared depth buffer |
| Texer, Picture | a missing image file draws nothing | the built-in texture | assets plan (Lukas, 2026-12-30) | draw nothing |
| Multi Filter, Texer, Triangle | also run (and toggle / draw) on preinit frames | skipped on preinit frames like the other effects | consistency; preinit frames aren't shown | run on preinit |
| Convolution | frames under 8×5 run the generated edge code out of bounds | left unchanged | no out-of-bounds access |

## The unused 4th byte of a pixel

Pixels are `0x00RRGGBB`; the top byte is never displayed. Some original code
paths leave values there. rvs replicates them where it is cheap, otherwise not.
Invisible, only matters for bit-exact comparisons:

| where | original | rvs |
|---|---|---|
| Blur | MMX interior: a 64-bit shift leaks one bit from the neighbouring pixel into the top byte | not replicated |
| Effect List 50/50 | MMX: same 64-bit shift leak, and `paddusb` on the top byte | top byte from the C formula |
| Fadeout (black target) | MMX path also fades the top byte | top byte left as is |
| On Beat Clear 50/50 | MMX 64-bit shift leaks a bit into the top byte | top byte from the C formula |
| Clear Screen | writes the colour int unmasked (top byte from the saved COLORREF, normally 0) | colour stored as RGB, top byte 0 |

(Replicated on purpose: Blur's rounding constants add to the top byte; list
Additive/Multiply/Adjustable work on all four bytes.)

## Where rvs follows the original and vis_avs does not

Not deviations of rvs, but worth knowing when comparing against vis_avs (and
worth reporting upstream). Details: `wiki/effects/misc-meta.md`.

| topic | original (rvs) | vis_avs |
|---|---|---|
| disabled effect inside an Effect List | skipped | still runs (64 of 68 effects don't check `enabled`) |
| root | a list: beat flags propagate, render mode reset per frame | `E_Root`: skips disabled children, ignores beat flags |
| list blends Every Other Line / Pixel | stripes / checkerboard | copies every row / drifting pattern |
| list Adjustable 0 | blends with weight 0 | treated as Ignore |
| list Buffer blend index | saved 0-based | subtracts 1 again (default never blends) |
| whole-buffer blend arithmetic | MMX (`(a·b)>>8` multiply …) | SSE kernels, C fallbacks differ |
| Clear Screen, Unique Tone legacy flags | Additive wins over 50/50 | 50/50 wins |
| Blur rounding flag | any non-zero rounds up | only 1 |
