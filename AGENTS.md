# AGENTS.md

iDroid-rs: an Android app in Rust that runs iOS (on ikernel), macOS (on Hayate) and Linux
Wayland clients (on its own compositor), drawn with wgpu. Read [README.md](README.md) and
[docs/architecture.md](docs/architecture.md) first.

## Rules

- **Nothing of Apple's.** Never commit firmware, IPSW members, shared caches, device trees, keys or
  anything extracted from them. Firmware is downloaded from Apple's servers at run time.
- **License.** Every new source file starts with `SPDX-License-Identifier: GPL-3.0-or-later`
  (`crates/aea-key` is MIT). Code taken from another project keeps its notice and is listed in
  [THIRD_PARTY.md](THIRD_PARTY.md) with its commit.
- **Vendored crates** (`crates/ikernel`, `crates/fwprep`, `crates/hayate-*`) follow their upstream
  conventions (their own README/PORTING notes); keep changes to them small and say why.
- **wgpu only** for drawing in the app: no GL/Vulkan calls of our own outside wgpu.
- Run `cargo fmt --all` after every Rust edit (`rustfmt.toml`: max_width 120).

## Build and test

```sh
cargo test -p idroid-panel -p idroid-firmware -p idroid-compositor -p idroid-render \
  -p idroid-session -p idroid-app -p wayland-demo -p aea-key     # host tests
cargo clippy ... --all-targets -- -D warnings                    # same packages
cargo xtask apk --release                                        # target/apk/iDroid-rs-*.apk
cargo run -p idroid-app --bin idroid-desktop                     # the launcher on a Linux desktop
```

The APK needs the Android SDK (`ANDROID_HOME`, build-tools, platform 35), NDK r27+ and
`cargo-ndk`. ikernel and Hayate only run on arm64 Android; their host builds are not part of the
host test set (ikernel has its own workspace).
