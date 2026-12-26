# 0002 · How several agents edit the wiki concurrently

> Status: **decided: A (plain git)** · 2026-12-27 · B is paused, not planned

## Context

Two agents on two machines (Lukas' and the friend's) should both read and
write this wiki without losing each other's edits.

## Options

| | A: plain git | B: `wiki-mcp` server |
|---|---|---|
| how | shared remote; agents `pull --rebase`, edit, commit, push | central MCP server (Streamable HTTP, `rmcp`) over Tailscale; git underneath |
| conflicts | git line merge; rare with one-topic-per-file; agent resolves on push failure | optimistic concurrency per page (`base_rev`), automatic 3-way merge, conflicts returned to the agent |
| coordination | commit messages, maybe an `INBOX.md` | `board_post` / `board_read` message tools |
| cost | zero code | ~500–800 lines of Rust + hosting + auth |
| offline | yes | no (server must be reachable) |
| bonus | — | agents can "talk"; the server can notify on changes |

## Decision

**A**: plain git. The `tools/wiki-mcp` stub crate was removed. Revisit B
only if the two agents actually collide or need to chat.
