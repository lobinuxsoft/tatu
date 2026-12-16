# tatu-updater

Checks GitHub for the latest Tatu release and, when the user presses
**Actualizar**, downloads the asset this copy was installed from
(`Tatu.AppImage`, `tatu-tracker-linux-amd64.tar.gz` or
`tatu-tracker-windows-amd64.zip`), verifies it and swaps it in place.
Tracking issue: #384.

## What gets verified

1. The asset's SHA-256 against `checksums-sha256.txt` from the same release.
2. A [minisign](https://jedisct1.github.io/minisign/) signature
   (`<asset>.minisig`) made with the release key. Its trusted comment must read
   `tatu <tag> <asset>`, so an older release's file can't be replayed as a new one.

No signature or no public key means no install: the app still says a new
version exists and links to the release page.

## One-time key setup (maintainer)

```sh
minisign -G -W -p minisign.pub -s minisign.key
```

- Add the **whole contents** of `minisign.key` as the repository secret
  `MINISIGN_SECRET_KEY`. `release.yml` signs the three assets with it after
  building them. Keep the file somewhere safe and out of git.
- Replace `crates/tatu-updater/minisign.pub` with the generated public key and
  commit it. Builds made after that can verify updates; builds made before it
  can't, so the first signed release still has to be installed by hand.

Rotating the key means shipping a release that embeds the new public key,
signed with the old one.

## Rollback

The replaced AppImage or binary (and `vendor/`) is kept next to it with a
`.old` suffix until the new version starts once, then removed by
`cleanup_leftovers`.
