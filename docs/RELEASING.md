# Releasing Stream

Stream ships through GitHub Releases. Pushing a `v*` tag runs
`.github/workflows/release.yml`, which builds, packages, checksums and publishes
everything.

## Repository

The project lives at [opencodepers/Stream](https://github.com/opencodepers/Stream).
`repository` in `Cargo.toml`, the badge at the top of `README.md` and this
document name it; update all three if it is renamed or transferred.

```sh
git clone git@github.com:opencodepers/Stream.git
```

## Pushing

Push `main`, and push tags by name: `git push --tags` would publish every old
tag at once.

A credential that pushes changes to `.github/workflows/` needs the `workflow`
scope as well as write access to the repository. The workflows themselves need no
personal token: CI uses the repository's own `GITHUB_TOKEN`, and the publish job
requests `contents: write`.

Optionally enable private vulnerability reporting (Settings → Code security) for
outside reporters, protect `v*` tags (Settings → Rules → Rulesets), and turn on
Dependabot alerts.

## Versioning

- `Cargo.toml` `version`, the git tag (`v0.1.0`) and the `CHANGELOG.md` heading
  must match. `tools/resolve-version.sh` checks all three, including that the
  checked out commit carries the tag, before the workflow builds anything.
- Tags are annotated: `git tag -a v0.1.0 -m "Stream 0.1.0"`.
- Pre-1.0, minor versions may change the scene JSON schema or keyboard
  behaviour. Describe breaking changes under `Changed` or `Removed` in the
  changelog.

## When to cut

Cut a release after every major dependency update, and after every batch of
updates. Do not wait for a feature milestone or for the changelog to look busier.

- Dependency-only updates are a patch release (`0.1.0` → `0.1.1`): name the bumped
  crates under `Changed` and say that no user-visible behaviour changed.
- A user-visible change is a minor release, because pre-1.0 minor versions may
  change the scene schema or keyboard behaviour.
- A major GitHub Actions bump is proven only by a tag build. `CI` does not run
  `release.yml`, so merge the action PRs as one batch and cut the release that
  exercises the new action versions.
- Nothing in a release may be reused: a published tag stays where it is. If that
  release needs another attempt, run its build again with `workflow_dispatch`
  instead of moving the tag.

## Cut a release

```sh
# 1. Bump Cargo.toml and add the CHANGELOG section.
cargo fmt --all --check
cargo clippy --locked --all-targets
cargo test --locked
cargo check --locked --all-targets

# 2. Commit and tag the next version. Never reuse or force a tag that exists.
git add -A
git commit -m "release: v0.2.0"
git tag -a v0.2.0 -m "Stream 0.2.0"

# 3. Publish.
git push origin HEAD:main
git push origin v0.2.0
```

`HEAD:main` pushes the current branch to the remote's `main`; it works from a
Freebuff branch without creating a local `main`. Use `git push origin main` only
if you have a local `main` checked out.

The tag push runs the release workflow, which:

1. builds `Stream` for Windows x64, Linux x64 and macOS arm64;
2. packages each binary with `README.md`, `LICENSE`, `THIRD_PARTY.md`,
   `CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md`, `docs/RELEASING.md`, the
   README images, the Pretendard OFL text and a `SHA256SUMS.txt`; the Windows
   package also carries the Python 3.12 embeddable runtime beside `Stream.exe`
   and is smoke-tested with its Python runtime isolated from the runner;
3. adds the standalone Windows executable `Stream-<version>-windows-x64.exe`;
4. adds source archives from `git archive`;
5. writes a combined `SHA256SUMS.txt`; and
6. creates the GitHub Release with notes from `tools/release-notes.sh`, listing
   the archives and the standalone exe when they were actually built.

CI and the release workflow pin Rust 1.100.1 and pin every action to a commit
SHA. Dependabot proposes updates for the actions.

## Re-run a release

Run the workflow manually (`workflow_dispatch`) with an existing tag. The publish
job updates the release and re-uploads assets with `--clobber`, so a failed
platform build can be retried without deleting the release.

## Build and package locally

From the repository root:

```sh
cargo build --locked --release
tools/package-release.sh target/release/stream 0.1.0 linux-x64 release
tools/release-notes.sh 0.1.0 release > release/RELEASE_NOTES.md
```

On Windows, run the same commands from Git Bash, fetch the Python 3.12
embeddable runtime, and pass its folder as the last argument:

```sh
cargo build --locked --release
tools/fetch-windows-python.sh target/windows-python-embed
tools/package-release.sh target/release/stream.exe 0.1.0 windows-x64 release target/windows-python-embed
```

`tools/package-release.sh` renames the Cargo binary to `Stream` (or `Stream.exe`),
copies in the README, license, notices, images and font license, writes a
`SHA256SUMS.txt`, and produces both a `.zip` and a `.tar.gz` when `zip` or `7z`
is available. It uses `sha256sum` or `shasum`, whichever the host provides.
For `windows-x64` it also requires the Python 3.12 runtime folder and copies
`python3.dll`, `python312.dll`, `python312.zip`, `python312._pth`, the support
DLLs and the PSF `LICENSE.txt` beside `Stream.exe`. The workflow checks the
archives and runs `Stream.exe --python-script tools/windows-python-smoke.py`
with no Python on `PATH` and no `PYTHONHOME` or `PYTHONPATH`.
`tools/release-notes.sh` reads the archives that actually exist, so a
Windows-only local bundle does not advertise Linux or macOS files.

`release/` is ignored by Git. CI is the canonical source of published binaries;
a local package is useful for testing and for a manual upload.

## Manual upload

If Actions is unavailable, build the release, package it, and attach the binary
archives, the source archives and `SHA256SUMS.txt` to a release in the GitHub UI
(the page's **Attach binaries** box). GitHub also generates source archives
automatically for every tag.

## Code signing

The Windows binary is unsigned, and the release notes say so. If signing is added
later, sign `Stream.exe` before packaging and document the certificate and
timestamp server here.
