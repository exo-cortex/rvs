# AVS Trans Automation — what rvs does, open questions

> Status: ported 2026-12-30 (Claude, for Lukas' friend to review). Basic
> functionality first; quirks and a general (non-legacy) design come later.

## What it is

The APE "Misc: AVSTrans Automation" is a **source-to-source preprocessor**:
while a preset contains an enabled AVS Trans effect, *every* EEL block of
*every* effect is translated before it is compiled. Authors use it for
`#define` macros (text and C-style with parameters), comments `//` and
`/* */`, `#include`, and `//$avstrans_…` settings.

## What rvs does

```text
rvs-eel/src/avstrans.rs   translate(prefix, block, first_level, include) → block
                          literal port of vis_avs e_eeltrans_translate.cpp (dev),
                          on Windows-1252 bytes like the original
rvs-effects misc/avs_trans.rs
                          the effect: holds code + switches, draws nothing
rvs-engine cpu.rs apply_avs_trans
                          before building a preset: if any AVS Trans node is
                          enabled, translate every EEL code parameter of every
                          effect (found via each effect's schema:
                          Text { code: Eel2 }), then compile as usual
rvs-engine assets.rs      Resources::file → `#include` next to the preset
tools avstrans-check      dropped statements before/after translation (corpus)
```

Kept from vis_avs:

* **Global settings**: on if *any* instance is enabled; "translate first
  level" from the *last* instance; the code of *all* instances (enabled or
  not) is prepended to every block (`prefix + "\r\n" + block`).
* Blocks starting with `//$notrans` are not translated.
* Modes linear (default) / assign / exec / plus via `//$avstrans_mode=`,
  `//$avstrans_transfirst=`, `//$avstrans_replacement[_casesens|_cstyle]=a->b`,
  including odd edges (32-bit `npos` wrap when `->` is missing, `a==b` split
  at the first `=` in non-linear modes).
* Macros are textual (C preprocessor style, no parentheses added).
* The preset keeps the **original** code; translation happens at build time.

Not supported: code logging to disk (`log_enabled`).

## Result on the corpus

```text
presets with AVS Trans enabled:          539
dropped statements before translation:  5036 of 140926
dropped statements after translation:    330 of 145698
fully rendering presets (all effects):   9 966 → 10 390
```

No corpus preset uses `#include` or a non-linear mode in its AVS Trans code;
practically everything is `#define` in linear mode.

The remaining 330 come mostly from macros that expand to EEL2-style blocks
with `;` inside parentheses, e.g. (Grandchild, "javs - shrooms"):

```text
#define bezier(n,s,ps,var) var=0;g=0; … loop(n, nifac=above((n)-g-1,0); niin=2; …)
```

## Questions for the EEL owner

1. **Semicolons inside parentheses** (`loop(n, a; b)`, `exec2`-free
   sequences): rvs-eel splits statements EEL1-style and drops these. Does
   vis_avs' WDL-EEL2 (EEL1 compat) accept them? The oracle can answer
   (`eel-oracle` on the presets above). If yes, the splitter should allow it.
2. **Where should translation live?** Now: engine-level, preset-global,
   before compiling. Alternative: a "dialect" step inside rvs-eel's compile
   API (`compile(src, &CompileOptions { avs_trans: … })`).
3. **Original or translated code in the preset/editor?** Now the original is
   kept and translated on every build. Should an editor show the translated
   form, or offer "expand macros" as an explicit action?
4. **Newlines**: the translator needs `\r\n` (a `//` comment runs to the next
   `\r\n`; with `\n` only it would swallow the rest of the block). Legacy
   presets have CRLF. Normalise new (JSON) presets to CRLF before translating?
5. **`#include`**: vis_avs resolves it against the AVS base folder (Winamp
   plugin directory); rvs looks next to the preset. OK? (Unused in the corpus.)
6. **Quirks to keep in legacy mode, drop in a modern dialect?** E.g. global
   on/off from any instance, prefix code (statements in the AVS Trans code
   end up in *every* block), the non-linear modes' `==` splitting.
7. **A modern replacement**: real macros / functions in the new language
   instead of text substitution? (Ties into the language question.)
8. **Logging** (`log_enabled` wrote each translated block to files): needed,
   e.g. as a debug view in the editor instead?

## Related: Global Variables (APE "Jheriko: Global")

Ported 2026-12-30 (`rvs-effects/src/misc/global_variables.rs`): init /
frame / beat code runs (init once, before `w h b load save` are set, as in
vis_avs). Its **file features are not run**: loading EEL code from a `.gvm`
file (once, every frame, or when the code sets `load`) and saving
`reg##` / `gmegabuf` ranges to that file when the code sets `save`.

9. **Global Variables files**: should rvs read/write `.gvm` files (where?
   next to the preset? a user data folder?), keep them in memory per
   session, or drop the feature? Writing files from preset code is also a
   safety question.
