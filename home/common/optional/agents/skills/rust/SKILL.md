---
name: Rust
description: Use when writing, reviewing, or verifying Rust code, Cargo manifests, or Rust services.
---

# Rust

- Format: `cargo fmt --check`.
- Lint: `cargo clippy --all-targets -- -D warnings`.
- Test: `cargo nextest run`.
- Dependencies: `cargo deny check` and `cargo machete`.
- Web default: `axum` + `tower` + `serde` + `sqlx`.
- Never hand-roll HTTP, JSON, auth, or crypto; use the standard crates.
- A new dependency requires a decision (lore skill rule) and approval.
- Design types first: make invalid states unrepresentable.
- Use `thiserror` for library errors and add context at boundaries.
- Tests: unit tests per module plus at least one integration test covering the
  public path.
- Verification: run fmt, clippy, tests, deny, and machete before reporting done.

## Ownership and errors

- Borrow (`&str`, `&[u8]`, `&T`) unless the function stores or consumes; never
  clone to appease the borrow checker. `Cow` when a value is usually borrowed.
- `Option` combinators (`map`, `ok_or_else`) over nested `match`; `match` a
  business enum exhaustively, no `_` arm. Collect into `Result<Vec<_>, _>` to
  short-circuit on the first error.
- `thiserror` for libraries, `anyhow` + `Context` for binaries. `unwrap` and
  `expect` only where a failure is a program bug, never on input or IO.
- Parse at the boundary into a typed value; do not re-validate downstream.
- Async: `#[tokio::test]`, `tokio::time` instead of `std::thread::sleep`, no
  blocking call inside a future.

## Testing

- Unit tests in `#[cfg(test)] mod tests` per module; files in `tests/` are
  separate binaries and may only use the public API.
- Error paths assert the variant (`matches!`), not just `is_err()`; tests that
  return `Result` use `?` instead of `unwrap`.
- Async tests bound their waits with `tokio::time::timeout` or `pause()`.
- Property tests (`proptest`) for parsers, codecs, and sorting: round-trip,
  length preserved, ordering. `mockall` only at a trait boundary.
- `cargo test --lib`, `--test <name>`, `--doc` for a single target; `just test`
  runs `cargo test` per crate (`pkgs/lore`, `pkgs/agent-stack`), so doc tests
  run too.

## Type design

- Newtype every primitive that carries meaning (`UserId(u64)`) so arguments
  cannot be swapped.
- The type owns its invariant: private fields and a validating constructor. If
  a caller can build an invalid value, the invariant is not enforced.
- Model one-of-N as an enum, not `(bool, bool)` or a string tag.
- Accept `impl Trait` or `&dyn` for input, return concrete types; expose the
  minimum `pub`, `pub(crate)` internally.
- Review a type on four axes: encapsulation (can it be violated from outside),
  invariant expression, usefulness (does it prevent a real bug), enforcement
  (escape hatches such as a `pub` field or a `from_raw`).
