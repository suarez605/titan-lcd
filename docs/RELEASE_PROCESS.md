# titan-lcd Release Process

**Status:** approved branching and deployment plan  
**Last updated:** 2026-12-04

This document defines how changes move from a GitHub issue to a Debian package
and a GitHub Release. Builds and publication run on **GitHub Actions**, not on
a maintainer's workstation.

Until `v1.0.0`, distribution consists of a `.deb` and checksums attached to
GitHub Releases. APT and AUR distribution is deferred to `v1.0.0`.

## 1. Branch model

| Branch | Purpose | Lifetime |
|---|---|---|
| `main` | Exact source of the latest public release | Permanent |
| `develop` | Integrated work for the next public version | Permanent |
| `feature/<issue>-<slug>` | One ticket or focused feature | Deleted after merge |
| `fix/<issue>-<slug>` | One ticketed bug fix | Deleted after merge |

Rules:

- Create every feature or fix branch from an up-to-date `develop`.
- Do not push directly to `main` or `develop`.
- Every ticket reaches `develop` through a reviewed pull request.
- Prefer squash merges for feature/fix pull requests into `develop`.
- Use a merge commit for the phase pull request from `develop` into `main`.
- Do not create version tags manually. The release workflows create them from
  the exact merge commit after validation.
- A hotfix process, if ever needed, must preserve these release guarantees and
  be documented before use.

Example:

```text
feature/1-versioned-three-slot-config ──┐
feature/2-event-routing ────────────────┼──> develop ──> phase PR ──> main
feature/3-three-slot-ui ────────────────┘       │                         │
                                                │                         │
                                  v0.1.0-dev.N draft releases       v0.1.0 public
```

## 2. Version model

The target public version is stored in `Cargo.toml` on `develop`.

At the start of a phase, a small preparation pull request updates the package
version and `Cargo.lock` to the phase target (for example, `0.1.0`). This PR
may also update roadmap status or release automation. Like every other merge
into `develop`, it can produce a development build.

### Development releases

Every merged pull request into `develop` produces a draft prerelease:

| Component | Example |
|---|---|
| Git tag and GitHub Release | `v0.1.0-dev.1` |
| Debian package version | `0.1.0~dev.1-1` |
| Asset | `titan-lcd_0.1.0-dev.1-1_amd64.deb` |
| Visibility | Draft prerelease, maintainers only |

The next development number is one greater than the highest existing
`v<base>-dev.N` tag. A concurrency group serializes development releases so two
merges cannot receive the same number. It uses `cancel-in-progress: false`, so
queued merges are not skipped. Tags are not reused during a phase.

A draft prerelease is hidden from public release listings, but its Git tag and
the repository source remain public in this public repository. A maintainer
can publish a selected draft as a normal prerelease if external testing is
needed.

### Public releases

When all phase issues are closed and the exit criteria are satisfied, a pull
request is opened from `develop` into `main`. Merging that PR starts the
production workflow. After checks and a manual `production` environment
approval, Actions creates:

| Component | Example |
|---|---|
| Git tag and GitHub Release | `v0.1.0` |
| Debian package version | `0.1.0-1` |
| Asset | `titan-lcd_0.1.0-1_amd64.deb` |
| Visibility | Public release, marked Latest |

The stable tag points to the `main` merge commit, not to an arbitrary later
commit on `develop`.

### Why Debian uses `~dev`

Debian version ordering is not SemVer ordering. In particular:

```text
0.1.0-dev-1   > 0.1.0-1        (wrong for a development build)
0.1.0~dev.1-1 < 0.1.0~dev.2-1 < 0.1.0-1
```

Using `~dev` ensures that installing a development package does not prevent an
upgrade to the final public package.

GitHub release asset names cannot contain `~`, so the `.deb` **filename**
replaces it with `-` while the Debian `Version` field keeps it:

```text
asset       titan-lcd_0.1.0-dev.1-1_amd64.deb
Version     0.1.0~dev.1-1
```

`apt` reads the `Version` field, not the filename, so upgrade ordering is
unaffected. `SHA256SUMS` references the filename exactly as published.

## 3. Automation by event

| Event | Automated behavior | Publication |
|---|---|---|
| Pull request into `develop` | Quality checks, release build, Debian package build and clean-install smoke test | None |
| Pull request `develop` into `main` | Same checks plus closed-milestone, target-version and hardware-note validation | None |
| Merge into `develop` | Calculate next development number, rebuild and validate, generate notes | Draft prerelease `vX.Y.Z-dev.N` |
| Merge into `main` | Rebuild and validate, then wait for environment approval | Approval requested |
| `production` approval | Create stable tag and upload tested assets | Public `vX.Y.Z` release |
| Manual `workflow_dispatch` with an existing **stable** tag | Build that exact tag and, after approval, publish it if absent | Recovery/bootstrap only |

`workflow_dispatch` is only offered by GitHub once the workflow file exists on
the default branch, `main`. Before the first stable release of a phase the
recovery path is therefore unavailable; recover a stuck development build by
fixing it through a new PR into `develop`, and recover a public release with
`gh release create` manually after verifying its tag target.

The same package is smoke-tested before publication. A release job downloads
the artifact produced by the packaging job rather than rebuilding an unrelated
binary.

### Jobs and responsibilities

1. **Quality**
   - `cargo fmt --check`
   - `cargo clippy --all-targets --all-features -- -D warnings`
   - `cargo test --all-features --locked`
   - `cargo build --release --locked`

2. **Package**
   - Compile in the pinned `rust:1.100.1-bookworm` container for a Debian 12
     compatibility baseline. Update this pin only through an explicit pull
     request that reruns the full build and installation matrix.
   - Stage `/usr/bin/titan-lcd`, README, license and example configuration.
   - Build the package with `dpkg-deb --build --root-owner-group`.
   - Inspect metadata and package contents.
   - Generate `SHA256SUMS`.

3. **Smoke test**
   - Install the exact `.deb` in a clean `ubuntu:24.04` container.
   - Run `titan-lcd --version` and `titan-lcd --help`.
   - Fail publication on dependency, metadata or execution errors.

4. **Publish development**
   - Runs only for pushes to the protected `develop` branch.
   - Computes the next development tag under a concurrency lock.
   - Verifies that the target commit matches the triggering merge commit.
   - Creates a draft prerelease and uploads the tested `.deb` and checksums.

5. **Publish production**
   - Runs only for pushes to protected `main`, or an explicitly approved
     recovery dispatch.
   - Uses the `production` environment and waits for maintainer approval.
   - Verifies that the `Cargo.toml` version equals the tag being created and
     stops without publishing if that stable tag/release already exists.
   - Accepts a manual recovery dispatch only for a tag matching `vX.Y.Z` with
     no development, release-candidate or other suffix. Development tags cannot
     be promoted through this path.

## 4. Required GitHub configuration

### Branch protection

Apply to both `main` and `develop`:

- Require a pull request before merging.
- Require the quality, package and smoke-test checks to pass. These are the
  job names emitted by `.github/workflows/build-and-release.yml`.
- Block force pushes and branch deletion.
- Do not require a specific number of approvals while the project has a single
  active maintainer, but still require the PR and checks.

Automatically delete head branches after feature/fix pull requests are merged.

### Environments and permissions

- `development`: no additional approval; creates draft prereleases only.
- `production`: requires explicit maintainer approval before a public release.
  While there is a single maintainer, **Prevent self-review remains disabled**
  intentionally: this is a manual publication gate, not an independent code
  review. If another maintainer joins, enable Prevent self-review and assign at
  least one reviewer who did not merge the phase PR.
- Workflow base permission is `contents: read`.
- Only the publication jobs receive `contents: write`.
- Never use `pull_request_target` to run untrusted PR code with a write token.
- No APT, AUR or OpenPGP secrets are needed for the initial `.deb` release
  pipeline.

## 5. Release notes and issue tracking

- Feature/fix pull requests use `Closes #<issue>` when they complete an issue.
  GitHub only auto-closes those references when the commit reaches the default
  branch (`main`), so issues are closed manually as soon as their PR is merged
  into `develop`. The `Closes` reference still links the work and closes it
  again harmlessly at the phase merge.
- For `vX.Y.Z-dev.1`, development release notes start at the previous public
  tag. For later development tags in the same phase, they start at the previous
  `vX.Y.Z-dev.N` tag, so pull requests from earlier phases are not repeated.
- Public release notes are generated from pull requests since the previous
  public tag and link the phase milestone.
- Every pull request records the checks performed and any hardware validation.
- Do not overwrite release assets with `--clobber` as part of normal operation.

## 6. Phase lifecycle

1. Start a phase preparation PR into `develop` with the target version in
   `Cargo.toml` and `Cargo.lock`.
2. For each ticket, branch from `develop`, implement, validate and open a PR
   back to `develop`.
3. Merge the ticket only after required checks pass. A draft development
   release is created automatically.
4. Optionally install the draft package on the physical Titan for integration
   testing.
5. When every issue in the milestone is closed and all phase exit criteria are
   documented, open the phase PR from `develop` into `main`.
6. After checks pass, merge the phase PR and approve `production`.
7. Verify the public release URL, assets, checksums and installation
   instructions.
8. Start the next phase by updating the target version on `develop`.

Draft development releases are retained for maintainer review during the
phase. Cleanup of old drafts or development tags is a separate maintenance
operation and is never performed automatically against a public stable
release.

## 7. Failure recovery

- **Quality or smoke-test failure:** no tag or release is created. Fix through
  a new pull request.
- **Development publication failure:** rerun only after checking whether a
  draft or tag was partially created. Any existing tag must point to the exact
  expected merge commit; otherwise stop and investigate.
- **Production publication failure:** do not delete and recreate the tag. Verify
  its target, repair the release metadata or missing assets, and keep the same
  source commit.
- **Broken development build:** fix through the next PR into `develop`, which
  creates a new development number.
- **Broken public build:** never silently replace it. Stop further production
  releases and document a corrective release plan. Do not merge unreleased
  `develop` work just to produce a patch. The current workflow does not define
  an emergency hotfix path from `main`; one must be documented and approved
  before it is used, as required by the branch rules above.
- **Accidental public release:** mark it as a prerelease while evaluating the
  impact; document any subsequent action in the release notes.

## 8. Local versus automated work

Local development is used for writing code, running tests and validating the
physical LCD. GitHub Actions performs all distributable builds and publication.
A workstation is never a required part of the release pipeline and its newer
system libraries cannot leak into a release binary.

Physical display checks cannot be performed by GitHub-hosted runners. They are
recorded manually in the phase PR before approving `production`.

## 9. Later distribution channels

The same immutable public release artifacts can later feed:

- An APT repository signed with a dedicated OpenPGP key.
- An AUR `PKGBUILD` that downloads and verifies the GitHub Release artifact.

Those channels are added only at `v1.0.0`. They must consume an existing
validated release rather than create a different package from another source
revision.
