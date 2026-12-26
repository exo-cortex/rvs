# EEL2 in rvs

> Status: draft · 2026-12-26 · Many details marked (verify) still need checking against vis_avs' EEL2 integration (`avs_eelif.cpp`, `3rdparty/`).

## What it is

The expression language of AVS. vis_avs replaced the original AVS evaluator
with **EEL2** (from REAPER/JSFX, as in CHAVS). All values are `f64`;
variables are created on first use; statements are separated by `;`; there
are `if()`, `loop()`, `while()`, memory (`megabuf`, `gmegabuf`), and
per-effect plus global registers (`reg00..reg99`).

## Where code runs

| effect | blocks | evaluated | count per frame |
|---|---|---|---|
| SuperScope | init, frame, beat, point | point × n | n (≤ thousands) |
| Dynamic Movement | init, frame, beat, point | point × grid | grid_w × grid_h |
| Movement (custom) | code | per pixel | **once per resize** |
| DDM | init, frame, beat, point | per distance value | ≈ diagonal/2, every frame |
| Color Modifier | init, frame, beat, point | 256 levels | 256 (or once) |
| Bump, Dynamic Shift | init, frame, beat | per frame | 1 |
| Texer II, Triangle | init, frame, beat, point | per sprite / triangle | n |
| Effect List | init, frame | per frame | 1 |
| Global Variables | init, frame, beat | per frame | 1 |

## Carried state: why per-point code is serial

```text
 point i=0: fv = fv + sin(sv)*dv;  x = …fv…      ← reads fv from point i-1
 point i=1: fv = fv + sin(sv)*dv;  x = …fv…
```

Variables keep their values between points (and frames). Any variable *read
before it is written* in the point block carries state, so points must run in
order. **Purity analysis** in `rvs-eel`:

* `Purity::Pure` → every variable is written before read inside the block
  (besides the per-point inputs like `i`, `v`, `x`, `y`, `d`, `r`) → can run
  in parallel → may be transpiled to WGSL (Fast tier).
* `Purity::Carries(vars)` → serial on the CPU (interpreter / JIT).
* Also check: `rand()`, `megabuf` writes, `gmegabuf`, `reg` writes → impure.

## Implementation plan

```text
 P1  lexer + Pratt parser → AST → tree-walking interpreter (reference)
 P3  Cranelift JIT (AST → CLIF), same semantics, property-tested vs interpreter
 P5  WGSL transpiler for Pure blocks (f32), property-tested with tolerance
```

Alternative for a fast start (open question 3): FFI to the C `nseel` used by
vis_avs, swapped out later.

## Semantics checklist (verify each against vis_avs)

* [ ] Variable names case-insensitive? Max length?
* [ ] `if(c, a, b)`: are both branches evaluated? (EEL2 short-circuits; the old AVS evaluator may not have.)
* [ ] `==` on floats uses an epsilon (EEL2 `equal()` tolerance 0.00001?)
* [ ] Integer ops (`%`, `|`, `&`) truncate operands, and how (toward zero?).
* [ ] `rand(x)`: MSVC `rand()` scaled how? Same stream as effect `rand()` calls?
* [ ] `megabuf` size and per-effect vs global scope; `gmegabuf` lifetime across preset switches.
* [ ] Built-ins: `getosc`, `getspec`, `gettime`, `getkbmouse`, `sigmoid`,
      `invsqrt`, `exec2/3`, `assign`, `band/bor/bnot`, …
* [ ] Constants: `$PI`, `$E`, `$PHI`.
* [ ] Comments `//` and `/* */`; AVS Trans Automation preprocessing order.
* [ ] Division by zero result; NaN handling in coordinates.
