---
prev: false
next: false
title: "Notifications"
---

# Notifications

Open Grind supports the following notification categories in Grindr:

- **New messages**
- **Received taps**

To enable notifications, go to **App Settings → Notifications**. Support varies by platform.

## Android

On Android, choose one of two modes: [Slow Mode](#android-slow-mode) (default) or [Fast Mode](#android-fast-mode) (recommended).

To change alert level, sound, whether text of the notification appears on the lock screen, change settings in Android system settings directly.

### Slow Mode {#android-slow-mode}

Slow Mode is the default notifications mode on Android. Open Grind checks for new events in the background **about every 15 minutes**. Android may force the interval to be longer, for example in battery saver or when you haven't opened the app for a while.

Slow Mode doesn't notify about received taps, because Grindr marks you online every time an app checks for them. Use [Fast Mode](#android-fast-mode) to get tap notifications.

### Fast Mode {#android-fast-mode}

Fast Mode on Android **shows notifications instantly**. Choose how they arrive in Notifications settings: through the [FCM service add-on](#android-fcm-service-add-on) or through [push.opengrind.org + UnifiedPush](#android-push-server). The add-on is only listed on phones with Google Play services or microG.

#### FCM service add-on {#android-fcm-service-add-on}

The add-on uses closed-source Google's Firebase services, which requires installing Open Grind's [FCM service add-on](https://git.opengrind.org/open-grind/fcm-service) and having Google Play services or microG.

To enable Fast Mode with the add-on:

1. Choose "FCM service add-on" in Notifications settings and tap "Continue"
   - If your version of Open Grind allows direct add-on downloads, it will be downloaded & installed automatically, in which case you can skip the remaining steps
   - Otherwise (e.g. when Open Grind was installed from Google Play), download and install the add-on manually:
2. Open [fcm-service add-on releases](https://git.opengrind.org/open-grind/fcm-service/releases) page
3. Download `open-grind-fcm-service-<version>-android.apk` and open it; Android asks your browser for permission to install apps once
4. Return to Open Grind and choose "FCM service add-on" again to turn Fast Mode on

#### push.opengrind.org + UnifiedPush {#android-push-server}

Notifications come from Open Grind's server through a UnifiedPush app, without Google Play services or microG on the phone. See [how the server works](/guides/push-service).

Requires a [UnifiedPush distributor](https://unifiedpush.org/users/distributors/) app, such as [ntfy](https://unifiedpush.org/users/distributors/ntfy/), installed and set up first.

To enable Fast Mode with push.opengrind.org:

1. Choose "push.opengrind.org + UnifiedPush" in Notifications settings
2. Read what the server processes and tap "Agree and continue"
3. If Android asks, choose your UnifiedPush app
4. Wait for the setup to finish, up to a few minutes

Notes:

- Turning notifications off, choosing another option or signing out deletes your phone's record from the server. Choosing push.opengrind.org + UnifiedPush again asks for your consent again.
- Open Grind switches to Slow Mode if you remove the UnifiedPush app, or if the server fails a security check.
- Notifications [pause after the server restarts](/guides/push-service#when-notifications-pause), until Open Grind signs up again by itself.
- Notifications about received taps work, as with the add-on.
- To use your own server instead, see [Run your own push server](/guides/self-hosted-push).

## Windows

Notifications only arrive when Open Grind is running.

To change the banners, sound or lock screen previews, go to Settings → System → Notifications → Open Grind.

## macOS

Notifications only arrive when Open Grind is running.

To change the alert style, sound or previews, go to System Settings → Notifications → Open Grind.

## Linux

Open Grind shows notifications through your desktop's notification service. GNOME, KDE Plasma and most other desktops work out of the box. On a standalone window manager, install a notification service, such as [dunst](https://dunst-project.org/) or [mako](https://github.com/emersion/mako) manually.

Notifications only arrive when Open Grind is running.

To change how notifications look or sound, use your desktop's notification settings.

## iOS

Notifications on iPhone come instantly, through [push.opengrind.org](/guides/push-service) and Apple. How you turn them on depends on who signed your copy of Open Grind.

To change the sound or previews, go to iOS Settings → Notifications.

### Signed by the project {#ios-signed-by-the-project}

For builds signed by the project, such as those from AltStore PAL and TestFlight:

1. Go to **App Settings → Notifications**
2. Turn on "Enable notifications" and allow notifications
3. Read what the server processes and tap "Agree and continue"
4. Wait for the setup to finish, up to a few minutes

Open Grind turns notifications off if they stop working, for example when the server fails a security check. Turn them on again to repeat the setup.

### Signed by you {#ios-signed-by-you}

For copies you sign yourself, for example with AltStore Classic, SideStore or Sideloadly, [install Open Grind Notifications](/guides/open-grind-notifications).

This also applies if you sign with a paid Apple developer account. The paid account keeps your copy working for a year instead of 7 days, but the downloadable IPA has no notification permission of its own, so notifications still come through Open Grind Notifications.

### Your own push server {#ios-your-own-push-server}

You can also [run your own push server](/guides/self-hosted-push) and build Open Grind yourself. On iPhone, this works in two ways:

- [With Open Grind Notifications](/guides/self-hosted-push#iphone-with-open-grind-notifications): push.opengrind.org still passes your notifications to Apple, but it can't read them
- [With your own Apple developer account](/guides/self-hosted-push#iphone-with-your-own-apple-developer-account): notifications go from your server to Apple, without any Open Grind server
