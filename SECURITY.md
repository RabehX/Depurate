# Security

Depurate runs as root and reads a part of YouTube's encrypted traffic. You should know what that means before you install it. This page says what it can read, what leaves your phone, and how to check that a download is genuine.

## What it can read

Only connections of the YouTube and YouTube Music apps, and of any app you add yourself under `targets.extra_packages`. Of those, only the ones to these addresses:

| Address | Why | When |
| --- | --- | --- |
| `youtubei.googleapis.com` | The feed, search and video pages, where the ads are | Always |
| `*.googlevideo.com` | Asks for the sound and picture quality you chose, and refuses a kind of request that would bypass the filters. The video itself isn't changed or stored | While a filter is on |
| `www.youtube.com`, `s.youtube.com` | Stops the reports about what you watch | Only with Private viewing on |

Everything else is passed on without being decrypted.

The list is part of the program. `rules.json` is downloaded from this repository every day, but it can't add an address to the list, even if someone took over the repository. `Rules::sanitize()` in [`core/src/rules.rs`](core/src/rules.rs) enforces that each time the rules are loaded.

Requests to `youtubei.googleapis.com` carry your YouTube login, as they always do. Depurate passes it on to Google and doesn't store or log it.

## What leaves your phone

Depurate has no server and collects nothing. Some features ask other services directly from your phone. Like any website, they also see your IP address.

| Service | What it gets | At first |
| --- | --- | --- |
| [SponsorBlock](https://sponsor.ajay.app) | The ID of the video you open | On |
| [Return YouTube Dislike](https://returnyoutubedislike.com) | The ID of the video you open | On |
| GitHub | A download of `rules.json` once a day | On |
| DeArrow | The IDs of videos you open or see in the feed | Off |
| ListenBrainz, Last.fm | The songs you play, with the key you entered | Off |
| AiSList, spotify-ai-blocker | A download of their list from GitHub | Off |

Original titles and channel names are looked up at YouTube itself, without your account.

## The certificate

To read a connection, Depurate has to present a certificate that the YouTube app accepts. It makes one on your phone during installation, from the kernel's random numbers. No key is shipped in this repository or in the ZIP, and no two phones share one.

- It covers `youtubei.googleapis.com`, `*.googlevideo.com`, `youtube.com`, `www.youtube.com`, `s.youtube.com` and `music.youtube.com`. It can't be used to create further authorities.
- It is never added to the system's certificates. It is mounted inside the running YouTube apps only, so your browser, your bank and every other app don't know it and wouldn't accept it.
- Android 16 and newer can check that a certificate is in a public log, and YouTube asks for that check. A certificate made on your phone is in no log. Depurate therefore hides Android's list of logs from the YouTube apps, and Android skips the check for them, as it does on phones without the list. Their other connections skip it too, but still need a certificate that Android trusts. Every other app keeps the check.
- The keys are in `/data/adb/depurate/ca`, readable by root only, and never leave the phone. Uninstalling deletes them.

## The proxy and its controls

- The proxy listens on `127.0.0.1` and `::1`, port 8443. It can't be reached from Wi-Fi or mobile data.
- A request must be for the server its connection was opened to. Anything else gets `421 Misdirected Request`.
- Outgoing connections to private, local or carrier-internal addresses are refused. The check runs on the resolved address, so a DNS answer can't get around it.
- At most 256 connections are open at once.
- Only root can control Depurate. The socket has mode `0600`, and the user ID of every caller is checked as well.
- A saved report leaves out account keys, email and network addresses, your keyword and channel lists, and the videos you watch. It does say which phone, Android build and settings you have. It is a text file, and it stays on your phone until you attach it somewhere, so look through it first.

## Checking a download

GitHub builds every release from the tagged source, in [`release.yml`](.github/workflows/release.yml), and signs a statement about where the file came from. You can check it with the [GitHub CLI](https://cli.github.com):

```sh
gh attestation verify depurate-v0.0.2-release.zip --repo RabehX/Depurate
```

`SHA256SUMS.txt` next to the ZIP has its checksum.

## Reporting a problem

Please don't open a public issue for a security problem. [Report it privately](https://github.com/RabehX/Depurate/security/advisories/new) instead, with the Depurate version, your Android version, and the steps to reproduce it.
