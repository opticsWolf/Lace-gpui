# Patched dependencies

## gpui-fast-windows 0.1.23

The published `gpui-fast-windows` 0.1.23 with
[longbridge/gpui-fast#268](https://github.com/longbridge/gpui-fast/pull/268)
applied ("windows: Avoid lost VSync wakeup when a window is not presentable",
merged 2026-12-15, commit `6b5c9c0`). The diff is `gpui-fast-pr268.diff`.

**Bug:** a window asks for its first frame before it is shown. The VSync
thread skips the window while it can't be presented, but leaves the request
marked pending. Later requests coalesce into that pending one and never wake
the thread again. The window then repaints only when Windows forces it (on a
resize): clicks change state and animations advance, but nothing reaches the
screen.

**Remove** this directory and the `[patch.crates-io]` entry in the root
`Cargo.toml` once a gpui-fast release after 0.1.23 includes the fix.

`examples/fast_probe.rs` checks the backend: its tick counter must advance.
