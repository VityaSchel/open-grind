---
prev: false
next: false
title: "push.opengrind.org"
---

# push.opengrind.org

Grindr sends instant notifications only to its own app. push.opengrind.org receives them for Open Grind and passes them to your phone.

[Fast Mode](/guides/notifications) uses it on iPhones and on Android phones with UnifiedPush.

## What it can see

The server reads your notifications in memory to encrypt them for your phone. It never stores them.

It runs in a secure environment attested by Google. Nobody can look inside it, including Open Grind's developers, so nobody can read your notifications there. Open Grind checks this before it sends the server anything.

Read the [technical details](https://git.opengrind.org/open-grind/push.opengrind.org/src/branch/main/HOW-IT-WORKS.md) and the [privacy policy](/privacy#push-opengrind-org).

## When notifications pause

The server forgets every phone when it restarts. Open Grind signs up again by itself, which can take more than an hour. Opening the app makes it faster.

If you use [Open Grind Notifications](/guides/open-grind-notifications), open Open Grind once to turn notifications back on.

## Run your own server {#self-hosting}

You can [run your own server](https://git.opengrind.org/open-grind/fcm-relay) instead. It also encrypts your notifications for your phone, and only you control it. To use it, you need to build Open Grind yourself.
