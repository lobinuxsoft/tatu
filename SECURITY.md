# Security Policy

## Supported Versions

| Version | Supported |
|---------|-----------|
| Latest | Yes |
| Older | No |

As an early-stage project, only the latest version receives updates.

## Reporting a Concern

If you discover a potential security issue, please report it responsibly:

1. **Do NOT** open a public issue
2. **Do** contact the maintainer privately via [GitHub Discussions](https://github.com/lobinuxsoft/tatu/discussions) (private message) or [GitHub Security Advisories](https://github.com/lobinuxsoft/tatu/security/advisories/new)
3. Include as much detail as possible to help reproduce and understand the issue

## Response Timeline

- **Acknowledgment**: Within 72 hours
- **Initial assessment**: Within 1 week
- **Resolution timeline**: Depends on complexity, communicated after assessment

## Scope

This policy applies to:

- `tatu-tracker` — the Tauri desktop application (Tauri commands, IPC, persisted state)
- `tatu-bridge` — the Win32 worker running under Wine (`OpenProcess` / `VirtualAllocEx` / `WriteProcessMemory` / `ReadProcessMemory` against the game)
- `tatu-launcher` — the Linux Steam compatibility tool that delegates to the user's real Proton
- `cheat-runtime` — the Linux ptrace backend (`/proc/<pid>/mem` access)
- `.CT` table parsing — untrusted input handling

**Out of scope**:

- Third-party dependencies — report upstream
- Cheat-table contents authored by third parties (`.CT` files distributed elsewhere) — Tatu only parses them, it does not vouch for their behavior
- The Wine / Proton compatibility stack itself
- Cheat Engine upstream (`ce-launcher` only invokes it under a sandboxed prefix)

## Security Considerations

Tatu performs operations that overlap with security-sensitive surfaces:

- **Cross-process memory writes**: `tatu-bridge` issues `WriteProcessMemory` against the game it co-launched. The bridge does not target processes the user did not explicitly opt into via `~/.config/tatu/launcher.toml`.
- **Steam compatibility tool**: `tatu-launcher` runs under the user's Steam session. It defers to a real Proton specified in `launcher.toml` — never silently substitutes an unverified Proton.
- **`.CT` import**: `.CT` files are XML and may contain Lua snippets. Tatu's parser does not execute Lua; auto-assembler payloads are parsed to the runtime's typed IR and executed only on user toggle.
- **Anti-cheat aware**: games with EAC / BattlEye / Vanguard / VAC are detected and refused — Tatu does not attempt bypasses.
- **Network use**: Tatu talks to the stores and services a feature needs (Steam, Epic, GOG, SteamGridDB, HowLongToBeat, PCGamingWiki, Android platform-tools from Google) and checks GitHub Releases for its own updates, which are verified against a signing key before they install. It opens no listening ports on the network (the Mono collector's socket is loopback only), has no remote-control hooks and uploads no telemetry. "Reportar un problema" only opens a pre-filled GitHub form in the browser, after hiding stored keys, tokens, account names, Steam IDs and home paths (`src-tauri/src/issue_report.rs`).

### Hardening Against Bad Input

A malformed file, server response or message should give an error, never close the app (#381):

- **No panics in app code**: the workspace denies `unwrap`, `expect`, `panic!` and unchecked indexing through Clippy lints (`Cargo.toml`, `clippy.toml`). Tests may still use them. CI runs Clippy over the whole workspace.
- **Bounded allocation**: sizes and counts read from a file (Epic manifests, `readmem` in cheat tables) can't reserve more memory than the data could hold.
- **Fuzzing**: `fuzz/` has `cargo-fuzz` targets for the cheat-table script parser, `.CT` import, saved cheat manifests, the Mono collector's wire protocol, Epic's binary manifest and Steam's `localconfig.vdf`. They run locally on nightly, not in CI. Each crash found gets a regression test with the smallest input that triggers it.
- **Reproducible builds**: `Cargo.lock` is tracked.

### Current Limitations

- Dependencies are not yet checked with `cargo audit` in CI, and GitHub Actions are referenced by version tag rather than pinned commit.
- The Windows-only code paths (`cfg(windows)`) are built in CI but not linted there.
- Fuzzing is manual: a regression would only show up when someone runs the targets again.

### Best Practices for Users

1. Only import `.CT` files from sources you trust
2. Keep your `launcher.toml` private — it lists which games are opted in
3. Do not enable Tatu against multiplayer games even if Steam doesn't flag them
4. Keep the application updated

## Recognition

Contributors who responsibly report valid issues will be credited in release notes (unless they prefer anonymity).
