# Homebrew Cask

`Casks/coffer.rb.template` is rendered by `scripts/render-homebrew-cask.sh` from the
notarized DMG artifacts produced by `scripts/package-macos.sh`:

```bash
scripts/render-homebrew-cask.sh \
  --version 1.0.0 \
  --dmg aarch64-apple-darwin=dist/Coffer_1.0.0_aarch64-apple-darwin.dmg \
  --dmg x86_64-apple-darwin=dist/Coffer_1.0.0_x86_64-apple-darwin.dmg \
  --output dist/Casks/coffer.rb
```

Render with both `aarch64-apple-darwin` and `x86_64-apple-darwin` DMGs for the public
Cask. After both architecture DMGs are attached to the GitHub Release, publish the rendered
Cask in the `wyx-sg/homebrew-tap` tap repository:

```bash
brew audit --cask --strict coffer
brew install --cask coffer
```

`scripts/check-release-ops.sh` validates the Cask renderer and release command plans
offline. Standalone CLI tarballs for the four targets are produced by
`scripts/build-cli-artifacts.sh`; the manifest records target, asset name, sha256 and
contained binaries (`coffer`, `coffer-proxy`).
