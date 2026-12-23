# Changelog

## v0.0.2

YouTube didn't load at all on some phones with Android 16. This version fixes that.

YouTube asks Android 16 to refuse certificates that are not in a public log. Phones with a recent list of those logs refused the one Depurate makes on your phone, so the app could not connect. Depurate now hides that list from the YouTube apps. Other apps still see it. [SECURITY.md](https://github.com/RabehX/Depurate/blob/main/SECURITY.md#the-certificate) explains what this changes.

Reports now also say whether your phone has such a list.

Install the ZIP over the old version and reboot, or use Soft restart if your root is temporary. Your settings stay.

Thanks to @w3struk for the report.

> Use `depurate-v0.0.2-release.zip` for daily use. Use `depurate-v0.0.2-debug.zip` only to collect logs for a bug report.

## v0.0.1

This is the first release of Depurate.

It is a root module for the official YouTube and YouTube Music apps. You keep the apps from the Play Store. Depurate does not patch or replace them. It filters their traffic on your phone, so the ads are gone before the app can show them.

It also keeps videos playing with the screen off, skips sponsored segments, brings back dislike counts, and hides Shorts, comments and a lot of other things you may not want. There is a pure black theme too. You choose what to turn on, in English or Arabic.

### Installing

You need root and Android 12 or newer. Install the ZIP from KernelSU, APatch or Magisk, then reboot. If your root is temporary, use Soft restart instead, because a full reboot removes it. On Magisk you also need MMRL or WebUI-X to open the settings.

### If something breaks

This is the first version, and so far it has only been tried on Android 16. If your phone keeps restarting, Depurate turns itself off.

To tell me about a problem, open Settings in Depurate and tap **Report a problem**.

Thanks to the people behind [Morphe](https://github.com/MorpheApp/morphe-patches), [SponsorBlock](https://sponsor.ajay.app), [Return YouTube Dislike](https://returnyoutubedislike.com) and [DeArrow](https://dearrow.ajay.app). Depurate builds on their work.

> Use `depurate-v0.0.1-release.zip` for daily use. Use `depurate-v0.0.1-debug.zip` only to collect logs for a bug report.
