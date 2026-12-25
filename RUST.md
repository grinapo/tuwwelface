# Rust instructions

Project-independent rules for Rust code. They extend `AGENTS.md`; project-specific
instructions take precedence.

## Toolchain and crates

- Use the latest stable Rust and the 2024 edition for new projects. No nightly
  features. In existing projects keep the edition and MSRV already set.
- State the Rust version, and the version and MSRV of the crates you use or
  suggest.
- Verify every crate method and type against the exact version pinned in
  `Cargo.toml`/`Cargo.lock`: docs.rs for that version, `cargo doc`, or the crate
  source. On an unknown-API compile error, read the pinned source; don't guess.
- You may read (never write) `~/.cargo/registry` without asking, although it is
  outside the project root.

## Safety

- No `unsafe` code. If it is truly unavoidable, get approval, confine it to one
  small module, document the safety invariants of every `unsafe` block and
  function, and deny `unsafe_code` everywhere else.
- No `unwrap()` outside tests and `main`, and no panics on paths that handle
  untrusted input.

## Style

- Idiomatic, readable Rust with default `rustfmt` formatting. Avoid elegant
  looking but slow constructs on hot paths.
- Prefer strong types (enums, newtypes) over primitives.
- Put `use` at module level, grouped as std, external crates, own crate.
- Use `///` documentation on public items, and module documentation explaining
  the *why*.

## Errors and logging

- Follow the project's existing error handling. For new code:
  - applications: `anyhow::Result<T>`, with context attached by `.context()` /
    `.with_context()`, and `anyhow::bail!` for local errors;
  - libraries, and errors the caller must distinguish: typed enums, with
    `thiserror`, or hand-written where the footprint matters.
- Don't discard I/O errors with a bare `.ok()` or `.unwrap_or_default()`; log
  the fallback.
- Log with `tracing` macros and structured fields, unless the project has its
  own logging.

## Verification

All of these must be clean before a task is done:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

- In a workspace, add `--all` to `cargo fmt` and `--workspace` to the others.
- Iterate with `cargo check`, not with full builds.
- Don't run concurrent `cargo` builds or tests of the same project; they compete
  for the same resources.
- Never use `#[ignore]` to hide a failing test.
