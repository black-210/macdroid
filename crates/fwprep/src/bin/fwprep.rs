// SPDX-License-Identifier: GPL-3.0-or-later

//! The `fwprep` program: packaged in the APK as `lib/arm64-v8a/libfwprep.so` and run by the app.

fn main() {
    std::process::exit(fwprep::main_args());
}
