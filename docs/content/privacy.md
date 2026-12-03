# Privacy Policy

Effective date: 2026-11-30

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
- Only in **Fast Mode** for notifications with **push.opengrind.org + UnifiedPush**:
  - **push.opengrind.org**: see [push.opengrind.org](#push-opengrind-org).
  - **Your UnifiedPush app and its server**, which you choose: a push address for Open Grind, and your notifications in encrypted form. See their policies.
  - **Grindr**: the push token of the server's emulated device, so it can send your notifications there.

To stop sending data, turn the feature off or sign out. To delete data a service holds, ask that service; for Grindr, delete your Grindr account.

On iOS, a reinstall erases your session, and app data stays out of backups.

The app's App Store privacy labels and privacy manifest list 13 data types as linked to you and used for app functionality, not for tracking. They describe what the app sends to Grindr, and to GIPHY for GIFs, to work. We receive none of it.

## Open Grind servers and websites

Your IP address is only used to answer your requests, and it's not stored.

- **opengrind.org**: this website.
- **app.opengrind.org**: the file that lets iOS AutoFill offer passwords saved for this domain in the app. Apple's CDN fetches it, not the app.
- **git.opengrind.org**: the app's update checks and add-on downloads.
  - _Only sign-up and sign-in pages_: uses **hCaptcha by Intuition Machines (US, certified under the EU-US Data Privacy Framework)**, which gets your IP address and browser data to check that you're human. [Policy](https://www.hcaptcha.com/privacy)
  - _Only if you create an account_: stores your username, email address and what you post until you delete the account; issues and comments you posted stay under a deleted-user placeholder unless you ask us to remove them.
- **i18n.opengrind.org**:
  - _Only if you sign in with your git.opengrind.org account_: stores your username and email address until you delete the account, keeps account events for 30 days, and keeps your translations in the project history.
- **matrix.opengrind.org**:
  - _Only if you join a Matrix chat room_: keeps a copy of the messages and member names of Open Grind's Matrix rooms for as long as the rooms exist, as every server in a room does.
- **admin@opengrind.org**:
  - _Only if you send an email_: keeps your emails until your request is handled.
- **apns.opengrind.org**:
  - _Only if you enable notifications on iOS_: through your fcm-relay, receives your iPhone's push token and encrypted notifications, which it can't read, passes them to **Apple Inc. (US)** with the explicit consent you give when you set it up (GDPR Art. 49(1)(a)), and forgets them within 24 hours. Apple isn't certified under the EU-US Data Privacy Framework, so EU data protection law may not protect this data in the US. You withdraw this consent by turning notifications off.

- **push.opengrind.org**: see [below](#push-opengrind-org).

Legal basis: our legitimate interest in running these services (GDPR Art. 6(1)(f)), except for push.opengrind.org.

You can ask us for access to, correction, deletion or restriction of your data, and complain to a data protection authority.

You can object to this processing at any time.

### push.opengrind.org {#push-opengrind-org}

_Only if you turn on Fast Mode with push.opengrind.org_: receives your Grindr notifications and passes them to your phone. [How it works and its limits](/guides/push-service)

- **What it processes:** every notification Grindr sends for your account, including sender names and message text, which can reveal your sexual orientation. It reads them in memory to sign and encrypt them for your phone, and never stores them.
- **What it holds, in memory only:** the credentials and the Firebase push token of the emulated Android device that receives your notifications, your phone's push address, and the key and secret used to encrypt notifications for your phone. It doesn't store your IP address, Grindr account or profile ID.
- **How long:** until you turn notifications off, choose another option or sign out, until your push address stops working, or until the server restarts, whichever comes first. If your phone can't reach the server to delete its record, the record lasts until one of the others. After a restart the app signs your phone up again, and notifications pause until then. There are no backups.
- **Who else receives data:**
  - **Google Cloud** (Netherlands) runs the server as our processor. [Terms](https://cloud.google.com/terms/data-processing-addendum)
  - **Google** delivers Grindr's notifications to the emulated device through Firebase, and can read them, as it can for any Android phone. [Policy](https://policies.google.com/privacy)
  - **Your UnifiedPush app's server**, which you choose and which may be outside the EU, gets your notifications encrypted and all of the same size. It can see when they arrive and that push.opengrind.org sent them.
- **Legal basis:** your explicit consent (GDPR Art. 6(1)(a) and Art. 9(2)(a)), which you give before the setup. Withdraw it at any time by turning notifications off in Open Grind.
- **Your rights:** the server can't tell which record belongs to whom, so we can't find yours for you (GDPR Art. 11). Turning notifications off deletes it.

It makes no automated decisions about you and no profiles.
