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
- Only in **Fast Mode** for notifications (the **FCM service add-on**):
  - **Google**: this device's Firebase installation ID and push token, and every notification Grindr sends through Firebase, including sender names and message text. [Policy](https://policies.google.com/privacy)
  - **Grindr**: that push token, so it can send your notifications.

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

Legal basis: our legitimate interest in running these services (GDPR Art. 6(1)(f)).

You can ask us for access to, correction, deletion or restriction of your data, and complain to a data protection authority.

You can object to this processing at any time.
