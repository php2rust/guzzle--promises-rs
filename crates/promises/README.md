<a href="https://php2rust.io"><img src="https://raw.githubusercontent.com/php2rust/.github/main/php2rust.svg" alt="php2rust — PHP to Rust" width="360" height="88"></a>

[Website](https://php2rust.io) · [All projects](https://github.com/php2rust)

_php2rust is an independent project. It is not affiliated with, or endorsed by, the authors of the original PHP software._

# guzzlehttp/promises

A port of `guzzlehttp/promises` 3.3.0 (`04fb1646`). MIT; guzzlehttp/promises copyright Michael Dowling, Graham Campbell,
Tobias Nyholm and Tobias Schultze. Unofficial, not affiliated with
or endorsed by the Guzzle project.

Promises/A+ promises with a synchronous `wait()`, coroutines, a task queue for
each thread, and helpers over iterables of promises (`Each`, `EachPromise`,
`Utils`). Promise values and reasons are PHP values (`Value`). A callback
returns `Err` with the exception object where a PHP callback throws.

Upstream tests: 228, of which 227 are ported and 1 is not applicable. The differences from PHP, with their reasons and tests, are in
[`docs/differences.md`](https://github.com/php2rust/guzzle--promises-rs/blob/main/docs/differences.md).
