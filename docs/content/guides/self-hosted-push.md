---
prev: false
next: false
title: "Run your own push server"
---

# Run your own push server

[Fast Mode](/guides/notifications#android-push-server) on Android and [notifications on iPhone](/guides/notifications#ios) normally go through [push.opengrind.org](/guides/push-service). You can run the same program yourself instead: [fcm-relay](https://git.opengrind.org/open-grind/fcm-relay), a single file with no dependencies.

::: danger Your server reads everything
fcm-relay sees every Grindr notification in plain text, including messages. Run it only for yourself and people who trust you.
:::

You need:

- A computer that's always on: a home server, a Raspberry Pi or a small VPS
- A domain name pointing at it, such as `push.example.org`
- Your own build of Open Grind: official builds only talk to push.opengrind.org
- For iPhone, a Mac that [builds Open Grind for iOS](https://git.opengrind.org/open-grind/open-grind/src/branch/main/BUILDING.md#ios), and either [Open Grind Notifications](/guides/open-grind-notifications) or a paid Apple developer account

## 1. Start fcm-relay

Download fcm-relay for your system from its [releases](https://git.opengrind.org/open-grind/fcm-relay/releases), then start it. On Linux with systemd:

```sh
sudo install -m755 ./fcm-relay /usr/local/bin/fcm-relay
sudo curl -fLo /etc/systemd/system/fcm-relay.service https://git.opengrind.org/open-grind/fcm-relay/raw/tag/v2.0.2/deploy/fcm-relay.service
sudo systemctl enable --now fcm-relay
```

It listens on `127.0.0.1:8080`. The fcm-relay page covers [macOS, Windows and BSD](https://git.opengrind.org/open-grind/fcm-relay#2-install-and-start-it).

## 2. Put it behind HTTPS

Open Grind only connects over HTTPS. [Caddy](https://caddyserver.com/) gets a certificate by itself and keeps no access log:

```
push.example.org {
	reverse_proxy 127.0.0.1:8080
}
```

If you use another proxy, turn its access log off: fcm-relay never logs IP addresses, and your proxy shouldn't either.

## 3. Copy your server's keys

```sh
curl https://push.example.org/v1/keys
```

The answer has your `relayKey` and `vapidKey`. They stay the same as long as you keep `relay.key` in fcm-relay's data folder (`/var/lib/fcm-relay` under systemd). A new key means every phone has to turn notifications on again.

## 4. Build Open Grind for your server

Set your server's address and keys before you build:

```sh
export OPEN_GRIND_PUSH_URL=https://push.example.org
export OPEN_GRIND_PUSH_RELAY_KEY=04…  # relayKey from step 3
export OPEN_GRIND_PUSH_VAPID_KEY=B…   # vapidKey from step 3
```

The build stops if one of them is missing or doesn't look like the value from step 3. Your server needs a certificate from a public authority, like the Let's Encrypt certificate Caddy gets.

### Android {#android}

Build the APK with any of the [Android build methods](https://git.opengrind.org/open-grind/open-grind/src/branch/main/BUILDING.md#android). The Docker build needs the values passed into its container:

```sh
docker compose run --rm -e OPEN_GRIND_PUSH_URL -e OPEN_GRIND_PUSH_RELAY_KEY -e OPEN_GRIND_PUSH_VAPID_KEY build
```

Then [sign the APK](https://git.opengrind.org/open-grind/open-grind/src/branch/main/BUILDING.md#sign-android-build) and install it.

### iPhone with Open Grind Notifications {#iphone-with-open-grind-notifications}

For copies you sign yourself with AltStore Classic, SideStore or Sideloadly:

1. Build the [sideload IPA](https://git.opengrind.org/open-grind/open-grind/src/branch/main/BUILDING.md#build-ios-sideload-ipa) with `bun run package:ios`
2. Sign and install it as usual
3. Install [Open Grind Notifications](/guides/open-grind-notifications)

Apple only delivers to Open Grind Notifications through the project's Apple account, so your server hands each notification to push.opengrind.org, which passes it on to Apple. Your server encrypts it for your iPhone first: push.opengrind.org sees when a notification arrives, not what it says. Keep your server's clock right, because each hand-off is signed for 5 minutes.

### iPhone with your own Apple developer account {#iphone-with-your-own-apple-developer-account}

With a paid Apple developer account, your server sends notifications to Apple itself and no Open Grind server is involved.

1. Pick a bundle ID you own, such as `org.example.grind`, and switch the project to it and your team ID:

   ```sh
   bun scripts/ios-own-team.ts org.example.grind TEAM123456
   ```

   This also renames the notification service extension to `org.example.grind.NotificationService` and the app group to `group.org.example.grind`.

2. In your developer account, create an APNs key under Certificates, Identifiers & Profiles → Keys → Apple Push Notifications service, and download its `.p8` file. Apple lets you download it only once.
3. [Give fcm-relay the key](https://git.opengrind.org/open-grind/fcm-relay#5-ios-your-own-apns-key-optional), with your bundle ID as `--apns-topic`.
4. In App Store Connect, add an app with your bundle ID.
5. [Build for TestFlight](https://git.opengrind.org/open-grind/open-grind/src/branch/main/BUILDING.md#build-for-testflight) with your own App Store Connect key and `--upload`, then install the build from TestFlight.

## 5. Turn on notifications

### Android: set up UnifiedPush {#unifiedpush}

fcm-relay delivers to your phone through a [UnifiedPush](https://unifiedpush.org/users/distributors/) app. [ntfy](https://unifiedpush.org/users/distributors/ntfy/) is the easiest:

1. Install ntfy and open it once
2. In Open Grind, go to **App Settings → Notifications**
3. Choose "push.example.org + UnifiedPush", read what your server processes and tap "Agree and continue"
4. If Android asks, choose ntfy

To keep the last hop on your own servers too, [run your own ntfy server](https://docs.ntfy.sh/install/) and set it as the default server in the ntfy app. It must be reachable from the internet over HTTPS, and if it restricts access, let anyone write to UnifiedPush topics:

```sh
ntfy access everyone 'up*' write-only
```

### iPhone {#iphone}

With Open Grind Notifications, follow [its guide](/guides/open-grind-notifications#pair). With your own developer account:

1. Go to **App Settings → Notifications**
2. Turn on "Enable notifications" and allow notifications
3. Choose "push.example.org", read what your server processes and tap "Agree and continue"

## Keep it running

- Check that it's up with `curl https://push.example.org/v1/health`
- Read its log with `sudo journalctl -u fcm-relay`
- Update it by replacing the binary and running `sudo systemctl restart fcm-relay`. It keeps every phone's sign-up in its data folder, so notifications continue after a restart.

## Without a push server {#without-a-push-server}

If you sign Open Grind yourself and don't want your notifications to pass any Open Grind server, [pull request #513](https://git.opengrind.org/open-grind/open-grind/pulls/513) shows notifications from the app itself and keeps it running in the background by playing silence. It isn't part of Open Grind and costs battery.
