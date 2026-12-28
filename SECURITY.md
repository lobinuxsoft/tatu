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
- `launcher/` — the Godot launcher that runs from the cartridge
- Everything Tatu reads from outside — store manifests, Steam's config files, downloads

**Out of scope**:

- Third-party dependencies — report upstream
- The Wine / Proton compatibility stack itself

## Security Considerations

Tatu performs operations that overlap with security-sensitive surfaces:

- **Changes to installed games**: the PC tab can swap DLLs in a game's folder (OptiScaler, DLSS). Each file it replaces is backed up inside the game folder, so it can be reverted.
- **Anti-cheat aware**: if a game's folder shows an anti-cheat (EasyAntiCheat, BattlEye and others), Tatu won't change its DLLs until the user confirms they understand the risk. It does not attempt bypasses.
- **Network use**: Tatu talks to the stores and services a feature needs (Steam, Epic, GOG, SteamGridDB, HowLongToBeat, PCGamingWiki, Android platform-tools from Google) and checks GitHub Releases for its own updates, which are verified against a signing key before they install. It opens no listening ports, has no remote-control hooks and uploads no telemetry. "Reportar un problema" only opens a pre-filled GitHub form in the browser, after hiding stored keys, tokens, account names, Steam IDs and home paths (`src-tauri/src/issue_report.rs`).

### Hardening Against Bad Input

A malformed file, server response or message should give an error, never close the app (#381):

- **No panics in app code**: the workspace denies `unwrap`, `expect`, `panic!` and unchecked indexing through Clippy lints (`Cargo.toml`, `clippy.toml`). Tests may still use them. CI runs Clippy over the whole workspace.
- **Bounded allocation**: sizes and counts read from a file (Epic manifests) can't reserve more memory than the data could hold.
- **Fuzzing**: `fuzz/` has `cargo-fuzz` targets for Epic's binary manifest and Steam's `localconfig.vdf`. They run locally on nightly, not in CI. Each crash found gets a regression test with the smallest input that triggers it.
- **Reproducible builds**: `Cargo.lock` is tracked.

### Current Limitations

- Dependencies are not yet checked with `cargo audit` in CI, and GitHub Actions are referenced by version tag rather than pinned commit.
- The Windows-only code paths (`cfg(windows)`) are built in CI but not linted there.
- Fuzzing is manual: a regression would only show up when someone runs the targets again.

### Best Practices for Users

1. Don't use OptiScaler or DLSS swaps in games you play online
2. Keep the application updated

## Recognition

Contributors who responsibly report valid issues will be credited in release notes (unless they prefer anonymity).
