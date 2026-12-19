// SPDX-License-Identifier: GPL-3.0-or-later

//! The launcher on a desktop (Linux, X11 or Wayland), for working on the UI and the Wayland
//! session without a phone. Data goes to `./idroid-data`.

fn main() {
    idroid::desktop_main();
}
