# Privacy Policy

Effective date: LAUNCH-DATE-PLACEHOLDER

Open Grind Governance, an unregistered project represented by Viktor Shchelochkov, makes the Open Grind app and runs the servers below. Contact: [admin@opengrind.org](mailto:admin@opengrind.org)

## Open Grind app

For the features you use, the app sends data straight to these services over encrypted connections, along with your IP address:

**Required:**

- **Grindr**: everything you do on Grindr, including sign-in details, profile, photos, messages, voice messages and location. [Policy](https://www.grindr.com/privacy-policy)
- **OpenStreetMap**: map tiles for the area shown. [Policy](https://osmfoundation.org/wiki/Privacy_Policy)

**Optional:**

- Only when using **Sign in with Google**:
  - **Google**: what you enter in Google's sign-in window. [Policy](https://policies.google.com/privacy)
- Only when using **Sign in with Facebook**:
  - **Meta**: what you enter in Facebook's sign-in window. [Policy](https://www.facebook.com/privacy/policy/)
- Only if you have **enabled GIPHY**:
  - **GIPHY**: your GIF searches and language, the GIFs you load, and that you use Grindr. [Policy](https://support.giphy.com/hc/en-us/articles/360032872931-GIPHY-Privacy-Policy)
- Only when using the **reCAPTCHA helper add-on**:
  - **Google**: device information, whenever Grindr asks for a captcha. [Policy](https://policies.google.com/privacy)
- Only in **Fast Mode** for notifications with the **FCM service add-on**:
  - **Google**: this device's Firebase installation ID and push token, and every notification Grindr sends through Firebase, including sender names and message text. [Policy](https://policies.google.com/privacy)
  - **Grindr**: that push token, so it can send your notifications.
- Only in **Fast Mode** for notifications with **push.opengrind.org**:
  - **push.opengrind.org**: see [below](#push-opengrind-org).
  - **Grindr**: the push token of the server's emulated device, so it can send your notifications there.

To stop sending data, turn the feature off or sign out. To delete data a service holds, ask that service; for Grindr, delete your Grindr account.

## Open Grind servers and websites

Your IP address is only used to answer your requests and to limit abuse. We keep nothing from it for more than an hour.

- **opengrind.org**: this website.
- **git.opengrind.org**: the app's update checks and add-on downloads.
  - _Only sign-up and sign-in pages_: uses **hCaptcha by Intuition Machines (US, certified under the EU-US Data Privacy Framework)**, which gets your IP address and browser data to check that you're human. [Policy](https://www.hcaptcha.com/privacy)
  - _Only if you create an account_: stores your username, email address and what you post until you delete the account; issues and comments you posted stay under a deleted-user placeholder unless you ask us to remove them.
- **i18n.opengrind.org**:
  - _Only if you sign in with your git.opengrind.org account_: stores your username and email address until you delete the account, keeps account events for 30 days, and keeps your translations in the project history.
- **matrix.opengrind.org**:
  - _Only if you join a Matrix chat room_: keeps a copy of the messages and member names of Open Grind's Matrix rooms for as long as the rooms exist, as every server in a room does.
- **admin@opengrind.org**:
  - _Only if you send an email_: keeps your emails until your request is handled.
- **push.opengrind.org**: see [below](#push-opengrind-org).

Legal basis: our legitimate interest in running these services (GDPR Art. 6(1)(f)), except for push.opengrind.org.

You can ask us for access to, correction, deletion or restriction of your data, and complain to a data protection authority.

You can object to this processing at any time.

### push.opengrind.org {#push-opengrind-org}

_Only if you turn on Fast Mode with push.opengrind.org_: receives your Grindr notifications and passes them to your phone. Everything stays in memory. [How it works](/guides/push-service)

- **What it passes on:** your Grindr notifications, including sender names, message text and profile IDs. They can reveal your sexual orientation. It encrypts them for your phone and doesn't keep them.
- **What it keeps:** the credentials of the emulated Android device that receives your notifications, your phone's push address, the keys used to encrypt for your phone, and when it last passed a notification on.
- **How long:** until you turn notifications off or sign out, until your push address stops working, or until the server restarts or needs the room.
- **Who else receives data:**
  - **Google Cloud** (Netherlands) runs the server as our processor. [Terms](https://cloud.google.com/terms/data-processing-addendum)
  - **Google** delivers Grindr's notifications to the server and can read them. [Policy](https://policies.google.com/privacy)
  - _On Android_: **your UnifiedPush app's server**, which you choose and which may be outside the EU, gets your notifications encrypted. It can see when they arrive.
  - _On iPhone_: **Apple Inc.** (US) gets your push token and your notifications encrypted. It can see when they arrive and for which app. Apple isn't certified under the EU-US Data Privacy Framework, so EU data protection law may not protect this data in the US. [Policy](https://www.apple.com/legal/privacy/)
- **Legal basis:** your explicit consent (GDPR Art. 6(1)(a) and Art. 9(2)(a), and on iPhone Art. 49(1)(a) for passing data to Apple). Withdraw it at any time by turning notifications off.
- **Your rights:** the server can't tell which record belongs to whom, so we can't find yours for you (GDPR Art. 11). Turning notifications off deletes it.

### Open Grind Notifications {#open-grind-notifications}

_Only if you use [Open Grind Notifications](/guides/open-grind-notifications)_, the iPhone app for copies of Open Grind you sign yourself. It sends its push token and encryption keys to push.opengrind.org when you pair it or send a test notification. Everything [above](#push-opengrind-org) applies.

If you run your own server, push.opengrind.org only passes your notifications to Apple, encrypted.

Tap "Unpair" or turn Fast Mode off in Open Grind to delete your record from the server.
