<a href="https://php2rust.io"><img src="https://raw.githubusercontent.com/php2rust/.github/main/php2rust.svg" alt="php2rust — PHP to Rust" width="360" height="88"></a>

[Website](https://php2rust.io) · [All projects](https://github.com/php2rust)

_php2rust is an independent project. It is not affiliated with, or endorsed by, the authors of the original PHP software._

# guzzle--promises-rs

## Purpose

The main purpose of php2rust is to support the migration of applications
built on PHP's Symfony framework to Rust. The long-term goal is to replace
all non-Rust code in those applications while preserving application behavior.

Dependencies are ported as separate projects to keep the code modular,
reduce complexity, and make each component easier to develop and maintain.

**These ports are migration components, not drop-in replacements for PHP
packages.** They provide building blocks for converting applications to Rust;
they are not intended to be installed in an existing PHP application as
package substitutes. Supported behavior is limited to each project's
documented scope.

An unofficial Rust port of [guzzlehttp/promises](https://github.com/guzzle/promises) 3.3.0, Promises/A+ promises. The upstream revision is pinned in `parity/packages.tsv`; `parity/classes/` lists every upstream file and whether it is ported yet.

## Status

| Package | Tests | Ported | n/a | Pending |
|---|---:|---:|---:|---:|
| guzzlehttp/promises | 228 | 227 | 1 | 0 |
| **Total** | 228 | 227 | 1 | 0 |

The crate `php2rs-guzzle-promises` (`crates/promises`) ports every class.
Promise values and reasons are `php_value::Value`; callbacks are Rust
closures (`Callback`), and a coroutine body is an `async` block that
yields through `Co::yield_`. The task queue is one per thread. The
n/a test has its reason in `parity/guzzlehttp/promises.tsv`.

The differences from PHP, with their reasons and tests, are in
[docs/differences.md](docs/differences.md).

## Checks

There is no hosted CI. Run every gate locally, from any directory:

```sh
python scripts/port_check.py
```

It runs `cargo +nightly fmt --check` (rustfmt.toml has nightly-only options),
clippy with `-D warnings` (the workspace has no optional features, so
this covers `--all-features`), `cargo test --workspace --all-features`,
the script tests and the sources, parity and classes checks.
It reuses `dev_check.py full`, which runs the same with
the pinned toolchain's `cargo fmt`. Every check runs even after a
failure; the failures are listed at the end.

Not affiliated with or endorsed by the Guzzle project. See LICENSE and LICENSE-UPSTREAM for copyright and license notices.

