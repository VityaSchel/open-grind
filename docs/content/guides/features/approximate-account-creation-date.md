# Approximate Grindr account creation date

Open Grind shows roughly when a profile was created. Scroll to the bottom of any profile, your own included, to see "Profile created around" and a date.

## How it works

Grindr doesn't say when an account was created. But each new account gets the next profile ID, so a bigger ID means a newer account.

We know when some accounts were created. If a profile's ID is halfway between two of them, its date is halfway between their dates. Profiles newer than the newest known account continue at the same pace, but never later than today.

Open Grind works this out on your device from the profile ID alone. It sends no extra requests.

## How accurate it is

The date is a guess. It's closer when known accounts have IDs near the profile's ID. There are no known accounts between September 2010 and May 2016, so dates in those years can be off by years.

## Where the dates come from

The known dates come from the [GrindrPlus](https://github.com/R0rt1z2/GrindrPlus) crowdsourced list and from accounts we checked ourselves. The full list and the discussion are in [issue #244](https://git.opengrind.org/open-grind/open-grind/issues/244).

## Help make it better

If you know exactly when your account was created, post your profile ID rounded to 1000 and the date in [issue #244](https://git.opengrind.org/open-grind/open-grind/issues/244). To get your ID, open your own profile and tap **⋯ → Copy profile ID**.
