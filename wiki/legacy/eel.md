# EEL2 in rvs

> Status: draft · 2026-12-28 · syntax verified against WDL-EEL2 sources (M1); runtime semantics still (verify).

## What it is

The expression language of AVS. vis_avs replaced the original AVS evaluator
with **EEL2** (from REAPER/JSFX, as in CHAVS). All values are `f64`;
variables are created on first use; statements are separated by `;`; there
are `if()`, `loop()`, `while()`, memory (`megabuf`, `gmegabuf`), and
per-effect plus global registers (`reg00..reg99`).

## What vis_avs actually runs

```text
WDL-EEL2 (vis_avs/avs/3rdparty/WDL-EEL2), patched:
├─ NSEEL_EEL1_COMPAT_MODE   failed statements are dropped, not the whole block;
│                           sigmoid/band/bor/exec2/exec3, rand() integer-valued,
│                           quotes are NOT strings, reg00..reg99 are a plain array
├─ pre/post-compile hooks   AVS Trans Automation rewrites source first (#define macros)
├─ AVS functions            getosc/3 getspec/3 gettime/1 getkbmouse/1 (vis_avs/avs/vis_avs/avs_eelif.cpp)
└─ x86-32 JIT on the x87 FPU
     sin/cos/tan/sqrt are raw x87 instructions (asm-nseel-x86-gcc.c:109–151)
     compat mode does not set the FPU control word → precision is whatever the
     host set (MinGW: 64-bit extended, MSVC: 53-bit) — builds can differ
```

**Maths policy (decided, `decisions/0003`):** IEEE f64 with `libm`, not x87 emulation.
Last-bit differences to vis_avs are accepted for EEL results; non-EEL pixel code
stays bit-exact. Oracle tests compare EEL values with a tolerance.

## Syntax (verified, M1: `crates/rvs-eel`)

**Statements.** The block is split at top-level `;` (outside `()`/`[]`), each
statement compiles alone, failures are dropped silently
(`nseel-compiler.c:4651`, `:4985`). Authors rely on this: `£ Sphere 1;` is a
"comment" that EEL drops.

**Tokens** (`nseel-eval.c`, `nseel_simple_tokenizer` / `nseellex`):

| rule | consequence |
|---|---|
| word = `[A-Za-z0-9_.#$]+` | `a.b` is one name; `1e5`, `1x`, `0.1.5` are errors (no exponent notation) |
| numbers via `atof`, hex `0x`/`$x` via 32-bit `strtoul` | `0xFFFFFFFFFF` saturates to 4294967295 |
| `$pi` `$e` `$phi` (any case), `$'c'` (signed char), `$~N` = 2^N−1 (N ≤ 53) | other `$…` is an error |
| bytes ≥ 0x80 are neither space nor letters (signed `char`) | NBSP (0xA0) breaks a statement |
| comments `//…` and `/*…*/`; no strings in compat mode | `"` and `'` are errors |

**Grammar** (rebuilt from `y.tab.c`), loosest first; note the unusual levels:

```text
 ;   ?:   (&& ||  same level)   (< > <= >= == === != !==)   (& | ~xor)
 +   -    *   /   (% << >>)   ^ (left-assoc)   unary + - !   assignment   [] ()
     ▲ '-' binds tighter than '+', '/' tighter than '*' → a+b-c = a+(b-c)
```

Assignment sits *inside* operands: `a + b = 1 + 2` is `a + (b = (1 + 2))`.
Places: names, calls (`megabuf(i) = x`), `(expr)`, `x[i]`. Legacy presets keep
this grammar; new rvs code gets conventional precedence with the legacy
grammar as an opt-in (`decisions/0003`, P7). `f()` counts as one
parameter. `while (cond) (body)` is the only `f(a)(b)` form.

**Callable names** (`crates/rvs-eel/src/functions.rs`): special forms
`if while loop assign equal below above bnot megabuf gmegabuf pow`, the
`fnTable1` built-ins, and the 4 AVS functions. Unknown name or wrong count →
statement dropped.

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

## Semantics checklist (runtime, verify in M2/M3)

* [x] Variable names: identifiers may contain `.`; compared case-insensitively **(verify for variables)**.
* [ ] `if(c, a, b)` and `?:` short-circuit (EEL2) — confirm in compat mode.
* [ ] `==` tolerance `NSEEL_CLOSEFACTOR` (0.00001?), `===` exact.
* [ ] Integer ops (`%`, `|`, `&`, `~`, `<<`, `>>`): conversion and rounding (x87 `fistp` → round-to-nearest?).
* [x] `rand(x)`: compat mode = `genrand_int32() % (int)max(floor(x), 1)` (Mersenne Twister, `nseel-cfunc.c:105`).
* [ ] `megabuf` size, `gmegabuf`/`gmem` scope, `reg00..99` = `__nseel_global_regs` (one array per process!).
* [x] Built-in list and arities (see `functions.rs`).
* [x] Constants `$PI`, `$E`, `$PHI`.
* [x] Comments `//`, `/* */`. AVS Trans Automation preprocessing: needed for 542 presets (4.9 %), see `wiki/corpus/eel-compile.md`.
* [ ] Division by zero result; NaN handling in coordinates.
