# Building

[Back to the README](../README.md)

On Windows, with [Rust](https://rustup.rs) installed. The releases are built with Rust 1.100.0. The first build also downloads the parts that come
from rustyfiles and its GPUI.

    cargo build --release -p rustytree
    cargo test

The usual tests leave your Recycle Bin alone. `cargo test -- --ignored` runs six more that put small files of their own into it.

A program for others is built by CI, or with `clean-paths.ps1 cargo build --release -p rustytree`: otherwise it names the folders of the
computer it was built on.

`python notices.py` writes [THIRD-PARTY-NOTICES.txt](../THIRD-PARTY-NOTICES.txt) anew when a library has changed.
