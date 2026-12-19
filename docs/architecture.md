# Architecture

```
 Android NativeActivity (libidroid.so, Rust)
 ├─ winit + wgpu (Vulkan) + egui ── launcher, session view, every guest picture is a wgpu texture
 ├─ iOS session ──── libikernel.so (static arm64 program, Rust) ── iOS 27.2.1 processes as Linux processes
 │                    ├─ panel link  (Unix socket): RGBA frames in, touches/keys/pointer out
 │                    ├─ audio link  (Unix socket): PCM -> AAudio
 │                    └─ battery link (Unix socket): sysfs battery -> IOKit
 ├─ macOS session ── hayate-vm (in process): arm64->arm64 translator, vmapple board, AVPBooter
 │                    └─ frame sink: BGRA frames -> wgpu; USB keyboard/tablet <- touches and keys
 └─ Linux session ── idroid-compositor (pure-Rust Wayland server, socket in files/)
                      └─ any Wayland client (libwldemo.so ships in the APK); shm buffers -> wgpu
```

## Crates

| Crate | What |
| --- | --- |
| `idroid-app` | The NativeActivity: event loop, wgpu device and surface, egui launcher, session view, input routing, AAudio |
| `idroid-render` | `StreamTexture`: guest frames uploaded in place with `Queue::write_texture`, reallocated only on resize |
| `idroid-session` | The three sessions, the device check, firmware install, paths |
| `idroid-panel` | ikernel's panel/audio/battery link records (iDroid `kernel/hostlink.h`) |
| `idroid-firmware` | ipsw.me catalog, ZIP over HTTP ranges (ZIP64, resumable, CRC-checked), the pinned iOS build |
| `idroid-compositor` | Wayland compositor: wl_compositor/subcompositor/shm/seat/output/data_device, xdg-shell with popups |
| `wayland-demo` | A Wayland client (gradient + touch marks), packaged as `libwldemo.so`; the compositor's test |
| `ikernel` | XNU's stand-in in Rust (from OneiOS), trapping `svc #0x80` with seccomp |
| `fwprep` | Firmware preparation in Rust (from OneiOS): AEA, APFS, shared cache, IOKit registry, Data volume |
| `aea-key` | HPKE unwrap of an AEA archive key |
| `hayate-*` | Hayate's CPU translator, memory, vmapple board, GPU replayer (from Hamachi) |
| `xtask` | `cargo xtask apk`: cargo-ndk, static ikernel, aapt2, zipalign, apksigner, no Gradle |

## iOS boot

1. Setup downloads three members of `iPhone14,7_27.2.1_24B156_Restore.ipsw` from Apple with HTTP
   ranges (device tree, System volume, OS cryptex: about 11 GB) into `files/ios/firmware`.
2. `libfwprep.so install -firmware ... -root files/ios/staging -ikernel libikernel.so -device iPhone14,7`
   unpacks and prepares them; its `step`/`progress`/`error` lines drive the progress bar; the
   staging becomes `files/ios/root`.
3. Boot: `libikernel.so --root files/ios/root --panel-port 0 --panel-socket ... --audio-socket ...
   --battery-socket ... --system-env CA_DISABLE_ASYNCHRONOUS=1 --refresh N /sbin/launchd` in its own
   process group. The app connects to the sockets as backboardd and audiomxd serve them.
4. Frames arrive as RGBA (`IDFB`), are uploaded to a wgpu texture and drawn aspect-fit; touches go
   back as `IDTC` records (0..1 across the panel), keys as HID usages (`IDKY`), Android's back is
   iOS's Home.

## macOS

A machine folder (`AVPBooter.vmapple2.bin`, `auxiliary.bin`, `disk.img`, `machine.json`) under
`files/mac/` or the app's external files folder. `hayate_vm::run` runs on its own thread with the
display size from Settings; its frame sink hands BGRA frames to the app. The restore image
(`VirtualMac2,1`, newest Apple signs) is found through ipsw.me and downloaded from Apple.

## Not done yet

- GPU acceleration for iOS (`--gpu`: gpu-host with reims-vgpu + metal2vulkan) - CPU scanout today.
- macOS restore inside the app (idevicerestore in Hamachi's engine is C); machines come from a
  restore elsewhere. Hayate's PVG replayer presents to an ANativeWindow, not yet to a wgpu texture.
- Wayland clipboard, xdg-decoration, fractional scale; a bundled Linux root filesystem.
