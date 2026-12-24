# Open Grind Reproducibility

Reproducibility verifies that a released artifact was built from a given source code snapshot. This is stronger than a simple artifact signature check, because it means you trust the code rather than whoever built it. Reproducibility verification requires [building](./BUILDING.md) the artifact in a deterministic way with pinned toolchain on a canonical OS and CPU arch. This means, you must pull ~30 GB of environment, allocate ~12 GB of RAM and run the build which takes up to 4 hours. If you trust Open Grind developers, simply [verify the signature](./BUILDING.md#verify-minisign-signature) instead.

The Linux, Windows, macOS and iOS recipes need a checkout with submodules — `git clone --recurse-submodules https://git.opengrind.org/open-grind/open-grind.git`, or `git submodule update --init` after switching tags. `src-tauri/vendor/grindr-google-oauth-webextension` is compiled into the desktop and iOS binaries; without it the build fails in `include_str!`.

- [Open Grind Reproducibility](#open-grind-reproducibility)
    - [Trusting the build environment](#trusting-the-build-environment)
        - [Verifying Nix and flake.lock](#verifying-nix-and-flakelock)
        - [Verifying the Gradle wrapper jar](#verifying-the-gradle-wrapper-jar)
    - [Rebuilds on GitHub](#rebuilds-on-github)
    - [Pinned inputs](#pinned-inputs)
    - [Android](#android)
    - [Linux](#linux)
    - [Windows](#windows)
    - [macOS](#macos)
    - [iOS](#ios)

## Trusting the build environment

Before running any build or verification steps, you are trusting several components. This section explains what each is, where it comes from, and how to independently verify it.

### Verifying Nix and flake.lock

[flake.lock](./flake.lock) pins every flake input to an exact content hash: JDK, Android SDK, NDK, Rust, Bun, Node.js. Read it to verify build steps. Then confirm the nixpkgs revision in flake.lock resolves to a commit on the official NixOS/nixpkgs repository:

```bash
grep -A3 '"nixpkgs"' flake.lock # note the "rev" value
# -> "rev": "da5ad661ba4e5ef59ba743f0d112cbc30e474f32",
# Verify it exists at https://github.com/NixOS/nixpkgs/commit/da5ad661ba4e5ef59ba743f0d112cbc30e474f32
```

### Verifying the Gradle wrapper jar

The wrapper jar at `src-tauri/gen/android/gradle/wrapper/gradle-wrapper.jar` is committed and pinned to Gradle 8.14.6.

```bash
shasum -a 256 src-tauri/gen/android/gradle/wrapper/gradle-wrapper.jar
# -> ad16bca46cb71bb5887c546860d93992aeee35c1fdaf4a242b0a612375d937e0
# Compare against Gradle's published checksums at https://gradle.org/release-checksums/#8.14.6
```

## Rebuilds on GitHub

GitHub rebuilds every release after v0.1.0-rc.2.1 from its signed tag in the [official mirror](https://github.com/open-grind/open-grind), macOS and iOS included. Releases are signed without this check. Once a release is published, GitHub compares the published files with its own builds and attests them only if they match. The IPA is attested separately and can follow later, because GitHub often has no Mac with Xcode 27 free.

Check the attestation of a downloaded file with the [GitHub CLI](https://cli.github.com):

```bash
gh attestation verify /path/to/file --repo open-grind/open-grind
```

A valid attestation means that this file passed the comparison. The APKs and the macOS zip are signed after the build, so they are compared as described in [Android](#android) and [macOS](#macos).

## Pinned inputs

Every input that affects the output bytes is pinned in exactly one place:

| Component                             | Where it's pinned                                                |
| ------------------------------------- | ---------------------------------------------------------------- |
| Docker base image (Docker build path) | `Dockerfile` (`nixos/nix` pinned by `@sha256`)                   |
| nixpkgs                               | `flake.lock`                                                     |
| Rust toolchain                        | `rust-toolchain.toml`                                            |
| Bun                                   | nixpkgs pin (via `flake.lock`)                                   |
| Node.js (runs `vite build`)           | nixpkgs pin (via `flake.lock`)                                   |
| Tauri CLI                             | `package.json` / `bun.lock`                                      |
| JS deps                               | `bun.lock`                                                       |
| Cargo deps                            | `src-tauri/Cargo.lock`                                           |
| Dependency patches                    | [patches/](./patches), [src-tauri/patches/](./src-tauri/patches) |

## Android

- **Canonical builder:** Linux x86_64; `nix run .#build-android`
- **Official releases:** multiple providers in `build.yml` CI and F-Droid
- **F-Droid:** per-ABI builds use [`ci/fdroid/build-android.sh`](./ci/fdroid/build-android.sh) instead of Nix, with Node.js from Debian. Node.js 22.17 to 26 build the same frontend; Bun's built-in `node` does not, so the script stops when `node` is missing
- Cross-compilation table **for Android builds**:

    |            | On x86_64   | On arm64                 |
    | ---------- | ----------- | ------------------------ |
    | On Linux   | _Canonical_ | Not buildable[^1]        |
    | On macOS   | Untested    | **NOT reproducible[^2]** |
    | On Windows | Untested    | Untested                 |

- Pinned inputs:

    | Component                               | Where it's pinned                                                |
    | --------------------------------------- | ---------------------------------------------------------------- |
    | JDK                                     | `nix/android.nix` (`jdk21_headless`)                             |
    | Android compileSdk / minSdk / targetSdk | `src-tauri/gen/android/gradle.properties`                        |
    | Android build-tools                     | `src-tauri/gen/android/gradle.properties`                        |
    | Android NDK                             | `src-tauri/gen/android/gradle.properties`                        |
    | Android CMake                           | `src-tauri/gen/android/gradle.properties`                        |
    | Android Gradle Plugin                   | `src-tauri/gen/android/build.gradle.kts`                         |
    | Gradle distribution                     | `src-tauri/gen/android/gradle/wrapper/gradle-wrapper.properties` |
    | Kotlin                                  | `src-tauri/gen/android/build.gradle.kts`                         |

The `opengrind.android.*` keys in `gradle.properties` are read by both Gradle and `flake.nix`. Bump them there once and both consumers pick up the new value.

v1 (JAR) signatures (`META-INF/*.SF`, `*.{RSA,EC,DSA}`, `MANIFEST.MF`) and v2/v3 signing block (last zip entry and the central directory) are not reproducible. [apksigcopier](https://github.com/obfusk/apksigcopier) copies the v1 files (`META-INF/MANIFEST.MF`, `*.SF`, `*.{RSA,EC,DSA}`) and the v2/v3 signing block from the published APK onto the freshly built unsigned one. Everything else (dex, native libs, resources, manifest, assets) is byte-identical between a signed and an unsigned build of the same source on the same toolchain.

Needs `apksigcopier` and `apksigner`, both on `PATH` in `nix develop .#android`.

```bash
# 1. Reproduce the unsigned APK locally
git checkout v<tag>
nix run .#build-android

# 2. Fetch from https://git.opengrind.org/open-grind/open-grind/releases
PUBLISHED=/path/to/open-grind-v<tag>-android-arm64-v8a.apk
LOCAL="$(find src-tauri/gen/android/app/build/outputs/apk -name "$(basename "$PUBLISHED" .apk)-unsigned.apk")"
RELEASE_CERT=2805fdd8f0badb9424d3244c5e5b3473cef5b8798ec1117382e89eda45c3658c # KEYS.md

# 3. Confirm the content reproduces
SIGCOPIED="$(mktemp -d)/$(basename "$PUBLISHED")"
trap 'rm -rf "$(dirname "$SIGCOPIED")"' EXIT

if [ -s "$LOCAL" ] && [ -s "$PUBLISHED" ] &&
  apksigcopier copy "$PUBLISHED" "$LOCAL" "$SIGCOPIED" &&
  cmp "$SIGCOPIED" "$PUBLISHED" &&
  apksigner verify --print-certs "$PUBLISHED" | grep -qi "$RELEASE_CERT"; then
  echo "✓ the published APK is this build, signed with the release key"
else
  echo "✗ APK does not reproduce, or is not signed with the release key" >&2
  exit 1
fi
```

[^1]: Google publishes `aapt2` only for `linux` (x86-64)

[^2]: Different host toolchains, even within Nix environment. Builds are only reproducible with full Docker amd64 emulation.

## Linux

- **Canonical builder:** x86_64 Linux for x86_64 builds, arm64 Linux for arm64 builds; Debian 12 container; Docker/Podman
- **Official releases:** Multiple providers in `build.yml`, [ci/linux](ci/linux)
- Cross-compilation table **for Linux x86_64 builds**:

    |            | On x86_64   | On arm64                 |
    | ---------- | ----------- | ------------------------ |
    | On Linux   | _Canonical_ | Untested                 |
    | On macOS   | Untested    | **NOT reproducible[^3]** |
    | On Windows | Untested    | Untested                 |

- Cross-compilation table **for Linux arm64 builds**:

    |            | On x86_64 | On arm64             |
    | ---------- | --------- | -------------------- |
    | On Linux   | Untested  | _Canonical_          |
    | On macOS   | Untested  | **Reproducible[^4]** |
    | On Windows | Untested  | Untested             |

```bash
# 1. Reproduce the app locally
git checkout v<tag>
rm -rf src-tauri/target/release/bundle/deb src-tauri/target/release/bundle/appimage
podman build -t open-grind-linux ci/linux
podman run --rm -v "$PWD:/work" open-grind-linux sh ci/linux/build.sh

# 2. Fetch both into one directory from https://git.opengrind.org/open-grind/open-grind/releases
PUBLISHED=/path/to/published

# 3. Confirm the content reproduces
for LOCAL in \
  src-tauri/target/release/bundle/deb/*.deb \
  src-tauri/target/release/bundle/appimage/*.AppImage
do
  name="$(basename "$LOCAL")"
  sha256sum "$LOCAL" "$PUBLISHED/$name"
  if cmp -s "$LOCAL" "$PUBLISHED/$name"; then
    echo "✓ $name matches"
  else
    echo "✗ $name mismatch, local build does not match the published artifact" >&2
    exit 1
  fi
done
```

[^3]: Different host toolchains, even within Nix environment. Builds are only reproducible with full Docker amd64 emulation.

[^4]: `Installed-Size` differs because tauri-bundler sums directory `len()` values, which are filesystem-specific (ext4 4096 vs APFS-backed virtiofs). Recomputing it from file sizes + 1 KiB per directory in `ci/linux/build.sh` makes both hosts produce the identical .deb.

## Windows

- **Canonical builder:** x86_64 Linux for both architectures, `nix run .#build-windows-x64` / `.#build-windows-arm64`
- **Official releases:** Multiple providers in `build.yml`
- Cross-compilation table **for Windows x86_64 builds**:

    |            | On x86_64   | On arm64                 |
    | ---------- | ----------- | ------------------------ |
    | On Linux   | _Canonical_ | Untested                 |
    | On macOS   | Untested    | **NOT reproducible[^5]** |
    | On Windows | Untested    | Untested                 |

- Cross-compilation table **for Windows arm64 builds**:

    |            | On x86_64   | On arm64                 |
    | ---------- | ----------- | ------------------------ |
    | On Linux   | _Canonical_ | Untested                 |
    | On macOS   | Untested    | **NOT reproducible[^6]** |
    | On Windows | Untested    | Untested                 |

- Pinned inputs:

    | Component                          | Where it's pinned                                            |
    | ---------------------------------- | ------------------------------------------------------------ |
    | MSVC CRT and Windows SDK (Windows) | `XWIN_CRT_VERSION` / `XWIN_SDK_VERSION` in `nix/windows.nix` |

The NSIS installer ships unsigned next to a detached `.minisig`, so nothing inside it varies between builds and the whole file must match byte for byte. Build the one architecture you are verifying: `nix run` leaves tauri's own file name, and only CI renames it to the released asset name.

```bash
# 1. Reproduce the app locally
git checkout v<tag>

# x86_64:
nix run .#build-windows-x64
LOCAL="$(find src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis -name '*.exe')"

# arm64:
nix run .#build-windows-arm64
LOCAL="$(find src-tauri/target/aarch64-pc-windows-msvc/release/bundle/nsis -name '*.exe')"

# 2. Fetch from https://git.opengrind.org/open-grind/open-grind/releases
PUBLISHED=/path/to/open-grind-v<tag>-windows-<arch>.exe

# 3. Confirm the content reproduces
sha256sum "$LOCAL" "$PUBLISHED"

if cmp -s "$LOCAL" "$PUBLISHED"; then
  echo "✓ installer matches"
else
  echo "✗ installer mismatch, local build does not match the published installer" >&2
  exit 1
fi
```

[^5]: Different host toolchains, even within Nix environment. Builds are only reproducible with full Docker amd64 emulation.

[^6]: exe differs in `.text` (+1220 B on the Mac) and `.rdata` (−1840 B) with everything else matching; not fixable by us.

## macOS

- **Canonical builder:** macOS on Apple Silicon
- **Official releases:** Built locally; releases after v0.1.0-rc.2.1 are also [rebuilt on GitHub](#rebuilds-on-github)
- Cross-compilation table **for macOS builds**:

    |          | On x86_64 | on arm64    |
    | -------- | --------- | ----------- |
    | On macOS | Untested  | _Canonical_ |

- Pinned inputs:

    | Component                                        | Where it's pinned                                          |
    | ------------------------------------------------ | ---------------------------------------------------------- |
    | macOS C toolchain (clang, cc, ld)                | `flake.lock` (nixpkgs clang wrapper)                       |
    | macOS SDK                                        | `flake.lock` (nixpkgs `apple-sdk`, exported as `SDKROOT`)  |
    | `plutil` (Info.plist)                            | `flake.lock` (nixpkgs `xcbuild`)                           |
    | Checkout path and `CARGO_HOME`                   | remapped to `/open-grind` and `/cargo` by `nix/common.nix` |
    | Ad-hoc signature                                 | `flake.lock` (nixpkgs `rcodesign`)                         |
    | Zip archive                                      | `flake.lock` (nixpkgs `zip`)                               |
    | `lipo`, `install_name_tool`, `codesign_allocate` | `flake.lock` (nixpkgs `cctools`)                           |
    | App icon (`Assets.car`, `icon.icns`)             | `src-tauri/icons/`, committed (`actool` output varies)     |

Releases are signed with a Developer ID of the Apple team [KEYS.md](./KEYS.md) publishes and notarized by Apple. `--resign-ad-hoc` checks that a release holds nothing but the app, is notarized, carries only the microphone entitlement in `src-tauri/macos.entitlements.plist` and requires that team, then removes the notarization ticket and signs the app ad-hoc with the pinned `rcodesign`, which turns it back into the zip a local build produces.

```bash
# 1. Reproduce the zip locally
git checkout v<tag>
nix run .#build-macos
LOCAL=src-tauri/target/release/artifacts/open-grind-v<tag>-macos.zip

# 2. Fetch from https://git.opengrind.org/open-grind/open-grind/releases
PUBLISHED=/path/to/open-grind-v<tag>-macos.zip

# 3. Re-sign the release ad-hoc
nix run .#build-macos -- --resign-ad-hoc "$PUBLISHED"
RESIGNED=src-tauri/target/release/ad-hoc/open-grind-v<tag>-macos.zip

# 4. Confirm the zip reproduces
shasum -a 256 "$LOCAL" "$RESIGNED"
if cmp -s "$LOCAL" "$RESIGNED"; then
  echo "✓ zip matches"
else
  echo "✗ zip mismatch, local build does not match the published zip" >&2
  exit 1
fi
```

## iOS

- **Canonical builder:** macOS on Apple Silicon with Xcode 27.0 (build 27A266a, iOS SDK build 24A430) selected by `xcode-select`
- **Official releases:** Built locally; releases after v0.1.0-rc.2.1 are also [rebuilt on GitHub](#rebuilds-on-github). Only the sideload IPA can be compared byte for byte: Apple encrypts (FairPlay) and re-signs TestFlight and AltStore PAL builds
- Cross-compilation table **for iOS builds**:

    |          | On x86_64 | on arm64    |
    | -------- | --------- | ----------- |
    | On macOS | Untested  | _Canonical_ |

- Pinned inputs:

    | Component                                         | Where it's pinned                                                            |
    | ------------------------------------------------- | ---------------------------------------------------------------------------- |
    | Xcode (clang, ld, Swift, `ibtool`) and iOS SDK    | `scripts/ios/sideload.ts`, checked before the build and in Info.plist        |
    | Rust toolchain with `llvm-tools`, CMake, Perl, Go | `rust-toolchain.toml` (Rust version) and `flake.lock`                        |
    | Checkout path and `CARGO_HOME`                    | remapped to `/open-grind` and `/cargo` by `nix/common.nix` and `nix/ios.nix` |
    | `Info.plist`                                      | rewritten with sorted keys and without `BuildMachineOSBuild`                 |
    | Mach-O `LC_UUID`                                  | recomputed from the stripped binary, also in the archive's dSYM              |
    | SwiftRs, the Swift package Tauri uses             | commit in `src-tauri/patches/tauri@2.11.6.patch`                             |
    | Objective-C stubs                                 | `-objc_stubs_small` in `src-tauri/gen/apple/project.yml`                     |
    | Ad-hoc signature                                  | `flake.lock` (nixpkgs `rcodesign`)                                           |
    | Zip archive                                       | `flake.lock` (nixpkgs `zip`)                                                 |
    | `codesign_allocate`                               | `flake.lock` (nixpkgs `cctools`)                                             |
    | App icon (`Assets.car`)                           | `src-tauri/gen/apple/AppIcon/`, committed (`actool` output varies)           |

Up to v0.1.0-rc.2.1, `ld` picks one of two equal entries for these stubs at random, so only about every second build matches the release. If yours doesn't, build again.

The IPA is signed ad-hoc without entitlements, so sideloaders re-sign it with their own identity. It leaves out the notification service extension, which only works with Open Grind's push entitlement.

```bash
# 1. Reproduce the IPA locally
git checkout v<tag>
nix run .#build-ios
LOCAL=src-tauri/target/release/artifacts/open-grind-v<tag>-ios.ipa

# 2. Fetch from https://git.opengrind.org/open-grind/open-grind/releases
PUBLISHED=/path/to/open-grind-v<tag>-ios.ipa

# 3. Confirm the IPA reproduces
shasum -a 256 "$LOCAL" "$PUBLISHED"
if cmp -s "$LOCAL" "$PUBLISHED"; then
  echo "✓ IPA matches"
else
  echo "✗ IPA mismatch, local build does not match the published IPA" >&2
  exit 1
fi
```
