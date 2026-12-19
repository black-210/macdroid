# iDroid-rs

iOS and macOS on Android, in Rust, drawn with **wgpu**, with a built-in **Wayland** compositor.

| System | How it runs | State |
| --- | --- | --- |
| **iOS 27.2.1** (iPhone 14 firmware, `24B156`) | Natively on the phone's arm64 cores: `ikernel` (Rust) stands in for XNU, every iOS process is a Linux process in the app's sandbox. No root, no emulation. | Install + boot wired up; CPU scanout |
| **macOS** (newest `VirtualMac2,1`) | Apple's virtual Mac on Hayate: an arm64-to-arm64 translator with the vmapple board | Boots an existing machine folder; restore image download |
| **Linux apps** | Clients of the app's own pure-Rust Wayland compositor | Works (demo client in the APK) |

Everything on screen is wgpu: the launcher (egui on wgpu) and every guest's frames, streamed into
wgpu textures.

> **Work in progress.** Nothing of Apple's is in this app: firmware is downloaded from Apple's
> servers onto your device, under Apple's license (complying with it is up to you).

## Requirements

- arm64 Android 11+ phone with ARMv8.1 LSE atomics and a Vulkan GPU
- 8 GB RAM recommended (6 GB minimum for iOS), about 50 GB free storage for iOS, 45 GB for macOS
- Android 12+: lift the 32 child process limit (Developer options: *Disable child process
  restrictions*; Android 12: `adb shell device_config put activity_manager max_phantom_processes 2147483647`)

## Build

```sh
rustup target add aarch64-linux-android
cargo install cargo-ndk
export ANDROID_HOME=~/android-sdk            # build-tools, platforms;android-35, ndk;27.x
cargo xtask apk --release                    # -> target/apk/iDroid-rs-0.1.0-release.apk
adb install -r target/apk/iDroid-rs-0.1.0-release.apk
```

CI builds the APK on every push (artifact `iDroid-rs-apk`).

## Use

1. **Device check** tab: processor, LSE, kernel, memory, storage, GPU.
2. **Systems -> iOS -> Download and install**: about 11 GB from Apple, then fwprep prepares it.
3. **Boot iOS**. Touch, keys and sound go through; Android's back is iOS's Home.
4. **macOS**: copy a machine folder into `Android/data/dev.idroid.rs/files/mac/<name>/`, then Start.
5. **Linux apps**: Start compositor, Run (the bundled demo, or any Wayland client command).

See [docs/architecture.md](docs/architecture.md) for how it fits together and what is not done.

## Credits and license

GPL-3.0-or-later. Built on [iDroid](https://github.com/tiann/iDroid) (tiann), the Rust ports of
ikernel and fwprep from [OneiOS](https://github.com/akshaynexus/OneiOS) (akshaynexus),
[Hayate/Hamachi](https://github.com/ushiushim0/Hamachi-emu) (ushiushim0), and wgpu, egui, winit,
wayland-rs. See [THIRD_PARTY.md](THIRD_PARTY.md).
