# Tools for writing idiomatic Rust with agents

> Status: draft · 2026-12-26 · Web research; community items are unreviewed.

## Built in (use always)

| tool | why |
|---|---|
| `cargo clippy --all-targets` with workspace `pedantic` | the strongest idiom teacher; agents fix warnings reliably |
| `cargo fmt` | no style debates |
| `cargo test` / `cargo nextest` | fast feedback |
| `#[deny(unsafe_code)]`, `#[non_exhaustive]`, newtypes | encoded in `Cargo.toml` lints and `CLAUDE.md` |

## Agent integrations

| item | what | note |
|---|---|---|
| rust-analyzer LSP plugin/skill for Claude Code | diagnostics, go-to-definition, references | several community packages ("rust-analyzer-lsp", lspmux-rust-cc with MCP tools `rust_diagnostics`, `rust_code_actions`) |
| zhanghandong/rust-skills | coding-guidelines, code navigator skills | community; review before installing |
| affaan-m/everything-claude-code `rust-patterns` | idiom skill | community |
| awesome-copilot `rust-mcp-server-generator` | scaffolds MCP servers with `rmcp` | handy for `rvs-mcp` |

All community skills are small projects. Read the `SKILL.md` before installing.
Our own `CLAUDE.md` is the primary instruction set.

## Crates for agent-facing pieces

* `rmcp`: the **official** Rust MCP SDK (stdio and Streamable HTTP server
  transports). Note that `rust-mcp-sdk` is a different, community crate.
* `schemars`: derive JSON schemas (for MCP tool inputs) from Rust types, or
  generate them from `ParamSpec`.

## References

* Rust API Guidelines (naming, interoperability, type safety, future-proofing).
* Burn source (`burn-fusion`, `burn-cubecl-fusion`) for the fusion architecture (PLAN.md).

Sources found during research: mcp.so/skills/rust-best-practices,
claudemarketplaces.com/skills/category/rust, skills.sh (rust-analyzer-lsp),
docs.rs/crate/rmcp, docs.rs/burn-cubecl (fusion.rs).
