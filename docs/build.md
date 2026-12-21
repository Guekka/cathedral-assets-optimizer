# Build CAO from source

CAO is built as a Rust executable with the CLI and a small native confirmation dialog. CMake is used
only to unpack fixture archives and run the Rust test suite.

## Requirements

- Rust 1.88 or later with Cargo
- A native C/C++ toolchain for third-party Rust dependencies such as `nifly`
- CMake 3.21 or later and Ninja to run the fixture-backed CTest suite

## Build the executable

From the repository root:

```sh
cargo build --locked --release --bin Cathedral_Assets_Optimizer
```

The executable is written to `target/release/`. On Windows, build from a Visual Studio Developer
PowerShell so Cargo can find the MSVC toolchain. The temporary Linux confirmation dialog needs a
desktop dialog provider; use `--cli` for headless runs.

## Test

Configure and run the complete Rust test suite, including Bethutil's archived fixtures:

```sh
cmake --preset rust-tests
ctest --preset rust-tests
```

The `rust-tests` preset uses Ninja and writes fixtures and build output under `build-rust/`.

## Linux with Nix

The repository flake provides Rust, CMake, Ninja, a native compiler, and zlib:

```sh
nix develop
cargo build --locked --release --bin Cathedral_Assets_Optimizer
cmake --preset rust-tests
ctest --preset rust-tests
```
