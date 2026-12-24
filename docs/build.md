# Build CAO from source

CAO is a Rust workspace with a Slint desktop UI and CLI. The app lives in the root package (`src/`),
and the reusable Bethutil crate lives in `crates/bethutil/`.

## Requirements

- Rust 1.88 or later with Cargo
- A native compiler and the platform graphics/windowing development libraries required by Slint
  and native third-party dependencies such as `nifly`

## Build the executable

```sh
cargo build --locked --release --bin Cathedral_Assets_Optimizer
```

The executable is written to `target/release/`. Launch it without arguments for the desktop UI, or
pass `--cli` for headless runs. On Windows, use a Visual Studio Developer PowerShell so Cargo can
find the MSVC toolchain.

## Test

Cargo runs all unit, integration, and fixture-backed tests. The Bethutil test helper extracts the
archived `.7z` fixtures with pure-Rust decompression into `target/bethutil-fixtures/` on first use.

```sh
cargo test --locked --workspace --all-targets
```

## Linux release bundle

The Linux CI bundle is built on Ubuntu 24.04 against system libraries, so it does not depend on
Nix-store paths. It needs a compatible glibc and the host's X11/Wayland, XKB, graphics, font, and
zlib runtime libraries.

## Linux with Nix

The repository flake provides Rust, a native compiler, and the Linux graphics, windowing, and font
dependencies used by Slint:

```sh
nix develop
cargo build --locked --release --bin Cathedral_Assets_Optimizer
cargo test --locked --workspace --all-targets
```

Generate dependency notices after dependency updates with:

```sh
cargo about generate --workspace --locked about.hbs --output-file target/THIRD_PARTY_NOTICES.html
```
