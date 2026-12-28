# Working on rvs (for agents and humans)

Read `ARCHITECTURE.md` first. The wiki (`wiki/`) holds per-effect knowledge;
update it when you learn something about an effect.

## Must

* Run `cargo fmt`, `cargo clippy --all-targets` and `cargo test` before you
  call a change done. Clippy pedantic is on; fix warnings or `#[allow]` them
  with a reason comment.
* Effects follow the control/pixel split (`wiki/decisions/0001`): `prepare`
  never touches pixels; pixel work goes in `impl Pixels<Cpu>` / `impl Pixels<Gpu>`.
* Numeric widths come from `rvs_core::types` (`AvsInt`, `ScreenCoordinate`, …),
  never hard-coded `i64`/`u32` for those domains. Identities are newtypes.
* No global mutable state. Legacy globals become `FrameCx` fields.
* Bit-exactness: the **original AVS 2.81** is the reference (vis_avs' first
  commit); port its arithmetic literally (truncation order, saturation, fixed
  point) and cite the source. Every intentional difference goes into
  `wiki/legacy/deviations.md`.
* Libraries use `thiserror`; `anyhow` only in `apps/`. No `unwrap()` outside tests.
* `unsafe` only in crates that opt out of the lint, each block with `// SAFETY:`.

## Style

* Match the surrounding code: comment density, naming, module shape
  (`Config` → `Effect` → `Pixels<Cpu>` → tests).
* Docs: prefer `tree` and ASCII diagrams and tables over long prose.
* Wiki edits: see `wiki/README.md` (one topic per file, mark guesses with **(verify)**).

## Layout cheat sheet

```text
rvs-core      traits, types.rs, Px, params        (no I/O, no GPU)
rvs-protocol  Command/Query/Event                 (all clients)
rvs-effects   legacy effects, CPU reference
rvs-gpu       wgpu backend + fusion
rvs-engine    runtime, command loop, backend choice
```
