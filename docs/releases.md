# Client release delivery

EQFAUCET-7 is in progress. No release or package-manager channel has been published. Do not advertise installation commands as working until their publication and installation gates pass.

## Archives and source identity

The `Client packages` workflow rehearses on pull requests or manual dispatch. A version tag runs the same preparation, native build, tests, extraction and packaged-CLI tests. Tag publication additionally requires that the tagged revision is already on `main` and that the tag equals the workspace version. Native targets are Linux x64/ARM64, macOS x64/ARM64, and Windows x64 MSVC. Linux archives are built on Ubuntu 24.04; macOS builds are tested on macOS 15. Windows ARM64 is deferred.

`scripts/release.py source` snapshots a clean committed checkout and vendors every Cargo dependency. The source archive carries `Cargo.lock`, pinned toolchain, build scripts, all dependency source/licenses, and a dependency inventory. Native jobs build and test offline from this exact archive. They package the executable, application/HashWX license texts, notices, inventory, build identity, and the exact corresponding-source URL/hash. Users can replace HashWX and rebuild/relink the application without a project signing key.

The packaged binary itself runs the CLI HTTP integration tests after extraction. Metadata generation rejects missing targets, mixed revisions, mismatched versions or wrong source hashes. It emits `SHA256SUMS`, `release.json`, `Formula/eqty-faucet.rb` and `bucket/eqty-faucet.json` from those tested archives. Versioned source and binaries are release assets together; do not delete corresponding-source assets while distributing binaries.

Release actions are pinned by commit. Tag runs attest source, binaries and channel metadata with GitHub's provenance action. Before publishing, the workflow verifies each archive's checksum, provenance signer workflow, source revision, tag and hosted-runner identity. It creates a draft release, checks uploaded filenames, then publishes. A partial failure leaves the release for explicit reconciliation; do not overwrite versioned assets or move a published tag.

Configure a protected `client-release` GitHub environment and tag protections before the first public tag. The repository currently has no channel publishing secrets or variables configured. GitHub release uploads and provenance use the workflow's scoped `GITHUB_TOKEN`/OIDC, not a stored personal token.

## Homebrew and Scoop

Keep the generated `Formula/eqty-faucet.rb` and `bucket/eqty-faucet.json` in this monorepo. Once a release is published, review the release-generated files and commit them to these paths on `main`. That metadata commit points to the original tested source revision in `release.json`; it does not rebuild the binaries. Never insert placeholder checksums or expose manifests before their immutable archive URLs exist.

Homebrew can use this monorepo through an explicit remote URL; no separate `homebrew-*` repository is needed. After publishing and committing the formula:

```sh
brew tap eqty-dao/faucet https://github.com/eqty-dao/faucet.git
brew install eqty-dao/faucet/eqty-faucet
brew upgrade eqty-dao/faucet/eqty-faucet
```

After publishing and committing the Scoop manifest:

```powershell
scoop bucket add eqty https://github.com/eqty-dao/faucet.git
scoop install eqty/eqty-faucet
scoop update eqty-faucet
```

Both definitions download immutable versioned native archives and check their SHA256. They have no installation shell script, installer hook, privilege escalation, daemon or automatic mining. The user's package manager must already be installed. Validate installation, version, bounded mining against the local fixture, license/source accessibility and upgrades on each channel before marking this story complete.

Official references: [Homebrew taps](https://docs.brew.sh/Taps), [Homebrew tap maintenance](https://docs.brew.sh/How-to-Create-and-Maintain-a-Tap), [Scoop buckets](https://github.com/ScoopInstaller/Scoop/wiki/Buckets/), [GitHub attestation verification](https://cli.github.com/manual/gh_attestation_verify).

## Remaining publication gates

- Add and validate signed Debian source packaging for a confirmed Launchpad owner/PPA and supported Ubuntu series. PPA builders must build from vendored source using archive-provided compilers, without Rustup/network downloads during the build. Verify native amd64/arm64 builds and actual APT installation/upgrade.
- Publish `eqty-faucet-protocol`, `eqty-faucet-pow`, `eqty-faucet-client`, then the `eqty-faucet` CLI crate in dependency order. All four names returned unregistered from crates.io on 2026-11-29; this does not reserve them. Registry authentication/trusted publishing and account ownership still need to be configured and verified. Dry-run dependency resolution requires already published dependencies; do not bypass it with altered manifests.
- Publish the tested GitHub Release and commit its generated channel definitions; test Homebrew and Scoop installation and upgrades against the actual release URLs.
- Keep final live service receipt verification in EQFAUCET-6. Releasing a client does not prove a funded faucet exists.
