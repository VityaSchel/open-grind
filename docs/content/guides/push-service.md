---
prev: false
next: false
title: "push.opengrind.org"
---

# push.opengrind.org

push.opengrind.org is the server behind [Fast Mode](/guides/notifications#android-push-server) on Android phones that use UnifiedPush. It receives your Grindr notifications in place of Google Play services and passes them to your phone.

See also the [privacy policy](/privacy#push-opengrind-org).

## How notifications reach you

1. Grindr sends notifications through Google's Firebase. The server keeps one emulated Android device per phone to receive them.
2. The server signs each notification, pads it to a fixed size and encrypts it for your phone. It doesn't filter notifications; Open Grind decides what to show.
3. Your UnifiedPush app's server delivers the encrypted notification.
4. Open Grind checks the signature and decrypts the notification on your phone.

## What the server can see

While it passes a notification on, the server has its plain text in memory, including the sender's name and the message text.

It never gets your Grindr password or session. Open Grind itself tells Grindr where to send notifications.

Everything it holds about your phone stays in memory and is gone after a restart.

## How Open Grind checks the server

The server runs in Google's Confidential Space, on a machine with encrypted memory. Google signs a statement about which server image is running, in which project, and which key the connection uses. Before it sends the server anything else, Open Grind checks that:

- the statement is signed by Google, current, and made for this server and this connection
- the image is one of those listed in your version of Open Grind; the server can't change that list
- the image runs without debugging and without changed settings
- the server reports no alarm

It repeats this with every request, and about once an hour in the background.

| What happens | What Open Grind does |
| --- | --- |
| The genuine server fails a check or reports an alarm | Turns Fast Mode off, asks Grindr to stop sending notifications there, and sends the server nothing more |
| The genuine server runs an image that your version doesn't know | The same, and asks you to update Open Grind |
| Anything else, such as no network, a wrong clock or another server answering | Tries again later and sends nothing |

The server also watches who may change its own access rules, and sends every phone a signed alarm if it finds a change that it doesn't expect. Alarms stay recorded on your phone after a restart of the server.

## Limits

- You rely on Google and AMD: on Google's statements, and on the hardware that encrypts the server's memory.
- The checks show which image is running, not that it has no bugs.
- Whoever runs the server or its network can see when phones connect and when notifications pass, and can stop the service.
- Your UnifiedPush app's server can see when you get notifications, and that they come from push.opengrind.org. It can't read them.
- The server looks for unexpected changes every 10 minutes. A change made and undone in between can be missed, and an alarm can be delayed by blocking the server's network.

## When notifications pause

The server forgets every phone when it restarts. Notifications pause until Open Grind signs up again, which it does by itself:

- Before a planned restart, the server tells phones to expect it.
- Otherwise Open Grind notices in the background, at most once an hour. Android can delay this, up to about a day for apps you rarely open. Opening Open Grind makes it check sooner.
- After a restart, phones sign up in turn, which can take more than an hour when there are many.

With ntfy.sh as the server of your UnifiedPush app, a phone that has been offline for more than four days also pauses until you open Open Grind.

## Your own server

Self-host [fcm-relay](https://git.opengrind.org/open-grind/fcm-relay) and change the server in Open Grind's source code to build your own app. Your build checks your server's keys instead of Google's statement.

Whoever runs a server like this can read all notifications that pass through it.
