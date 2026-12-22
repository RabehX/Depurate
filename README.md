<div align="center">

<img src="webui/public/logo.svg" width="112" height="112" alt="Depurate logo" />

# Depurate

**No ads, background play, and a cleaner feed in the official YouTube and YouTube Music apps.**

For rooted phones on Android 12 or newer.

[![Release](https://img.shields.io/github/v/release/RabehX/Depurate?label=Release&logo=github&color=0f6266)](https://github.com/RabehX/Depurate/releases/latest)
[![Stars](https://img.shields.io/github/stars/RabehX/Depurate?style=flat&label=Stars&logo=github&color=0f6266)](https://github.com/RabehX/Depurate/stargazers)
[![Android 12+](https://img.shields.io/badge/Android-12%2B-0f6266?logo=android&logoColor=white)](#what-you-need)
[![License: GPL-3.0](https://img.shields.io/badge/License-GPL--3.0-0f6266?logo=gnu)](LICENSE)
[![Telegram](https://img.shields.io/badge/Telegram-%40RabehX-0f6266?logo=telegram&logoColor=white)](https://t.me/RabehX)

[Download](https://github.com/RabehX/Depurate/releases/latest) · [Technical details](docs/TECHNICAL.md) · [Security](SECURITY.md) · [Changelog](CHANGELOG.md)

</div>

## What is it?

Depurate is a module you install on a rooted Android phone. It adds features to the normal YouTube and YouTube Music apps from the Play Store. You don't need a modified app, and the apps keep updating as usual.

## What can it do?

- Block ads in videos, the feed, and search
- Keep playing with the screen off or while you use other apps
- Hide Shorts, comments, community posts, and other things you don't want to see
- Skip sponsored parts of videos and bring back dislike counts
- Change the app's colors, including a pure black theme
- Set a daily video limit or a sleep timer

You choose what to turn on from a settings screen in English or Arabic. The [full feature list](docs/TECHNICAL.md#all-features) has the rest.

## What you need

- Android 12 or newer
- A rooted phone with KernelSU, ReSukiSU, SukiSU, APatch, or Magisk 24+
- YouTube or YouTube Music from the Play Store

## Install

1. Download the ZIP with `release` in its name from [Releases](https://github.com/RabehX/Depurate/releases/latest). The `debug` one is for [reporting problems](#reporting-a-problem).
2. Open your root manager app and install the ZIP as a module.
3. Reboot your phone. With temporary root, such as DFRoot, use **Soft restart** in your root manager instead, because a full reboot removes the root.

## Open the settings

- **KernelSU or APatch:** open the Modules list, find Depurate, and tap WebUI.
- **Magisk:** install [MMRL](https://github.com/MMRLApp/MMRL) or WebUI-X, then open Depurate from there.

## Uninstall

Remove Depurate from your root manager and reboot. With temporary root, use **Soft restart** instead.

## Reporting a problem

1. In Depurate, open **Settings** and tap **Report a problem**.
2. Tap **Save**. This puts a report in your Download folder. It leaves out your accounts and the videos you watch.
3. Tap **Open GitHub**, say what went wrong, and attach the report.

If Depurate crashes or the phone restarts, install the `debug` ZIP first, over the `release` one. It is the same module with a more detailed log, and your settings stay. Make the problem happen again, then save the report. Afterwards, install the `release` ZIP again.

For security problems, follow [SECURITY.md](SECURITY.md) instead.

## Questions

**Does it affect my other apps?**
No. It only handles traffic from YouTube and YouTube Music.

**How does it block ads without changing the app?**
It runs a small filter on your phone. YouTube's traffic passes through it, and the filter removes ads before the app shows them. To do this, it decrypts a short, fixed list of YouTube addresses on your phone. [SECURITY.md](SECURITY.md) explains exactly what it can and cannot read.

**Does it send anything about me?**
Depurate has no server and collects nothing. Two features ask an outside service about the video you open: skipping sponsors (SponsorBlock) and dislike counts (Return YouTube Dislike). Both are on at first, and you can turn them off in the settings.

**Do I need to reinstall it when YouTube updates?**
No. If ads come back after an update, open Settings and tap **Update filter rules**.

**Where do I hear about new versions?**
On my Telegram channel, [@RabehX](https://t.me/RabehX), or choose Watch, Custom, Releases at the top of this page.

## For developers

The core is written in Rust and the settings screen in TypeScript. [Technical details](docs/TECHNICAL.md) explains how it works, [how to build it](docs/TECHNICAL.md#building-from-source), and the command line.

## License

[GPL-3.0-or-later](LICENSE). Third-party credits are in [NOTICE](NOTICE).

Depurate is an independent project and is not affiliated with Google or YouTube.
