# Homebrew Cask

`Casks/coffer.rb.template` is rendered by `scripts/render-homebrew-cask.sh` from the
notarized Apple Silicon DMG artifact produced by `scripts/package-macos.sh`:

```bash
scripts/render-homebrew-cask.sh \
  --version 1.0.0 \
  --dmg dist/Coffer_1.0.0_aarch64-apple-darwin.dmg \
  --output dist/Casks/coffer.rb
```

The Cask targets Apple Silicon (`depends_on arch: :arm64`) only. After the DMG is
attached to the GitHub Release, publish the rendered Cask in the `wyx-sg/homebrew-tap`
tap repository (or let `.github/workflows/release.yml` run this with
`HOMEBREW_TAP_TOKEN`):

```bash
GH_TOKEN=<tap-token> scripts/publish-homebrew-cask.sh \
  --version 1.0.0 --cask dist/Casks/coffer.rb --tap-repo wyx-sg/homebrew-tap

brew audit --cask --strict coffer
brew install --cask coffer
```

`scripts/check-release-ops.sh` validates the Cask renderer and release command plans
offline. The standalone Apple Silicon CLI tarball is produced by
`scripts/build-cli-artifacts.sh`; the manifest records target, asset name, sha256 and
contained binaries (`coffer`, `coffer-proxy`).
