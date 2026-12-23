# How Depurate works

This page is for people who want to know what happens under the hood, change the code, or build it themselves. To just install and use it, the [README](../README.md) is enough.

- [Following one request](#following-one-request)
- [All features](#all-features)
- [When something goes wrong](#when-something-goes-wrong)
- [What it runs on](#what-it-runs-on)
- [What it can't do](#what-it-cant-do)
- [Finding your way in the code](#finding-your-way-in-the-code)
- [Building from source](#building-from-source)
- [Command line](#command-line)

## Following one request

The YouTube apps ask one address, `youtubei.googleapis.com`, for the feed, search results, the page around a video, and where the ads go. Depurate sits between the app and that address, on your phone, and edits the answers.

```mermaid
flowchart LR
    App["YouTube app"] --> Proxy["Depurate, on the phone"]
    Proxy -->|"youtubei.googleapis.com: read and edited"| YouTube
    Proxy -->|"googlevideo.com: right sound and quality asked for"| YouTube
    Proxy -->|"everything else: passed on unread"| YouTube
```

**Getting the traffic.** The kernel sends the HTTPS connections of the YouTube apps to a small proxy on the phone itself, port 8443. On Android 12 to 14 this uses eBPF. On Android 15 and newer it uses firewall rules, through `nft` or `iptables`. Both match on the user ID of the app, so other apps are never involved. HTTP/3 is refused for the YouTube apps, which makes them fall back to ordinary HTTPS.

**Deciding what to open.** The first message of a TLS connection names the server it wants. If that server isn't on a short fixed list, the bytes are passed on as they are. If it is, the proxy answers with a certificate made on your phone during installation. Only the YouTube apps can see that certificate, because it is mounted into their own view of the file system and nowhere else. The list of public certificate logs is hidden from them the same way, since Android 16 would otherwise refuse a certificate that is in none of them. [SECURITY.md](../SECURITY.md) has the list and the details.

**Editing the answer.** YouTube answers in Protobuf, a binary format, and doesn't publish what the fields mean. Depurate walks through the fields and removes the ones known to be ads, Shorts, and so on. Those patterns are in [`rules.json`](../rules.json), which updates once a day without a new release. If an edit fails for any reason, the app gets the original answer. The worst case is that you see an ad.

The page of a video arrives in several parts, with the player first. Each part goes on to the app as soon as it has been edited, so the video doesn't wait for the comments.

**Asking for the right video.** The video comes from other servers, at `googlevideo.com`, and they decide which quality and which language to send. The app tells them what the phone can play and what you picked in the player. Depurate adds your settings to that request, such as the original voice or a maximum quality. If you pick something else in the player, your pick wins. The video passes through as it is.

**The rest isn't in the traffic.** Skipping sponsors, looping and the sleep timer use Android's media controls, the same ones a headset button uses. App colors use Android's own overlay system.

All of this is one Rust program, `depurate-ctl`. Nothing is injected into the YouTube apps.

## All features

Right after installing, Depurate blocks ads, allows background play, hides Shorts, skips sponsors, shows dislikes, keeps the original voice of dubbed videos, turns off automatic subtitles, and hides Premium banners, end cards, info popups, shopping and mini-games. It also cleans shared links and skips the "Still watching?" prompt. The rest is up to you.

**Video and sound**

- No ads before, during or next to videos, in the feed, or in search. Channels you want to support can be allowed.
- Background play, and an audio-only mode that saves data
- A minimum and maximum quality, and 4K options on phones that don't offer them
- AV1, VP9 or HDR turned off, for phones that struggle with them
- Original voice, natural sound levels, preferred subtitle languages
- Sleep timer, repeat, and repeating just a part of a video
- No "Still watching?" prompt, no content warnings, no panels that open by themselves
- Autoplay off, while playlists and mixes still go on; playlists in reverse order
- Live streams that resume where you left off

**Feed and screens**

- Shorts hidden, or opened as normal videos
- Bottom tabs hidden one by one, and a different start page
- Comments, suggested videos, community posts, mixes, movies, news, members-only videos, live streams and live chat hidden
- The buttons under a video hidden one by one: Remix, Clip, Thanks, Download, Save, Share, Ask AI, Hype, Join
- Videos hidden by keyword, by length, or because you already watched them
- A daily video limit, and a focus mode that can follow a schedule

**YouTube Music**

- Audio only, no automatic mix, a limit on how many mix tracks follow
- Samples, Explore and Upgrade tabs hidden, and a different start page
- Listening history sent to ListenBrainz or Last.fm
- AI-made artists hidden in YouTube Music, using the list of the spotify-ai-blocker project

**Titles, names and privacy**

- DeArrow titles and thumbnails, or the original untranslated titles
- Channel names shown next to, or in place of, handles
- AI channels hidden, using the AiSList list
- Tracking removed from shared links, and links in descriptions that open directly
- Private viewing, which stops the reports YouTube uses for your watch history

**Colors**

- Pure black, the colors of your wallpaper, or your own
- The seek bar color, how dark the player gets behind its buttons, and how messages at the bottom look

## When something goes wrong

**The phone keeps restarting.** Depurate watches for about two minutes after it starts. If the phone goes down twice in a row in that time, if Android restarts its own services twice, or if they stay away for about 30 seconds, Depurate turns itself off. It stays off until you press its Action button or install a new version. `/data/adb/depurate/boot.log` says why, and `restart.log` next to it has the system log from that moment.

**Depurate itself crashes.** It is started again, with a growing pause of up to 30 seconds. To rule it out when YouTube misbehaves, press the Action button. That pauses it, and pressing again resumes it.

**Something else is wrong.** The [README](../README.md#reporting-a-problem) says how to report it. Every release also comes as a debug version, which logs each request and each edit, but not which videos, channels or songs they were about. Its Action button saves a report instead of pausing.

**Temporary root.** With KernelSU's late-load mode, modules start after Android has booted, and a soft reboot restarts Android while the kernel keeps running. Depurate stops itself before that and comes back afterwards. A full reboot removes the root, and Depurate stays off until the phone is rooted again.

## What it runs on

Android 12 or newer, on `arm64-v8a`, `armeabi-v7a` or `x86_64`, with KernelSU, ReSukiSU, SukiSU, APatch, or Magisk 24 and newer. The Action button needs Magisk 28.

So far it has been run on Android 16 only, on one phone and in an emulator. Everything else in that list is written for, but not tried yet. If you try it on something else, please [say how it went](https://github.com/RabehX/Depurate/issues).

Phones differ in small ways that matter here. The numbers of the media control methods change between Android versions and manufacturers, for example, so Depurate reads them from the phone's own framework files.

## What it can't do

- It can't add gestures or buttons to the player, because it never runs inside the app.
- Shorts can be opened as normal videos from the feed, search, channels and links. Once you are swiping inside the Shorts player, YouTube is in charge.
- If the phone can't redirect IPv6, the YouTube apps are kept on IPv4.
- Some kernels don't let a program close another app's connections (`CONFIG_INET_DIAG_DESTROY`). There, a changed setting only applies to new connections, so restart YouTube to see it.
- It needs eBPF, `nft` or `iptables`. A kernel with none of them won't work.
- YouTube changes its messages whenever it likes. When ads come back, a rules update often fixes it, and sometimes a new version is needed.

## Finding your way in the code

| Folder | What is in it |
| --- | --- |
| [`core/`](../core/) | The Rust program: routing, proxy, filters, media controls, colors, command line |
| [`webui/`](../webui/) | The settings screen, in TypeScript |
| [`module/`](../module/) | The shell scripts that install, start, watch and remove it |
| [`rules.json`](../rules.json) | The filter patterns |

Decisions are plain functions from input to output. Files, sockets and the clock stay at the edges, so the tests can check decisions without a phone.

| Path in `core/src/` | What it does |
| --- | --- |
| `daemon/` | Starts the parts, keeps what they share, applies the routing, builds the status |
| `proxy/` | Reads the first TLS message, passes other servers through, handles requests and answers. `watch.rs` edits the page of a video while it is still arriving |
| `mutator/` | Edits YouTube's messages. `mod.rs` picks the editor for each request, `classify.rs` says what makes an item an ad, a Short, and so on |
| `proto.rs` | Reads and edits Protobuf without a schema |
| `ebpf/`, `net.rs`, `sockets.rs` | Send the apps' connections to the proxy |
| `ca.rs`, `x509.rs`, `ns_mount.rs` | Make the certificate and show it to the YouTube apps only |
| `media/` | Controls the player. `dex_abi.rs` finds the method numbers in the phone's framework |
| `config.rs` | Every setting, once, with its type and default |
| `rro.rs` | App colors |

In `webui/src/`, each group of settings has its own file in `components/sheets/`, built from the shared parts in `controls.tsx`. The defaults in `defaults.json` come from `config.rs`. After changing one, run `UPDATE_DEFAULTS=1 cargo test` in `core/`. A test fails if the two differ.

### Changing `rules.json`

Every installed version downloads the same `rules.json`, so it has to keep working for all of them:

- Raise `version` with each change.
- Fields may be added or removed. A version that doesn't know a field ignores it, and one that misses a field uses its built-in value.
- Never change the type of an existing field. Add a new one instead.

### Why there is no eBPF on Android 15 and newer

Since Android 15, the system's network service, `netd`, attaches its own programs to the same hooks and doesn't allow sharing. If another program shares a hook, `netd` aborts the next time it starts, and the phone restarts in a loop. So Depurate uses firewall rules there, and never touches a program it didn't attach itself.

## Building from source

You need stable Rust, the Android NDK, Node.js 22 or newer, `zip`, `unzip` and `xz`.

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android

(cd core && cargo test)                      # tests, no phone needed
./scripts/build-android.sh                   # the program, for all three architectures
(cd webui && npm ci && npm run build)        # the settings screen
./scripts/package.sh                         # dist/depurate-<version>-release.zip
```

While working on it, `--abi arm64-v8a` with both scripts is faster, because it builds one architecture. `--debug` with both scripts gives the debug version.

## Command line

Everything in the settings screen can also be done from a root shell:

```sh
/data/adb/modules/depurate/bin/depurate-ctl status
```

```text
status [--json]                     what is running, and how much was filtered
pause | resume
mode <normal|focus|radio>           radio is the audio-only mode

config get [name]                   all settings, or one
config set <name> <json>            for example: config set playback.block_ads false
config export | import <file|->     export leaves out the ListenBrainz and Last.fm keys
config reset

sleep-timer <minutes>
ab-loop <from_ms> <to_ms> | video | off
daily-reset                         start the daily video count again
theme apply | clear

rules get | update [url]
aislist update | status             the list of AI channels
ai-artists update | status          the list of AI artists

report                              status and settings, without keys and personal lists
dns-check                           is a DNS blocker breaking your watch history?
ebpf-check                          does this kernel support eBPF routing?
media-probe                         can the player be controlled?
stealth verify [--json]             is the certificate hidden from other apps?
net-cleanup                         removes routing that a crash left behind
init-ca, attach-ca <pid>            used by the module itself
```
