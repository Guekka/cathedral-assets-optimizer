# Bethutil

Bethutil's non-GUI APIs and processing backends live in the Rust crate at `../rust/bethutil`.
The C++ files retained here are only the UTF-8 string shim and the profile-setting types used by
CAO's GUI; the former C++ backend adapters and their FFI have been removed.
