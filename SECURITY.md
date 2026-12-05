# Security policy

Stream is pre-1.0. Only the latest release and the current `main` branch receive
fixes.

## Reporting a vulnerability

Open the repository's **Security** tab, choose **Advisories**, then **New draft
security advisory**, and describe the issue there. Do not open a public issue for
a suspected vulnerability.

Include the Stream version (the release archive name or `git describe`), your OS
and GPU, and the smallest file or scene that reproduces the problem. If a model
file is sensitive, describe its structure instead of attaching it.

## Scope

Stream is a local desktop application. It has no network, account, telemetry or
auto-update code. The parts most exposed to untrusted input are:

- the OBJ, STL, glTF/GLB and FBX importers in `src/import.rs`;
- scene JSON parsing in `src/graph.rs`;
- file writes for scene save, OBJ export and `--shot` captures.

Import limits and parsing rules are described in the README's Status section
and covered by the importer tests. Reports about a GPU driver or window-system
bug should go to the driver or platform vendor; tell us if Stream can avoid
triggering it.

## Verifying downloads

Every release archive contains `SHA256SUMS.txt`, and the release page has a
combined checksum file. The Windows build is unsigned. If that is a concern,
build from the tagged source with `cargo build --release`.
