# TaskRust

An Android process monitor and manual app-control dashboard written in Rust.

## Current prototype

- Lists readable processes with RSS, sampled CPU usage and PID.
- Refreshes the local dashboard every three seconds while visible.
- Offers Force Stop for installed third-party packages.
- Offers Clear Cache only when Android advertises the cache-only command.

## Development

Run `cargo test` and `cargo run` for a local build. Open
`http://127.0.0.1:8767`. Android actions require a privileged daemon and Android
command-line tools. Linux development hosts do not provide these tools.

The server binds to loopback. For device testing, use ADB port forwarding.
Build an ARM64 Magisk ZIP with `bash scripts/build-magisk.sh` after installing
the Rust Android target, NDK, Node.js and ZIP tools. The archive is written to
`releases/`. Installation and runtime behavior still require device testing.
Cache-only support is detected at runtime on the target ROM.
