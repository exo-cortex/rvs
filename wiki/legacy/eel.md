# EEL2 in rvs

> Status: draft · 2026-12-28 · syntax (M1) and runtime semantics (M2) read from the WDL-EEL2 sources; operand-order details marked (verify) until the M3 oracle confirms them.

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

## Runtime semantics (M2: `crates/rvs-eel/src/ops.rs`, `interp.rs`)

Read from `asm-nseel-x86-gcc.c`, `nseel-ram.c`, `nseel-cfunc.c`, `glue_x86.h`.

| topic | rule |
|---|---|
| truth | `abs(x) >= 0.00001` (`NSEEL_CLOSEFACTOR`); NaN is false. `!x`, `if`, `?:`, `&&`, `\|\|`, `while` all use it; `&&`/`\|\|`/`if`/`?:` short-circuit and return 1/0 |
| **stores** | every `=`, `+=`, … stores **+0** when the exponent field is 0, 1 or 0x7ff: denormals, the smallest normals, ±inf, NaN. `x = 1/0` → 0. Plain expressions keep inf/NaN (verify: some `_fast` store variants skip the flush) |
| `==` `!=` | within 0.00001; NaN counts as *equal*. `===` / `!==` exact |
| `<` `>` / `<=` `>=` | NaN → true / NaN → false (verify operand order) |
| `%` | `abs(a) mod abs(b)` on u32 after round-to-nearest; `b == 0` → 0 |
| `<<` `>>` | i32, count masked to 5 bits, `>>` arithmetic |
| `\|` `&` `~` | on i64 after round-to-nearest |
| int conversion | x87 `fistp`: round half to even; NaN / out of range → `i32::MIN`. `loop` count truncates instead |
| `loop(n, b)` | `n` truncated; `n < 1` → skipped; capped at 1 048 576; returns 0 |
| `while(b)` | repeats while `b` is true, at most 1 048 576 times; `while(c)(b)` = `while(c ? (b; 1) : 0)` |
| memory | `megabuf(i)` / `x[i]` (= `megabuf(x + i)`): index `fistp(i + 0.00001)` compared unsigned → negative is out of range; 128 × 64 K slots per effect. `gmegabuf(i)` / `gmem[i]`: 512 × 64 K, shared by the preset. Out of range → one shared dummy cell |
| registers | `reg00`..`reg99` (any case) are shared by the whole preset (per process in vis_avs) |
| `rand(x)` | MT19937 seeded `0x4141f00d`, `genrand % (int)max(floor(x), 1)`; one generator per engine (per process in vis_avs) |
| `sqrt` | `sqrt(abs(x))` |
| `sign` | tests the value rounded to f32: values that underflow f32 come back unchanged |
| `invsqrt` | the 0x5f3759df approximation + one Newton step (≈0.2 % error) |
| `min` / `max` | first operand when `x < y` or NaN (verify order) |
| `band` / `bor` | both operands always evaluated; strict `> 0.00001` |
| `getosc` / `getspec` | `vis_avs/avs/vis_avs/avs_eelif.cpp:62`, ported in `ops.rs` |
| not in corpus | `while`, `memset`, `memcpy`, `freembuf` (no-op), `stack_*`: implemented; `mem_*`, `__dbg_getstackptr`: return 0 |

Corpus run (`eel-corpus --run`): all 11 157 presets, init → frame → beat → point × 3, 4.5 s total, no panics.

## Oracle findings (M3, work in progress)

`crates/rvs-oracle` builds vis_avs' WDL-EEL2 for 32-bit x86;
`eel-oracle` runs every corpus preset through both (report:
`wiki/corpus/eel-oracle.md`). First results, **not yet fixed in rvs-eel**:

| probe | rvs | vis_avs | so |
|---|---|---|---|
| `a = (0/0 < 1)`, `b = (0/0 > 1)` | 1, 1 | 0, 0 | `<` / `>` with NaN are false, not true |
| `s = sign(0/0)` | −1 | 0 | `sign(NaN)` = 0 |
| `y = 0; y /= 0` | 0 | NaN | `x op= const` may use a non-flushing store (`nseel-compiler.c:3317`); plain `x = 1/0` still gives 0 |
| `min(0/0, 1)`, `max(0/0, 1)`, `-7 % 3`, `1/0 + 0` | match | match | |

Corpus: 9 678 presets identical after 7 runs per effect, 445 differ (first
difference: 24 cases "one side 0", 5 NaN, 33 both finite among the examples).

## Open (M3 oracle)

* [ ] The store-flush selection (`canHaveDenormalOutput`, `nseel-compiler.c:3115`, `:3317`, `:3340`).
* [ ] Fix NaN comparisons and `sign(NaN)` (see findings).
* [ ] Value of `loop(…)` / `while(…)` used as an expression; evaluation order inside assignments.
* [ ] Variable name length limit (`NSEEL_MAX_VARIABLE_NAMELEN` 128) and truncation.
* [ ] Assignment to non-places: currently a compile error (none in the corpus).
* [ ] AVS Trans Automation preprocessor: needed for 542 presets (4.9 %).
