# Contributing to titan-lcd

Development is organized around the issues and milestones in
[GitHub Projects](https://github.com/users/suarez605/projects/3). The complete
branching and publication rules are in
[docs/RELEASE_PROCESS.md](docs/RELEASE_PROCESS.md).

## Start a ticket

1. Pick an open issue from the active milestone and coordinate assignment
   before starting work.
2. Update your local `develop` branch.
3. Create one branch per issue:

   ```bash
   git switch develop
   git pull --ff-only
   git switch -c feature/1-versioned-three-slot-config
   ```

   Use `feature/<issue>-<short-slug>` for features and
   `fix/<issue>-<short-slug>` for bug fixes.

4. Keep the change focused on that issue. Write code, comments and user-facing
   documentation in English.

## Validate the change

Run the relevant checks before opening a pull request:

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features --locked
cargo build --release --locked
```

Add fixture-based tests for parsers and providers. Record any physical LCD or
desktop-session verification in the pull request because GitHub Actions cannot
test the physical Titan.

## Open the pull request

- Target **`develop`**, not `main`.
- Use a clear title following the existing conventional-commit style.
- Include `Closes #<issue>` when the PR completes the ticket.
- Describe the behavior change, tests and any hardware validation.
- Keep the branch up to date with `develop` and resolve review findings before
  merging.

Do not push directly to `main` or `develop`. Do not manually create version
tags or upload release binaries.

## What happens after merge

- Merging a ticket into `develop` triggers an automated draft prerelease such
  as `v0.1.0-dev.1`.
- When a phase is complete, a maintainer opens a PR from `develop` into `main`.
- Merging that phase PR and approving the `production` environment publishes
  the stable release automatically.

See [docs/DEVELOPMENT_PLAN.md](docs/DEVELOPMENT_PLAN.md) for phase scope and
exit criteria, and [docs/RELEASE_PROCESS.md](docs/RELEASE_PROCESS.md) for
versioning, automation and recovery rules.
