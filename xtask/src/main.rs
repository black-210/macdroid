// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask apk [--release]`: builds every native part for arm64 Android and packs the APK
//! without Gradle: the app (`libidroid.so`, a NativeActivity), `ikernel` (static), `fwprep` and the
//! Wayland demo, each as `lib/arm64-v8a/lib*.so` (Android runs programs only from there), then
//! aapt2, zipalign and apksigner from the SDK's build-tools.
//!
//! Environment: `ANDROID_HOME` (or `ANDROID_SDK_ROOT`, default `~/android-sdk`), `ANDROID_NDK_HOME`
//! (default: the newest NDK under the SDK), `IDROID_KEYSTORE` (default: a debug key made in
//! `target/apk/debug.keystore`).

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

const ABI: &str = "arm64-v8a";
const TARGET: &str = "aarch64-linux-android";
const API: u32 = 30;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("apk") => apk(args.iter().any(|a| a == "--release")),
        _ => {
            eprintln!("usage: cargo xtask apk [--release]");
            std::process::exit(2);
        }
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn sdk() -> Result<PathBuf> {
    for v in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Ok(p) = std::env::var(v) {
            return Ok(p.into());
        }
    }
    let p = PathBuf::from(std::env::var("HOME")?).join("android-sdk");
    if p.exists() {
        return Ok(p);
    }
    bail!("set ANDROID_HOME to the Android SDK")
}

fn newest(dir: &Path) -> Result<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("{}", dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    v.sort_by_key(|p| {
        p.file_name().unwrap().to_string_lossy().split('.').map(|n| n.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>()
    });
    v.pop().with_context(|| format!("nothing in {}", dir.display()))
}

fn ndk(sdk: &Path) -> Result<PathBuf> {
    for v in ["ANDROID_NDK_HOME", "ANDROID_NDK_ROOT", "NDK"] {
        if let Ok(p) = std::env::var(v) {
            return Ok(p.into());
        }
    }
    newest(&sdk.join("ndk"))
}

fn run(cmd: &mut Command) -> Result<()> {
    eprintln!("+ {cmd:?}");
    let st = cmd.status().with_context(|| format!("{cmd:?}"))?;
    if !st.success() {
        bail!("{cmd:?} failed: {st}");
    }
    Ok(())
}

fn apk(release: bool) -> Result<()> {
    let root = root();
    let sdk = sdk()?;
    let ndk = ndk(&sdk)?;
    let bt = newest(&sdk.join("build-tools"))?;
    let platform = newest(&sdk.join("platforms"))?;
    let llvm = ndk.join("toolchains/llvm/prebuilt/linux-x86_64/bin");
    let clang = llvm.join(format!("{TARGET}{API}-clang"));
    let profile = if release { "release" } else { "debug" };
    let out = root.join("target/apk");
    std::fs::create_dir_all(&out)?;

    // The app and the dynamic programs.
    let mut c = Command::new("cargo");
    c.current_dir(&root).env("ANDROID_NDK_HOME", &ndk).args(["ndk", "-t", ABI, "-P", &API.to_string(), "build"]).args(
        [
            "-p",
            "idroid-app",
            "--lib",
            "-p",
            "fwprep",
            "--bin",
            "fwprep",
            "-p",
            "wayland-demo",
            "--bin",
            "idroid-wayland-demo",
        ],
    );
    if release {
        c.arg("--release");
    }
    run(&mut c)?;

    // ikernel: static, its own workspace and target directory (crates/ikernel/PORTING.md).
    let ik_target = root.join("target/ikernel");
    let mut c = Command::new("cargo");
    c.current_dir(root.join("crates/ikernel"))
        .env("NDK", &ndk)
        .env("CARGO_TARGET_DIR", &ik_target)
        .env("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", &clang)
        .env("RUSTFLAGS", "-C target-feature=+crt-static")
        .args(["build", "--target", TARGET, "--release"]);
    run(&mut c)?;

    let built = root.join("target").join(TARGET).join(profile);
    let libs = [
        (built.join("libidroid.so"), "libidroid.so"),
        (built.join("fwprep"), "libfwprep.so"),
        (built.join("idroid-wayland-demo"), "libwldemo.so"),
        (ik_target.join(TARGET).join("release/ikernel"), "libikernel.so"),
    ];
    let stage = out.join("lib").join(ABI);
    let _ = std::fs::remove_dir_all(out.join("lib"));
    std::fs::create_dir_all(&stage)?;
    for (from, name) in &libs {
        let to = stage.join(name);
        std::fs::copy(from, &to).with_context(|| format!("{}", from.display()))?;
        run(Command::new(llvm.join("llvm-strip")).arg("--strip-unneeded").arg(&to))?;
    }

    // Resources and manifest.
    let android = root.join("android");
    let flat = out.join("res.zip");
    run(Command::new(bt.join("aapt2")).args(["compile", "--dir"]).arg(android.join("res")).arg("-o").arg(&flat))?;
    let version = env!("CARGO_PKG_VERSION");
    let unsigned = out.join("unsigned.apk");
    run(Command::new(bt.join("aapt2"))
        .arg("link")
        .arg("-I")
        .arg(platform.join("android.jar"))
        .arg("--manifest")
        .arg(android.join("AndroidManifest.xml"))
        .args(["--min-sdk-version", &API.to_string(), "--target-sdk-version", "35"])
        .args(["--version-code", &version_code(version).to_string(), "--version-name", version])
        .arg("-o")
        .arg(&unsigned)
        .arg(&flat))?;

    // The native libraries.
    {
        let f = std::fs::OpenOptions::new().read(true).write(true).open(&unsigned)?;
        let mut zip = zip::ZipWriter::new_append(f)?;
        for (_, name) in &libs {
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o755);
            zip.start_file(format!("lib/{ABI}/{name}"), opts)?;
            std::io::copy(&mut std::fs::File::open(stage.join(name))?, &mut zip)?;
        }
        zip.finish()?;
    }

    let aligned = out.join("aligned.apk");
    run(Command::new(bt.join("zipalign")).args(["-P", "16", "-f", "4"]).arg(&unsigned).arg(&aligned))?;

    let keystore = match std::env::var("IDROID_KEYSTORE") {
        Ok(k) => PathBuf::from(k),
        Err(_) => {
            let k = out.join("debug.keystore");
            if !k.exists() {
                run(Command::new("keytool")
                    .args(["-genkeypair", "-keystore"])
                    .arg(&k)
                    .args(["-storepass", "android", "-keypass", "android", "-alias", "androiddebugkey"])
                    .args(["-keyalg", "RSA", "-keysize", "2048", "-validity", "10000"])
                    .args(["-dname", "CN=Android Debug,O=Android,C=US"]))?;
            }
            k
        }
    };
    let pass = std::env::var("IDROID_KEYSTORE_PASS").unwrap_or_else(|_| "android".into());
    let apk = out.join(format!("iDroid-rs-{version}-{profile}.apk"));
    run(Command::new(bt.join("apksigner"))
        .arg("sign")
        .arg("--ks")
        .arg(&keystore)
        .arg("--ks-pass")
        .arg(format!("pass:{pass}"))
        .arg("--out")
        .arg(&apk)
        .arg(&aligned))?;
    run(Command::new(bt.join("apksigner")).arg("verify").arg(&apk))?;
    eprintln!("APK: {}", apk.display());
    Ok(())
}

/// 0.1.0 -> 100, 1.2.3 -> 10203.
fn version_code(v: &str) -> u32 {
    v.split('.').take(3).fold(0, |acc, p| acc * 100 + p.parse::<u32>().unwrap_or(0)).max(1)
}
