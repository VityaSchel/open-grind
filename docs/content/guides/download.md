---
prev: false
next: false
title: 'Download Open Grind'
titleTemplate: ':title — free & open source Grindr client'
---

<script setup>
    import { VPButton } from 'vitepress/theme';
</script>

# Download Open Grind

> [!Warning] Never download Open Grind from unofficial sources.
> The only official sources of Open Grind are https://git.opengrind.org/open-grind/open-grind/releases, [Google Play](https://play.google.com/store/apps/details?id=org.opengrind), [F-Droid](https://f-droid.org/packages/org.opengrind/) and, for iPhone, [AltStore PAL and TestFlight](#ios). All releases are [signed](https://git.opengrind.org/open-grind/open-grind/src/branch/main/KEYS.md) and [reproducible](https://git.opengrind.org/open-grind/open-grind/src/branch/main/REPRODUCIBILITY.md).

## Android

<div class="vpbuttons-row">
    <VPButton href="https://git.opengrind.org/open-grind/open-grind/releases/download/v0.1.0-rc.2.1/open-grind-v0.1.0-rc.2.1-android.apk" size="medium">Download for Android (apk)</VPButton>
    <VPButton href="https://f-droid.org/packages/org.opengrind/" size="medium" theme="alt">Get it on F-Droid</VPButton>
    <VPButton href="https://play.google.com/store/apps/details?id=org.opengrind" size="medium" theme="alt">Install from Google Play</VPButton>
</div>

- Optionally download a smaller APK for your processor type: [arm64-v8a](https://git.opengrind.org/open-grind/open-grind/releases/download/v0.1.0-rc.2.1/open-grind-v0.1.0-rc.2.1-android-arm64-v8a.apk), [armeabi-v7a](https://git.opengrind.org/open-grind/open-grind/releases/download/v0.1.0-rc.2.1/open-grind-v0.1.0-rc.2.1-android-armeabi-v7a.apk), [x86_64](https://git.opengrind.org/open-grind/open-grind/releases/download/v0.1.0-rc.2.1/open-grind-v0.1.0-rc.2.1-android-x86_64.apk), [x86](https://git.opengrind.org/open-grind/open-grind/releases/download/v0.1.0-rc.2.1/open-grind-v0.1.0-rc.2.1-android-x86.apk).
- F-Droid and APK releases are signed with the same key. Google Play releases are signed with Google's key ([Verify Google Play install](https://git.opengrind.org/open-grind/open-grind/src/branch/main/BUILDING.md#verify-google-play-install)). You can't switch between differently-signed releases without uninstalling from both main and work profile/secure folder.
- Add-ons can't be installed by the Google Play version. Install them from their pages: [Sign in with Google](/guides/sign-in-with-google#installed-from-google-play), [Notifications](/guides/notifications), [reCAPTCHA helper](/guides/recaptcha-helper#installed-from-google-play).

## iOS

Requires an iPhone with iOS 16.4 or later. There is no iPad build.

<div class="vpbuttons-row">
    <VPButton href="https://altstore.io/source/git.opengrind.org/api/packages/open-grind/altstore/source.pal.json?app=org.opengrind.app" size="medium">Get it from AltStore PAL (EU, Brazil, Japan only)</VPButton>
    <VPButton href="https://testflight.apple.com/join/UGpCX6BC" size="medium" theme="alt">Get it from TestFlight</VPButton>
</div>

- AltStore PAL is the recommended official way to install Open Grind to iPhone
- TestFlight builds need the TestFlight app and expire 90 days after they're uploaded
- Sideloaded builds expire every 7 days

<details>
<summary>Sideload the IPA (advanced)</summary>

<div class="vpbuttons-row">
    <VPButton href="https://altstore.io/source/git.opengrind.org/api/packages/open-grind/altstore/source.json?app=org.opengrind.app" size="medium" theme="alt">Sideload with AltStore</VPButton>
    <VPButton href="https://git.opengrind.org/open-grind/open-grind/releases/download/v0.1.0-rc.2.1/open-grind-v0.1.0-rc.2.1-ios.ipa" size="medium" theme="alt">Download for iPhone (ipa)</VPButton>
</div>

The IPA isn't signed by Apple, so iOS doesn't install it as is. Install it with [AltStore Classic](https://altstore.io), [SideStore](https://sidestore.io) or [Sideloadly](https://sideloadly.io), which sign it with your own Apple ID.

- **With a free Apple ID**, refresh Open Grind in AltStore, SideStore or Sideloadly every 7 days, or it stops opening. You can have at most 3 sideloaded apps at a time. With a paid Apple Developer account, it lasts a year.
- **To verify the download**, follow [Reproducibility → iOS](https://git.opengrind.org/open-grind/open-grind/src/branch/main/REPRODUCIBILITY.md#ios).

</details>

## Windows

<div class="vpbuttons-row">
    <VPButton href="https://git.opengrind.org/open-grind/open-grind/releases/download/v0.1.0-rc.2.1/open-grind-v0.1.0-rc.2.1-windows-x86_64.exe" size="medium">Download for Windows x86_64</VPButton>
    <VPButton href="https://git.opengrind.org/open-grind/open-grind/releases/download/v0.1.0-rc.2.1/open-grind-v0.1.0-rc.2.1-windows-arm64.exe" size="medium">Download for Windows arm64</VPButton>
</div>

- **To uninstall**, use the bundled uninstall.exe. Check "delete app data" to delete the session and preferences.

## Linux

- If the window stays blank, flickers, closes instantly or draws parts of the app wrong, see [Rendering problems](#rendering-problems)

<details>
<summary>AppImage — recommended</summary>

The AppImage runs on any distribution that has WebKitGTK 4.1:

| Distribution   | Package               |
| -------------- | --------------------- |
| Debian, Ubuntu | `libwebkit2gtk-4.1-0` |
| Arch Linux     | `webkit2gtk-4.1`      |
| Fedora         | `webkit2gtk4.1`       |
| openSUSE       | `libwebkit2gtk-4_1-0` |

<div class="vpbuttons-row">
    <VPButton href="https://git.opengrind.org/open-grind/open-grind/releases/download/v0.1.0-rc.2.1/open-grind-v0.1.0-rc.2.1-linux-x86_64.AppImage" size="medium">Download for Linux x86_64 (AppImage)</VPButton>
    <VPButton href="https://git.opengrind.org/open-grind/open-grind/releases/download/v0.1.0-rc.2.1/open-grind-v0.1.0-rc.2.1-linux-arm64.AppImage" size="medium">Download for Linux arm64 (AppImage)</VPButton>
</div>

Make the AppImage executable before running it: `chmod +x open-grind-*.AppImage` or in GNOME Files: Properties &rarr; Permissions &rarr; "Executable as Program".

- **To play videos**, install a H.264 decoder. See [Install video codecs on Linux](/guides/codecs).
- **To add a desktop entry**, click App Settings &rarr; Display &rarr; "Show in apps menu".
- **To uninstall**, clear Open Grind's secrets from your Secret Service, then delete the AppImage.

</details>

<details>

<summary>deb (Debian, Ubuntu, Linux Mint, other Debian-based)</summary>

Auto-updater is not available for deb releases, update via apt repository.

<div class="vpbuttons-row">
    <VPButton href="https://git.opengrind.org/open-grind/open-grind/releases/download/v0.1.0-rc.2.1/open-grind-v0.1.0-rc.2.1-linux-x86_64.deb" size="medium">Download for Debian/Ubuntu x86_64 (deb)</VPButton>
    <VPButton href="https://git.opengrind.org/open-grind/open-grind/releases/download/v0.1.0-rc.2.1/open-grind-v0.1.0-rc.2.1-linux-arm64.deb" size="medium">Download for Debian/Ubuntu arm64 (deb)</VPButton>
</div>

- **To uninstall**, manually clear all secrets from your Secret Service, then run `apt purge`.

</details>

<details>
<summary>apt repository (Debian, Ubuntu, Linux Mint, other Debian-based)</summary>

Debian, Ubuntu and derivatives can install Open Grind from the project's own repository, so `apt` handles updates:

```sh
sudo install -d -m 0755 /etc/apt/keyrings
curl -fsSL https://git.opengrind.org/api/packages/open-grind/debian/repository.key \
	| sudo tee /etc/apt/keyrings/opengrind.asc > /dev/null
sudo tee /etc/apt/sources.list.d/opengrind.sources > /dev/null <<'EOF'
Types: deb
URIs: https://git.opengrind.org/api/packages/open-grind/debian
Suites: beta
Components: main
Signed-By: /etc/apt/keyrings/opengrind.asc
EOF
sudo apt update && sudo apt install open-grind
```

Open Grind is still in beta, so every release so far is published to the `beta` suite. Once stable, use `Suites: stable` to track those instead. To remove the repository, delete both files.

> [!Note] The repository index is signed by a key held on the server.
> The release artifacts and their `.minisig` signatures stay the canonical, reproducible download — the repository only exists so updates arrive through your package manager.

</details>

<!-- <details>
<summary>AUR (Arch Linux)</summary>

> [!Warning] AUR package is not officially-maintained.
> Review the PKGBUILD before every install and update.

The canonical PKGBUILD for Arch Linux can be found in [ci/aur/PKGBUILD](https://git.opengrind.org/open-grind/open-grind/src/branch/main/ci/aur/PKGBUILD).

AUR currently ships only `opengrind-bin`, which installs the binary from the official x86_64 deb.

```sh
yay -S opengrind-bin
```

</details> -->

### Rendering problems

Window is drawn with WebKitGTK and your graphics driver. With some combinations, parts of the window draw wrong.

1. Update your system. WebKitGTK 2.54 fixed several scrolling glitches.
2. Try closing Open Grind, then launching from a terminal with one of these settings:
   - `WEBKIT_SKIA_ENABLE_CPU_RENDERING=1` if icons, images or text look broken. Blur works.
   - `WEBKIT_DMABUF_RENDERER_FORCE_SHM=1` if the window flickers or turns black. Blur works.
   - `WEBKIT_DISABLE_DMABUF_RENDERER=1` if rows disappear while you scroll, or if nothing else helps. Blur is turned off and scrolling is less smooth.

   ```sh
   WEBKIT_DISABLE_DMABUF_RENDERER=1 ./open-grind-*.AppImage
   ```

For the deb<!-- or Arch package-->, run `WEBKIT_DISABLE_DMABUF_RENDERER=1 open-grind`.

On NVIDIA, the launcher already sets `__NV_DISABLE_EXPLICIT_SYNC=1`, which fixes the "Error 71 (Protocol error)" crash on Wayland. If the window only flickers, try `__NV_DISABLE_EXPLICIT_SYNC=0` before the settings above.

When you [report a rendering problem](https://git.opengrind.org/open-grind/open-grind/issues/new?template=.forgejo%2fissue_template%2fbug.yaml), include your GPU and driver version, your WebKitGTK version, whether you use Wayland or X11, and which settings you tried.

## macOS

<div class="vpbuttons-row">
    <VPButton href="https://git.opengrind.org/open-grind/open-grind/releases/download/v0.1.0-rc.2.1/open-grind-v0.1.0-rc.2.1-macos.zip" size="medium">Download for macOS (universal)</VPButton>
</div>

Requires macOS 11.6 or later. Extract Open&nbsp;Grind.app from the zip archive and open it. Open Grind updates itself in place, so it only runs from Applications: click "Move to Applications" when it asks.

- **Updating from 0.1.0-beta.5.1 or earlier**, macOS asks up to three times whether Open Grind may use what it saved in your keychain. Enter your Mac password and click "Allow" each time to stay signed in. If you deny, sign in again.
- **To install updates**, enable the auto-updater.
- **To verify the download**, follow [Reproducibility → macOS](https://git.opengrind.org/open-grind/open-grind/src/branch/main/REPRODUCIBILITY.md#macos).
- **To uninstall**, move the app from Applications to Trash. To also remove your data, delete the `org.opengrind.app` folders in `~/Library/Application Support`, `~/Library/Caches` and `~/Library/WebKit`, and the `org.opengrind.app` items in Keychain Access.

<details>

<summary>Alternative: Homebrew</summary>

Homebrew can install Open Grind from the project's own tap:

```sh
brew tap open-grind/tap https://git.opengrind.org/open-grind/homebrew-tap
brew trust open-grind/tap
brew install --cask open-grind
```

Always tap with the URL above. To uninstall, run `brew uninstall --cask open-grind` (add `--zap` to also delete your data, except the keychain items), then `brew untap open-grind/tap`.

</details>
