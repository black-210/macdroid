// SPDX-License-Identifier: GPL-3.0-or-later

fn main() {
    if let Err(e) = wayland_demo::run(None) {
        eprintln!("idroid-wayland-demo: {e}");
        std::process::exit(1);
    }
}
