# Build Open Grind

Pick your platform, then a method within it. Everything below the platform sections applies to both.

- [Build Open Grind](#build-open-grind)
    - [Android](#android)
        - [Build apk with Nix in Docker (easiest)](#build-apk-with-nix-in-docker-easiest)
        - [Build apk with Nix only (faster)](#build-apk-with-nix-only-faster)
        - [Build apk manually (advanced)](#build-apk-manually-advanced)
        - [Sign Android build](#sign-android-build)
        - [Verify Android release](#verify-android-release)
        - [Publish to Google Play](#publish-to-google-play)
    - [Linux](#linux)
        - [Build Linux deb, AppImage (Docker/Podman)](#build-linux-deb-appimage-dockerpodman)
        - [Sign Linux build](#sign-linux-build)
        - [Verify Linux release](#verify-linux-release)
    - [Windows](#windows)
        - [Build Windows installer](#build-windows-installer)
        - [Sign Windows build](#sign-windows-build)
        - [Verify Windows release](#verify-windows-release)
    - [macOS](#macos)
        - [Build macOS app](#build-macos-app)
        - [Build for the App Store](#build-for-the-app-store)
        - [Sign and notarize macOS build](#sign-and-notarize-macos-build)
        - [Verify macOS release](#verify-macos-release)
    - [iOS](#ios)
        - [Run iOS app in the simulator](#run-ios-app-in-the-simulator)
        - [Build iOS sideload IPA](#build-ios-sideload-ipa)
        - [Build for TestFlight](#build-for-testflight)
        - [Verify iOS release](#verify-ios-release)
    - [Credential storage](#credential-storage)
    - [Reproducibility](#reproducibility)
    - [Sign a release](#sign-a-release)
    - [Verify minisign signature](#verify-minisign-signature)

## Android

### Build apk with Nix in Docker (easiest)

This method does not require installing Nix to your machine, but requires more disk space. It essentially automates [native Nix build method](#build-apk-with-nix-only-faster) for you with zero setup needed.

> [!IMPORTANT]
> **The image is pinned to `linux/amd64`.** The Android NDK ships only an x86_64 host cross-compiler — also the canonical reproducible target — so the build always runs in an `x86_64-linux` environment.
>
> **Apple Silicon:** the build runs under Docker Desktop's amd64 emulation and takes about 3-4 hours on an M1 Pro. The 4-ABI build OOMs at Docker Desktop's default ~8 GB, so raise the memory limit to **at least 12 GB** (Settings &rarr; Resources &rarr; Memory). To check your Mac first, build one ABI with `-e OPEN_GRIND_ANDROID_ABI=aarch64`.

Prerequisites:

- [Docker](https://docs.docker.com/get-started/get-docker/) with Compose installed
- ~30 GB of free disk space (the ~12 GB toolchain plus build caches; the first run needs ~15 GB transient)
- \>= 12 GB of RAM allocated to Docker

1. Install Docker on your host system
2. Build the thin image: `docker compose build`
3. Build the apk: `docker compose run --rm build`
4. Retrieve `open-grind-v<version>-android[-<abi>]-unsigned.apk` from `src-tauri/gen/android/app/build/outputs/apk/*/release/` on your host system
5. Follow [Sign Android build](#sign-android-build) steps to make the build installable on your Android device

To clean-up Docker after that:

```bash
docker compose down -v   # removes the toolchain + all cache volumes (~25 GB)
docker image rm open-grind-build   # removes the thin image
```

### Build apk with Nix only (faster)

Open Grind ships a [Nix flake](./flake.nix) that pins the entire Android toolchain — Rust, the JDK, the Android SDK, the NDK, Gradle, Bun, and Node.js — so a native build on x86_64 Linux reproduces the release. On Apple Silicon, only the [Docker build](#build-apk-with-nix-in-docker-easiest) does.

- [Nix](https://nixos.org/download) >= 2.18
- ~30 GB of disk space

1. Install and configure Nix on your host system
2. Run `nix run .#build-android`
3. Retrieve `open-grind-v<version>-android[-<abi>]-unsigned.apk` from `src-tauri/gen/android/app/build/outputs/apk/*/release/` on your host system

> [!NOTE]
> First time you run `nix develop` or `nix run` in Open Grind's repository, Nix will download and setup about 3 GB environment, which might take some time, depending on your internet connection speed.

> [!NOTE]
> If you use [direnv](https://direnv.net/), the bundled [.envrc](./.envrc) activates the dev shell automatically when you `cd` into the repository. `nix run .#build-*` started from a dev shell drops its environment and keeps only `HOME`, `USER`, `LOGNAME`, `TERM`, locale, proxy and CA certificate variables, `CARGO_HOME`, `XWIN_CACHE_DIR`, `NODE_OPTIONS`, `OPEN_GRIND_*`, `MACOS_*` and the `PATH` entries outside the Nix store.

### Build apk manually (advanced)

If you already have an Android toolchain (e.g. via Android Studio) and Rust installed, you can build against those directly. This reuses what is already on your machine instead of downloading the pinned ~12 GB toolchain, so it saves a lot of disk, but the artifact is not reproducible.

Prerequisites:

- **Rust** via [rustup](https://rustup.rs) — [rust-toolchain.toml](./rust-toolchain.toml) pins 1.95.0 and lists the Android targets, which rustup installs automatically the first time you build in the repo
- **JDK 21** (e.g. [Temurin](https://adoptium.net), or Android Studio's bundled JDK) — 17+ will likely build but won't match a release
- **Android SDK** via Android Studio's SDK Manager (or the command-line `sdkmanager`): SDK Platform 36, Build-Tools 35.0.0, NDK 29.0.14206865, CMake 3.22.1
- **[Bun](https://bun.sh)**

1. Point Tauri at your SDK / NDK / JDK:

```bash
export JAVA_HOME="$(/usr/libexec/java_home -v 21)" # or your JDK 21 path
export ANDROID_HOME="$HOME/Android/sdk" # or your Android SDK path
export NDK_HOME="$ANDROID_HOME/ndk/29.0.14206865"
```

2. Build:

```bash
bun install
bun run tauri android build --apk
```

3. Retrieve the apk from `src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release-unsigned.apk` on your host system
4. Follow [Sign Android build](#sign-android-build) to make the build installable on your Android device

### Sign Android build

You need to follow these instructions in order to install the APK on an Android device, otherwise attempts to install it will throw "App not installed as package appears to be invalid." error. Not required for reproducibility verification. Never commit or otherwise publish anything about your keystore.

1. Create a JKS once:

```bash
keytool -genkey -v \
  -keystore ~/.config/open-grind/release.jks \
  -alias open-grind \
  -keyalg EC \
  -groupname secp256r1 \
  -sigalg SHA256withECDSA \
  -validity 20000
```

2. Create keystore.properties:

```bash
cp /path/to/open-grind/contrib/keystore.properties.example ~/.config/open-grind/keystore.properties
# Edit ~/.config/open-grind/keystore.properties, note the password
```

3. Sign the apk:

```bash
OPEN_GRIND_KEYSTORE_PROPERTIES=~/.config/open-grind/keystore.properties \
  bun /path/to/open-grind/ci/sign.ts /path/to/open-grind.apk /out/path/to/open-grind-signed.apk
```

### Verify Android release

- [Verify minisign signature](#verify-minisign-signature) to prove the APK was built by Open Grind developers
- [Reproduce the release](./REPRODUCIBILITY.md#android) to prove the APK was built from the open source code

### Verify Google Play install

Google signs the APKs it delivers with its own key, so their signature says nothing about who built the code. The code transparency file inside them does: it lists the hash of every DEX file and native library, signed with a key only Open Grind developers hold.

1. Connect the device with the app installed from Google Play and check it with [bundletool](https://github.com/google/bundletool/releases):

```bash
bundletool check-transparency --mode=connected_device --package-name=org.opengrind
```

2. Compare the printed fingerprint of the code transparency key certificate with the one in [KEYS.md](./KEYS.md#platforms-signing).

Code transparency covers code only. Resources, assets and the manifest are not part of it.

### Publish to Google Play

The Play bundle removes the in-app updater, so it is built separately from the APK. Every release runs `play.yml`, which builds the bundle on several providers and publishes the verified `open-grind-unsigned-play` artifact.

A manual run with an empty tag builds the dispatched commit as a test build. Pick one provider, set `allow_dev` and give a `version_code` that no upload has used. Never release these artifacts.

1. Download the artifact from the `play` workflow run.

2. Add [code transparency](https://developer.android.com/guide/app-bundle/code-transparency) and sign it with the Play upload key. Each properties file has the same fields as [contrib/keystore.properties.example](./contrib/keystore.properties.example) and points at its own RSA keystore; the code transparency key needs at least 3072 bits. Signing fails unless the code transparency key is the one [KEYS.md](./KEYS.md) publishes:

```bash
OPEN_GRIND_PLAY_KEYSTORE_PROPERTIES=~/.config/open-grind/play-upload.properties \
OPEN_GRIND_PLAY_TRANSPARENCY_KEYSTORE_PROPERTIES=~/.config/open-grind/play-transparency.properties \
  nix develop .#play --command bun ci/sign.ts /path/to/open-grind-v<version>-android-unsigned.aab
```

3. Upload the bundle, its release notes and the store listing to the internal track from a checkout of the release tag, so the listing matches the bundle. Use `SUPPLY_RELEASE_STATUS=draft` until the app's first release leaves draft in the Play Console. fastlane cancels a review that is already running, so wait for it to finish first.

```bash
SUPPLY_JSON_KEY=~/.config/open-grind/play-service-account.json \
  nix develop .#play --command ci/play-upload.sh /path/to/open-grind-v<version>-android.aab
```

## Linux

- `.rpm` — tauri-bundler passes the version through unsanitised and RPM's `Version` cannot contain `-`, so every prerelease is rejected; there is no `rpm.version` override

### Build Linux deb, AppImage (Docker/Podman)

Built in a pinned Debian 12 container ([ci/linux/](./ci/linux)), linked against Debian 12's system libraries. The glibc floor is 2.34, (Debian 12+, Ubuntu 22.04+).

```bash
podman build -t open-grind-linux ci/linux
podman run --rm -v "$PWD:/work" open-grind-linux sh ci/linux/build.sh
```

`bun run package:linux` runs both. Docker takes the same two commands with `docker` in place of `podman`.

The result is `src-tauri/target/release/bundle/deb/open-grind-v<version>-linux-<arch>.deb` and `src-tauri/target/release/bundle/appimage/open-grind-v<version>-linux-<arch>.AppImage`. Each run empties both directories first, so they only ever hold the latest build.

The script repacks what `tauri build` generated with `dpkg-deb` under `SOURCE_DATE_EPOCH`, because tauri-bundler writes clock mtimes and unsorted entries ([tauri#13612](https://github.com/tauri-apps/tauri/issues/13612)).

AppImage is generated from `.deb`. The script writes the AppDir, runs `mksquashfs` under `SOURCE_DATE_EPOCH` and prepends the runtime pinned by `APPIMAGE_RUNTIME_TAG` in [ci/linux/Dockerfile](./ci/linux/Dockerfile).

- Don't use Nix shell for releases, its glibc is newer than any shipping distribution.
- Don't use `tauri build --bundles appimage`, it runs linuxdeploy, which downloads tooling at build time and over-bundles until the result fails to start against Mesa 25+ ([tauri#15665](https://github.com/tauri-apps/tauri/issues/15665)).

### Sign Linux build

Linux builds ship unsigned.

### Verify Linux release

- [Verify minisign signature](#verify-minisign-signature) to prove the .deb and .AppImage were built by Open Grind developers
- [Reproduce the release](./REPRODUCIBILITY.md#linux) to prove they were built from the open source code

## Windows

Windows is cross-compiled from Linux with [cargo-xwin](https://github.com/rust-cross/cargo-xwin). Two clean Linux builds of one commit write a reproducible exe and NSIS installer.

### Build Windows installer

Nix runs the full `tauri build --bundles nsis`. On first use cargo-xwin downloads Microsoft's CRT and Windows SDK (about 1 GB) into `~/.cache/cargo-xwin`.

```bash
# x86_64:
nix run .#build-windows-x64

# arm64:
nix run .#build-windows-arm64
```

The result is `src-tauri/target/<triple>/release/bundle/nsis/*-setup.exe`. Releases carry the published name instead, because [ci/windows/build.sh](./ci/windows/build.sh) renames it to `open-grind-v<version>-windows-<arch>.exe`.

To type-check the Rust library without bundling an installer:

```bash
nix develop .#windows-x64
cargo xwin check --manifest-path src-tauri/Cargo.toml --lib --target x86_64-pc-windows-msvc
```

### Sign Windows build

Windows builds ship unsigned.

### Verify Windows release

- [Verify minisign signature](#verify-minisign-signature) to prove the .exe was built by Open Grind developers
- [Reproduce the release](./REPRODUCIBILITY.md#windows) to prove the .exe was built from the open source code

## macOS

A macOS build needs a Mac. Nix pins the toolchain and remaps the build paths the compilers would otherwise bake into the binary, so the release build runs through the flake.

### Build macOS app

```bash
nix run .#build-macos
```

This builds a universal app, signs it ad-hoc unless `MACOS_SIGN_IDENTITY` is set, and writes the release zip to `src-tauri/target/release/artifacts/`. The ad-hoc zip [reproduces](./REPRODUCIBILITY.md#macos) byte for byte. The build always enables the `keychain` feature, ad-hoc builds therefore cannot read back credentials an earlier build wrote. A release build started from anywhere but `/Applications` or `~/Applications` offers to move itself into `/Applications`, or into `~/Applications` if it can't write to `/Applications`, and otherwise quits. Debug builds do not reproduce; the release profile is the default, `nix run .#build-macos -- --debug` to opt out.

### Build for the App Store

```bash
nix run .#build-macos -- --app-store
```

The default build uses three private macOS APIs: WebKit's `_setUseSystemAppearance:` for `-apple-visual-effect`, `drawsBackground`, and Security's `SecTranslocateCreateOriginalPathForURL`, which finds where a downloaded copy really is when macOS runs it from a temporary folder, so moving it to Applications leaves no second copy.

### Sign and notarize macOS build

| Variable              | Default | Description                                                                     |
| --------------------- | ------- | ------------------------------------------------------------------------------- |
| `MACOS_SIGN_IDENTITY` | `-`     | `-` is ad-hoc                                                                   |
| `MACOS_NOTARY_KEY_ID` | unset   | App Store Connect API key ID; with `MACOS_NOTARY_ISSUER`, notarizes and staples |
| `MACOS_NOTARY_ISSUER` | unset   | App Store Connect API key issuer ID                                             |

Ad-hoc builds are signed by the pinned `rcodesign`. Developer ID builds are signed by macOS `codesign` and notarized by the Command Line Tools' `notarytool` with the key at `~/.appstoreconnect/private_keys/AuthKey_<key ID>.p8`. A Developer ID build also writes the ad-hoc zip to `src-tauri/target/release/ad-hoc/` and fails unless the shipped app, re-signed ad-hoc, matches it byte for byte.

```bash
MACOS_SIGN_IDENTITY="Developer ID Application: Name (TEAMID)" \
MACOS_NOTARY_KEY_ID=KEYID \
MACOS_NOTARY_ISSUER=issuer-uuid \
  nix run .#build-macos
```

### Verify macOS release

- [Verify minisign signature](#verify-minisign-signature) to prove the .zip was built by Open Grind developers
- [Reproduce the release](./REPRODUCIBILITY.md#macos) to prove the .app was built from the open source code
- Run `spctl -a -vv "/Applications/Open Grind.app"` to see that Apple notarized it: `source=Notarized Developer ID`

## iOS

An iOS build needs an Apple Silicon Mac with [Nix](https://nixos.org/download), [Bun](https://bun.sh) and Xcode 27.0 (27A266a) with the iOS 27 SDK (24A430), selected with `xcode-select`. The app runs on iPhone with iOS 16.4 or later.

### Run iOS app in the simulator

```bash
bun run dev:ios
```

This runs `tauri ios dev` on a simulator. `OG_SIMULATOR=<name>` picks the simulator, `OPEN_GRIND_DEMO=1` builds the demo with mock data.

### Build iOS sideload IPA

```bash
bun run package:ios
```

This runs `nix run .#build-ios`, which builds the app, drops the notification service extension, signs it ad-hoc without entitlements and writes `src-tauri/target/release/artifacts/open-grind-v<version>-ios.ipa`. It stops unless the selected Xcode and iOS SDK are the builds above. The IPA [reproduces](./REPRODUCIBILITY.md#ios) byte for byte. To install it, re-sign it with your own Apple ID through AltStore Classic, SideStore or Sideloadly.

### Build for TestFlight

```bash
APP_STORE_CONNECT_KEY_ID=KEYID \
APP_STORE_CONNECT_ISSUER=issuer-uuid \
  bun run package:ios -- --testflight --upload
```

The key must be an App Store Connect team API key with the Admin role, at `~/.appstoreconnect/private_keys/AuthKey_<key ID>.p8`; Xcode uses it to create the distribution certificate and the profiles for the app and its notification service extension. The build writes `src-tauri/gen/apple/build/arm64/Open Grind.ipa`. `--upload` sends it to App Store Connect; without it, the script prints the upload command. With the project's bundle ID, `--upload` works only from an unchanged checkout of the release tag. Apple encrypts and re-signs TestFlight builds, so they don't reproduce.

### Verify iOS release

- [Verify minisign signature](#verify-minisign-signature) to prove the .ipa was built by Open Grind developers
- [Reproduce the release](./REPRODUCIBILITY.md#ios) to prove the .ipa was built from the open source code

## Credential storage

Open Grind keeps the session, device identity, and media signing key in the platform's own credential store: Keychain on iOS, Keystore on Android, Credential Manager on Windows, and the Secret Service (GNOME Keyring, KWallet, etc) over D-Bus on Linux.

Two targets fall back to a file store: `credentials/` in the app data directory, each file `0600` inside a `0700` directory.

- macOS, by default. Keychain entries are tied to the code-signing identity, so an unsigned build cannot read back what an earlier build wrote, which breaks local development ([`ac38b2c`](https://git.opengrind.org/open-grind/open-grind/commit/ac38b2c)).
- Linux, only when no Secret Service is reachable, such as a headless box with no D-Bus session bus.

> [!IMPORTANT]
> A macOS build that is distributed must be code-signed and built with the `keychain` feature, which swaps the file store for the Keychain. [`nix run .#build-macos`](#build-macos-app) does both.

## Your own push server

Builds connect to push.opengrind.org unless you set these at build time. Use the values your [fcm-relay](https://git.opengrind.org/open-grind/fcm-relay) shows at `/v1/keys`:

- `OPEN_GRIND_PUSH_URL`: the server's `https://` address, with no path
- `OPEN_GRIND_PUSH_RELAY_KEY`: its `relayKey`
- `OPEN_GRIND_PUSH_VAPID_KEY`: its `vapidKey`

The build stops if only some of them are set, or if one is malformed. `nix run .#build-*` keeps them, as it keeps every `OPEN_GRIND_*` variable. Such a build doesn't reproduce the release. `bun run package:ios -- --testflight` refuses them for the project's bundle ID.

To sign iPhone builds with your own paid Apple developer account, run `bun scripts/ios-own-team.ts <bundle-id> <team-id>`. It switches the app, its notification service extension and its app group to your bundle ID and team.

- A copy that runs under the bundle ID it was built with gets notifications from your server directly.
- A copy re-signed under another bundle ID, as AltStore does, uses Open Grind Notifications.
- An iOS build with a bundle ID other than `org.opengrind.app` needs your own push server.

[Run your own push server](https://opengrind.org/guides/self-hosted-push) walks through both ways.

## Reproducibility

What is pinned, which builds reproduce, and how CI proves it: [REPRODUCIBILITY.md](./REPRODUCIBILITY.md).

## Sign a release

Releases are signed on the maintainer's Mac, never in CI. [ci/sign-release.sh](./ci/sign-release.sh) needs [Nix](https://nixos.org/download) and `gpg` with the public key the tag is signed with.

1. Run `build.yml` on the release commit with every artifact and every provider.
2. When it passes, push the signed release tag.
3. Build the macOS zip and the IPA with the [variables that sign and notarize](#sign-and-notarize-macos-build). [ci/build-apple.sh](./ci/build-apple.sh) builds from a fresh clone of the tag and passes on no other variables:

```bash
MACOS_SIGN_IDENTITY="Developer ID Application: Name (TEAMID)" \
MACOS_NOTARY_KEY_ID=KEYID \
MACOS_NOTARY_ISSUER=issuer-uuid \
  ci/build-apple.sh v<version>
```

4. Sign:

```bash
ci/sign-release.sh v<version>
```

`sign-release.sh` downloads the files of the `build.yml` run. It asks for the minisign passphrase only if:

- the tag is signed with the pinned key, names the version it builds and is on the forge
- the checksums in every provider's own build logs match the downloaded files
- the macOS zip is signed by the Apple team in [KEYS.md](./KEYS.md), notarized and stapled
- the macOS zip and the IPA carry the time of the tag's commit

It writes these files to `src-tauri/target/release/open-grind-v<version>`:

- every release file and its `.minisig`
- `SHA256SUMS`, the hash of every release file and the commit they were built from, and `SHA256SUMS.minisig`
- `notes.md`, the end of the release notes

Attach all of them except `notes.md` to a draft release, end its notes with `notes.md`, then publish it.

GitHub has no part in signing. It rebuilds the tag on its own, waits up to 5 hours for the published release and attests the files if they match. If you publish later, or GitHub had no free machine, re-run the failed jobs of its `Reproduce` run within 30 days of pushing the tag.

No other machine checks the macOS and iOS files before you publish them. If GitHub finds a difference, copy the release notes and delete the release, but not its tag, so the app stops offering it. Remove it from the apt, Homebrew and AltStore repositories too. If the files turn out to be right, publish them again from `src-tauri/target/release/open-grind-v<version>`.

## Verify minisign signature

Published artifacts are signed with [minisign](https://jedisct1.github.io/minisign/) signature. You can confirm the key and its provenance in [KEYS.md](./KEYS.md).

[Install minisign](https://github.com/jedisct1/minisign#installation), then check the .minisig signature of downloaded artifact at `/path/to/file`:

```bash
PUBLISHED=/path/to/file

if minisign -Vm "$PUBLISHED" -P RWReleaseOpenGrindurRQcmR+NovOaU5IEU3LM5l6TcXJvOGYw2m4O+; then
  echo "✓ signature valid and verified"
else
  echo "✗ signature invalid, do not install this" >&2
  exit 1
fi
```

Releases after v0.1.0-rc.2.1 also have a signed `SHA256SUMS`, which names the commit and the hash of every file. Download it and `SHA256SUMS.minisig` next to the files you want to check:

```bash
minisign -Vm SHA256SUMS -P RWReleaseOpenGrindurRQcmR+NovOaU5IEU3LM5l6TcXJvOGYw2m4O+ &&
  sha256sum --ignore-missing -c SHA256SUMS
```

`sha256sum` prints `OK` next to every file that matches. It also warns about one improperly formatted line, the one that names the commit.
