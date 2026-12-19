# Third-party code

iDroid-rs is GPL-3.0-or-later ([LICENSE](LICENSE)). It includes code from these projects, each
kept under its license with its notices:

| Path | From | License |
| --- | --- | --- |
| `crates/ikernel/` | OneiOS `runtime/ikernel` ([akshaynexus/OneiOS](https://github.com/akshaynexus/OneiOS) `7a16b4b`), the Rust port of iDroid's `kernel/` ([tiann/iDroid](https://github.com/tiann/iDroid)) | GPL-3.0-or-later |
| `crates/fwprep/` | OneiOS `tools/oneios-tool/crates/oneios-fwprep` (`7a16b4b`), the Rust port of iDroid's `tools/fwprep` | GPL-3.0-or-later |
| `crates/aea-key/` | OneiOS `tools/oneios-tool/crates/oneios-image/src/aea_decrypt.rs` (`7a16b4b`) | MIT |
| `crates/hayate-*/` | Hayate/Hamachi ([ushiushim0/Hamachi-emu](https://github.com/ushiushim0/Hamachi-emu) `7ccc54a`) | GPL-3.0-or-later |
| `hayate-pvg` dependency | metal2vulkan, Hamachi's branch ([ushiushim0/metal2vulkan](https://github.com/ushiushim0/metal2vulkan)) | GPL-2.0-or-later OR LGPL-3.0-or-later |
| Protocol formats of `crates/idroid-panel/` | iDroid `kernel/hostlink.h` (`b8ea481`) | GPL-3.0-or-later |

Rust crates from crates.io (wgpu, egui, winit, wayland-rs, ureq, ...) are mostly MIT OR
Apache-2.0; `cargo about` lists them.

Nothing of Apple's is in this repository or the APK. Firmware, restore images and boot ROMs come
from Apple's servers onto the user's device, under Apple's license.
