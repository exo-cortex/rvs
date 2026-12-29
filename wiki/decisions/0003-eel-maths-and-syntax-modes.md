# 0003 · EEL: IEEE maths, and legacy syntax only where needed

> Status: **proposed** · 2026-12-28 · first agreed by Lukas, now handed to the EEL owner to decide (see PLAN.md, section "EEL")

## Context

vis_avs runs EEL on WDL-EEL2's x86-32 JIT: x87 instructions for
sin/cos/tan/sqrt, an FPU precision left to the host process (MinGW and MSVC
builds already differ), and a grammar with surprising precedence
(`wiki/legacy/eel.md`): `a+b-c` is `a+(b-c)`, and `a + b = 1 + 2` assigns 3
to `b`.

## Decision

1. **Maths: IEEE f64 with `libm`**, not x87 emulation. Functionally
   identical output matters; bit-identical pixels from EEL results do not
   (for now). Non-EEL pixel code stays bit-exact. Oracle tests compare EEL
   values with a tolerance.
2. **Syntax modes.** Legacy presets always compile with the vis_avs grammar
   (quirks included), so they keep working. Code written in rvs for modern
   presets uses conventional precedence and treats assignment as a statement
   by default; the legacy grammar is an explicit opt-in. Planned for P7,
   implemented as a parser flag (the AST is shared).

## Consequences

* ✅ Same results on every OS; the GPU Fast tier follows the same rules.
* ✅ Old presets keep their meaning; new code doesn't inherit the traps.
* ⚠ Presets with chaotic feedback may drift from vis_avs over time (still
  plausible output, just not the same frame N).
* ⚠ An "authentic x87" mode stays possible later as a separate `Maths` impl.
* ⚠ Modern presets need a syntax-version field (ties into the JSON format
  question, ARCHITECTURE.md §14).
