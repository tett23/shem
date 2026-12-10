# Contributing to shem

[日本語](CONTRIBUTING.ja.md)

This English version is canonical.
CONTRIBUTING.ja.md is a machine translation of it.

## Development environment

Use the Rust toolchain of `rust-toolchain.toml`; rustup picks it in the repository, and `rustup toolchain install` installs it.
Install [adr-guard](https://github.com/tett23/adr-guard) v0.13.1 or later, and enable the git hooks after cloning.
The setting is not stored in the repository, so run it in every clone.

```sh
cargo install --git https://github.com/tett23/adr-guard --tag v0.13.1
git config core.hooksPath .githooks
```

CI runs these checks on Linux (x86-64 and aarch64) and on macOS (aarch64):

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

The JPEG 2000 conformance test compares the decoder with the conformance codestreams of ISO/IEC 15444-4 ([ADR 0082](docs/adr/0082-download-jpeg-2000-conformance-codestreams.md)).
Its files are not in the repository: their terms grant no right to use them other than for the JPEG 2000 standard, as the fetched `COPYRIGHT` states.
The script fetches them (about 52 MB) into `tests/fixtures/jpx/conformance/` and checks their SHA-256; the test is ignored by a plain `cargo test`.
CI runs it on Linux (x86-64).

```sh
sh scripts/fetch-jpx-conformance.sh
cargo test --locked --test jpx_conformance -- --ignored
```

## How a change is made

1. Write an ADR and have it reviewed. Do not commit the ADR before the review.
2. Write the tests of the ADR's test design, and see them fail.
3. Implement the change, and make the tests pass.
4. Update docs/specifications.md and the README in the same pull request.
5. Push a branch and open a pull request.
6. When CI passes, merge it into `main` with a merge commit (`--no-ff`).

Fixes of typos and of documents that do not change the specification need no ADR.

## Scope

v0.1 reads only the subset of PDF that the current Golem writes.
v1 aims to be a general-purpose PDF rasterizer.
A change that widens the scope, whether to follow Golem or to move toward v1, starts with an ADR.
The plan of each version is in [docs/roadmap.md](docs/roadmap.md).

## ADRs

- ADRs are in `docs/adr/`, named like `0001-scope-and-determinism.md`: a sequential number and a readable kebab-case name.
- An ADR has exactly one status line, `Status: <token>`. The token is `proposed`, `accepted`, `accepted-pending`, `superseded-pending`, `rejected`, `discarded`, `deprecated`, or `superseded [<changes>]` with a JSON array of changes ([ADR 0032](docs/adr/0032-update-adr-guard-to-v0.13.1.md)).
- Commit a new ADR with `Status: proposed`, and accept it in a later commit by changing the status to `accepted` or `accepted-pending`. adr-guard checks the status transitions in the pre-commit hook and in CI.
- A committed ADR does not change, except for its status line and its links. adr-guard enforces this in the pre-commit hook and in CI. To change a decision, write a new ADR that supersedes the old one.
- When a new ADR replaces part of an old one, set the status of the old ADR to `superseded [{"part":"<part>","by":["docs/adr/<new ADR>.md"]}]`. Use `null` as the part when the whole ADR is replaced. `adr-guard trace` follows these changes.
- No two ADRs share a number. CI checks this with adr-guard ([ADR 0017](docs/adr/0017-update-adr-guard-to-v0.10.0.md)).
- To discard an ADR, set its status to `discarded` and write the reason in docs/specifications.md.
- An ADR refers to source code by a GitHub URL that contains a commit hash. `main` is never rebased, so such a URL does not change.
- An ADR lists the references used for its decision at its end.
- After writing an ADR or a document, run `adr-guard links --fix` to add links to ADR references.

## Languages

- Commit messages, release notes and the CHANGELOG are written in English.
- ADRs and docs/specifications.md are written in Japanese.
- README.md and CONTRIBUTING.md are written in English, and the English version is canonical. README.ja.md and CONTRIBUTING.ja.md are machine translations of them. A commit that changes an English version updates its translation in the same commit.
- The commit-msg hook and CI check this ([ADR 0008](docs/adr/0008-english-canonical-readme-and-contributing.md)). When a change does not affect the translation, such as a fix of a link, add the trailer `Translation-Unchanged: <reason>` to the last paragraph of the commit message.

## Code

- Prefer a functional style in Rust.
- Do not add a dependency for what can be written here without license problems. Write it here, with tests as thorough as those of the original.
- The rendering uses integer and fixed-point arithmetic only, so that its output is the same on every machine. Do not use floating-point numbers on the path from the input to the pixels.
- Do not rerun a flaky test until it passes. Find the cause and fix it.

## Fuzzing

The fuzz targets are the functions of `tests/fuzz/targets.rs`, built by the crate in `fuzz/` ([ADR 0081](docs/adr/0081-coverage-guided-fuzzing.md)).
A scheduled workflow runs them every day; pull requests do not run them.
To run a target locally, install cargo-fuzz 0.13.2 and run it from the root of the repository with the toolchain of `rust-toolchain.toml`.
The targets are `render`, `inflate`, `ccitt`, `jbig2`, `jpeg`, `jpx`, `content` and `image`.

```sh
cargo install --locked cargo-fuzz@0.13.2
cargo fuzz build -O -a -s none
sh scripts/ci/fuzz-seeds.sh jpx /tmp/seeds/jpx
cargo fuzz run -O -a -s none jpx fuzz/corpus/jpx /tmp/seeds/jpx -- \
  -max_total_time=60 -timeout=10 -rss_limit_mb=2048 -max_len=2097152
```

When a target finds an input, libFuzzer writes it to `fuzz/artifacts/<target>/`; the scheduled workflow uploads that directory as an artifact.
To add a found input to the regression tests:

1. Reproduce it with `cargo fuzz run -O -a -s none <target> <input>`.
2. Put the input in `tests/fixtures/fuzz/<target>/`, and see `cargo test --test fuzz_regressions` fail.
3. Fix it. A fix that only turns a panic into an error the specification already defines is made under [ADR 0081](docs/adr/0081-coverage-guided-fuzzing.md); a new limit or a change of behavior starts with a new ADR.
4. If it is not fixed yet, put the input in `tests/fixtures/fuzz-pending/<target>/` instead, which no test reads, and add an item with its path to docs/roadmap.md.

## Git

- Do not rebase `main`. A branch may be rebased until it is merged.
- Merge with `--no-ff`.
- Tags that begin with `v` are releases. A tag such as `v0.1.0-rc1` is a pre-release.
- Release notes go to GitHub Releases, grouped as Added, Changed, Removed and Fixed. Each change names its pull request and its ADR, with absolute links to ADRs.
