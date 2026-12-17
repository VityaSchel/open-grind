---
prev: false
next: false
title: "Run your own push server"
---

# Run your own push server

[Fast Mode](/guides/notifications#android-push-server) normally gets your notifications through [push.opengrind.org](/guides/push-service). You can run the same program yourself instead: [fcm-relay](https://git.opengrind.org/open-grind/fcm-relay), a single file with no dependencies.

::: danger Your server reads everything
fcm-relay sees every Grindr notification in plain text, including messages. Run it only for yourself and people who trust you.
:::

You need:

- A computer that's always on: a home server, a Raspberry Pi or a small VPS
- A domain name pointing at it, such as `push.example.org`
- Your own build of Open Grind for Android: official builds only talk to push.opengrind.org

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

Follow the [manual Android build](https://git.opengrind.org/open-grind/open-grind/src/branch/main/BUILDING.md#build-apk-manually-advanced), with these values set and the `push-e2e` feature added:

```sh
export OG_PUSH_E2E_URL=https://push.example.org
export OG_PUSH_E2E_RELAY_KEY=04…  # relayKey from step 3
export OG_PUSH_E2E_VAPID_KEY=B…   # vapidKey from step 3
export OG_PUSH_E2E_ROOT=$PWD/isrgrootx1.pem
bun run tauri android build --apk --features push-e2e
```

`OG_PUSH_E2E_ROOT` is the root certificate behind your HTTPS certificate, as a PEM or DER file. For Let's Encrypt, which Caddy uses, download [ISRG Root X1](https://letsencrypt.org/certs/isrgrootx1.pem).

Then [sign the APK](https://git.opengrind.org/open-grind/open-grind/src/branch/main/BUILDING.md#sign-android-build) and install it.

## 5. Set up UnifiedPush on the phone

fcm-relay delivers to your phone through a [UnifiedPush](https://unifiedpush.org/users/distributors/) app. [ntfy](https://unifiedpush.org/users/distributors/ntfy/) is the easiest:

1. Install ntfy and open it once
2. In Open Grind, go to **App Settings → Notifications**
3. Choose "push.example.org + UnifiedPush", read what your server processes and tap "Agree and continue"
4. If Android asks, choose ntfy

To keep the last hop on your own servers too, [run your own ntfy server](https://docs.ntfy.sh/install/) and set it as the default server in the ntfy app. It must be reachable from the internet over HTTPS, and if it restricts access, let anyone write to UnifiedPush topics:

```sh
ntfy access everyone 'up*' write-only
```

## Keep it running

- Check that it's up with `curl https://push.example.org/v1/health`
- Read its log with `sudo journalctl -u fcm-relay`
- Update it by replacing the binary and running `sudo systemctl restart fcm-relay`. It keeps every phone's sign-up in its data folder, so notifications continue after a restart.
