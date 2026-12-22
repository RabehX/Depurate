use super::support::*;
use http::header::{HeaderMap, HeaderName, HeaderValue};

const API: &str = "youtubei.googleapis.com";

fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
    let pair = |&(name, value): &(&'static str, &'static str)| {
        (HeaderName::from_static(name), HeaderValue::from_static(value))
    };
    pairs.iter().map(pair).collect()
}

/// A TLS first message for `host`, split into records of at most `record_len` bytes.
fn client_hello(host: &str, padding: usize, record_len: usize) -> Vec<u8> {
    let sized = |bytes: &[u8]| [&(bytes.len() as u16).to_be_bytes()[..], bytes].concat();
    let extension = |kind: u16, body: &[u8]| [&kind.to_be_bytes()[..], &sized(body)].concat();
    let server_name = sized(&[&[0], &sized(host.as_bytes())[..]].concat());
    // A big key share comes first, as with post-quantum keys.
    let extensions = [extension(0x33, &vec![0x42; padding]), extension(0, &server_name)].concat();
    let version_random_session = [&[3, 3][..], &[0x11; 32], &[32], &[0x22; 32]].concat();
    let body = [&version_random_session[..], &sized(&[0x13, 0x01]), &[1, 0], &sized(&extensions)].concat();
    let hello = [&(0x0100_0000 | body.len() as u32).to_be_bytes()[..], &body].concat();
    hello.chunks(record_len).flat_map(|part| [&[0x16, 3, 1][..], &sized(part)].concat()).collect()
}

#[test]
fn server_name_is_found_in_the_first_message() {
    let name = |data: &[u8]| parse_sni_from_client_hello(data);
    assert_eq!(name(&client_hello(API, 0, 16_000)).as_deref(), Some(API));

    let split = client_hello(API, 10_000, 1400);
    assert_eq!(name(&split).as_deref(), Some(API), "spread over many records");
    for end in 0..split.len() {
        assert_eq!(name(&split[..end]), None, "cut after {end} bytes");
    }
    assert_eq!(name(b"GET / HTTP/1.1\r\nHost: youtubei.googleapis.com\r\n\r\n"), None);
}

#[test]
fn reading_the_first_message_stops_at_its_end() {
    run_async(async {
        let hello = client_hello(API, 3000, 1000);
        // What follows belongs to the TLS library, not to us.
        let (mut app, mut proxy) = tokio::io::duplex(64);
        let sent = hello.clone();
        tokio::spawn(async move {
            tokio::io::AsyncWriteExt::write_all(&mut app, &sent).await.unwrap();
            std::future::pending::<()>().await;
        });
        assert_eq!(read_client_hello(&mut proxy).await.unwrap(), hello);
    });
}

#[test]
fn connections_are_sorted_by_server_name() {
    let mut cfg = Config::default();
    let policy_with = |cfg: &Config| policy(cfg, &Rules::default());
    let active = policy_with(&cfg);
    for (host, action) in [
        ("redirector.googlevideo.com", SniAction::DropOnesie),
        ("googleads.g.doubleclick.net", SniAction::DropAd),
        ("tpc.googlesyndication.com", SniAction::DropAd),
        ("pagead2.googlesyndication.com", SniAction::DropAd),
        (API, SniAction::Filter),
        ("rr4---sn-ajh5q5-5o.googlevideo.com", SniAction::Filter),
        ("i.ytimg.com", SniAction::Passthrough),
    ] {
        assert_eq!(classify_sni(host, Some(&active)), action, "{host}");
        assert_eq!(classify_sni(host, None), SniAction::Passthrough, "{host} while paused");
    }

    cfg.playback.block_ads = false;
    let action = classify_sni("tpc.googlesyndication.com", Some(&policy_with(&cfg)));
    assert_eq!(action, SniAction::Passthrough);

    assert_eq!(classify_sni("s.youtube.com", Some(&active)), SniAction::Passthrough);
    cfg.privacy.ghost_mode = true;
    assert_eq!(classify_sni("s.youtube.com", Some(&policy_with(&cfg))), SniAction::Filter);
}

#[test]
fn requests_ask_for_an_answer_that_can_be_edited() {
    let mut request = headers(&[
        ("accept-encoding", "gzip, deflate, br, dcb, dcz"),
        ("available-dictionary", ":abc123:"),
        ("sec-available-dictionary", ":def456:"),
        ("dictionary-id", "yt-dict-1"),
        ("if-none-match", "W/\"abc123\""),
        ("if-modified-since", "Wed, 21 Oct 2025 07:28:00 GMT"),
        ("content-type", "application/x-protobuf"),
        ("x-goog-visitor-id", "CgtTestVisitor"),
        ("connection", "keep-alive"),
        ("host", API),
    ]);
    ask_for_readable_answer(&mut request);
    clean_request(&mut request);
    let expected = headers(&[
        ("accept-encoding", "gzip"),
        ("content-type", "application/x-protobuf"),
        ("x-goog-visitor-id", "CgtTestVisitor"),
    ]);
    assert_eq!(request, expected);
}

#[test]
fn answers_cannot_bring_the_app_past_the_proxy_or_be_stored() {
    let original = headers(&[
        ("use-as-dictionary", "match=\"/youtubei/v1/*\""),
        ("alt-svc", "h3=\":443\"; ma=2592000"),
        ("etag", "\"etag-1\""),
        ("last-modified", "Wed, 21 Oct 2025 07:28:00 GMT"),
        ("expires", "Thu, 01 Jan 2099 00:00:00 GMT"),
        ("cache-control", "private, max-age=3600"),
        ("pragma", "cache"),
        ("content-encoding", "br"),
    ]);
    let mut answer = original.clone();
    clean_response(&mut answer);
    assert!(!answer.contains_key("use-as-dictionary") && !answer.contains_key("alt-svc"));
    assert_eq!(answer.len(), original.len() - 2, "everything else stays");

    forbid_caching(&mut answer);
    let no_store = "no-store, no-cache, must-revalidate";
    assert_eq!(answer, headers(&[("content-encoding", "br"), ("cache-control", no_store)]));
}

#[test]
fn requests_must_be_for_the_host_of_their_connection() {
    let check = |uri: &'static str, hosts: &[(&'static str, &'static str)]| {
        verify_host_matches_sni(&http::Uri::from_static(uri), &headers(hosts), API)
    };
    assert!(check("/x", &[]));
    assert!(check("/x", &[("host", "youtubei.googleapis.com:443")]));
    assert!(check("https://YouTubei.googleapis.com/x", &[]));
    assert!(!check("/x", &[("host", "evil.example.com")]));
    assert!(!check("/x", &[("host", API), ("host", "evil.example.com")]));
    assert!(!check("/x", &[("host", "youtubei.googleapis.com@evil.example.com")]));
    assert!(!check("https://evil.example.com/x", &[]));
    assert!(!check("https://youtubei.googleapis.com@evil.example.com/x", &[]));

    let steal = |host: &str| {
        let twice = format!("Host: evil.example.com\r\n{LAST}");
        [http_request("evil.example.com", "GET /a", "", b""), http_request(host, "GET /b", &twice, b"")].concat()
    };
    let (replies, _) = through_proxy(Config::default(), steal, no_server);
    assert_eq!(replies.iter().map(Reply::status).collect::<Vec<_>>(), [421, 421]);
}

#[test]
fn proxy_listens_on_the_device_only() {
    run_async(async {
        let (listeners, addrs, _) = crate::proxy::bind_loopback_listeners(0).unwrap();
        assert!(listeners.iter().all(|listener| listener.local_addr().unwrap().ip().is_loopback()));
        assert_eq!(addrs.split('+').count(), listeners.len());
    });
}

#[test]
fn guide_is_edited_and_ad_requests_stay_here() {
    let guide = guide_with_shorts();
    let sent = guide.clone();
    let requests = |host: &str| {
        let caching = "Accept-Encoding: gzip, br, dcb\r\nAvailable-Dictionary: :abc:\r\nIf-None-Match: \"old\"\r\n";
        let last = format!("{caching}{LAST}");
        let ad = http_request(host, "POST /youtubei/v1/player/ad_break", "", b"{}");
        [ad, http_request(host, "POST /youtubei/v1/guide", &last, b"")].concat()
    };
    let (replies, state) = through_proxy(Config::default(), requests, move |request| {
        assert_eq!(request.uri().path(), "/youtubei/v1/guide");
        assert_eq!(request.headers()["accept-encoding"], "gzip");
        assert!(["available-dictionary", "if-none-match"].iter().all(|name| !request.headers().contains_key(*name)));
        let packed = compress_body("gzip", sent.clone()).unwrap();
        let mut answer = Response::new(packed.into());
        *answer.headers_mut() = headers(&[
            ("content-type", "application/x-protobuf"),
            ("content-encoding", "gzip"),
            ("use-as-dictionary", "match=\"/youtubei/v1/*\""),
            ("etag", "\"server-guide-etag\""),
            ("cache-control", "private, max-age=3600"),
        ]);
        answer
    });

    let [ad, edited] = &replies[..] else { panic!("{replies:?}") };
    assert_eq!((ad.status(), ad.body.len()), (200, 0));
    assert!(ad.head.contains("application/x-protobuf"));
    assert_eq!(edited.status(), 200);
    assert!(edited.head.contains("cache-control: no-store, no-cache, must-revalidate"));
    assert!(["use-as-dictionary", "etag", "content-encoding"].iter().all(|name| !edited.head.contains(name)));
    assert!(contains_bytes(&edited.body, b"FEwhat_to_watch") && !contains_bytes(&edited.body, b"FEshorts"));
    assert_eq!(state.stats.ads_blocked.load(Relaxed), 1);
    assert_eq!(state.stats.shorts_filtered.load(Relaxed), 1);
    assert_eq!(state.stats.requests_total.load(Relaxed), 2);
}

#[test]
fn video_passes_and_onesie_is_refused() {
    let video = vec![0x5a; 65_536];
    let sent = video.clone();
    let requests = |host: &str| {
        let onesie = http_request(host, "POST /initplayback?source=youtube&oeis=1", LAST, b"test");
        [http_request(host, "GET /videoplayback?itag=248", "", b""), onesie].concat()
    };
    let (replies, _) = through_proxy(Config::default(), requests, move |request| {
        assert_eq!(request.uri().path(), "/videoplayback");
        Response::builder().header("content-type", "video/webm").body(sent.clone().into()).unwrap()
    });
    let [played, refused] = &replies[..] else { panic!("{} replies", replies.len()) };
    assert!(played.status() == 200 && played.body == video);
    assert!(refused.status() == 403 && refused.body.is_empty());
}

#[test]
fn original_sound_of_a_video_is_requested_from_its_server() {
    let track = |id: &str| nested(&[3], [nested(&[5], "audio/webm"), nested(&[28, 5], id)].concat());
    let address = "https://r1.googlevideo.com/videoplayback?id=o-1&sabr=1";
    let player = nested(&[4], [track("en-US.4"), track("ar.3"), nested(&[15], address)].concat());
    let wishes = nested(&[1], encode_fields(&[Field::varint(46, 1)]));
    let requests = |host: &str| {
        let stream = |id, headers| http_request(host, &format!("POST /videoplayback?id={id}&sabr=1"), headers, &wishes);
        [http_request(host, "POST /youtubei/v1/player", "", b""), stream("o-1", ""), stream("o-2", LAST)].concat()
    };
    let asked = Arc::new(Mutex::new(Vec::new()));
    let asked_server = Arc::clone(&asked);
    let (replies, _) = through_proxy(Config::default(), requests, move |request| {
        if request.uri().path() == "/youtubei/v1/player" {
            let answer = Response::builder().header("content-type", "application/x-protobuf");
            return answer.body(player.clone().into()).unwrap();
        }
        let body = request.body();
        assert_eq!(request.headers()["content-length"].to_str().unwrap(), body.len().to_string());
        let track = text_at(body, &[1, 69]).map(str::to_owned);
        asked_server.lock().unwrap().push((number_at(body, &[1, 46]), track));
        Response::new(Bytes::from_static(b"video"))
    });
    assert!(replies.len() == 3 && replies[1..].iter().all(|reply| reply.body == b"video"));
    assert_eq!(*asked.lock().unwrap(), [(Some(0), Some("en-US.4".into())), (Some(0), None)], "each video has its own");
}

#[test]
fn unwanted_requests_are_answered_here() {
    let mut cfg = Config::default();
    cfg.feed.disable_tv_signin_popup = true;
    cfg.privacy.disable_post_history = true;
    cfg.privacy.ghost_mode = true;
    let requests = |host: &str| {
        let paths = ["/youtubei/v1/mdx/handoff", "/youtubei/v1/backstage/impression", "/api/stats/watchtime?v=1"];
        let request = |path| http_request(host, &format!("POST {path}"), "", b"");
        [&paths.map(request).concat()[..], &http_request(host, "POST /pagead/x", LAST, b"")].concat()
    };
    let (replies, state) = through_proxy(cfg, requests, no_server);
    assert_eq!(replies.iter().map(Reply::status).collect::<Vec<_>>(), [200, 204, 204, 204]);
    assert_eq!(state.stats.requests_mutated.load(Relaxed), 4);
    assert_eq!(state.stats.ads_blocked.load(Relaxed), 1);
}

#[test]
fn edited_request_declares_its_new_size() {
    let client_info = nested(&[1, 1, 17], "20.1.2");
    let body = [client_info, encode_fields(&[Field::bytes(2, b"FEsubscriptions".to_vec())])].concat();
    let mut cfg = Config::default();
    cfg.playback.spoof_app_version = "19.05.36-longer".into();

    let seen = Arc::new(Mutex::new(None));
    let seen_by_server = Arc::clone(&seen);
    let write = |host: &str| http_request(host, "POST /youtubei/v1/browse", LAST, &body);
    let (replies, _) = through_proxy(cfg, write, move |request| {
        let declared: usize = request.headers()["content-length"].to_str().unwrap().parse().unwrap();
        *seen_by_server.lock().unwrap() = Some((declared, request.body().clone()));
        Response::new(Bytes::new())
    });
    assert_eq!(replies[0].status(), 200);
    let (declared, received) = seen.lock().unwrap().take().unwrap();
    assert_eq!(declared, received.len());
    assert!(contains_bytes(&received, b"19.05.36-longer"));
}

/// The worst that a mistake in an edit may do is to leave one message as it was.
#[test]
fn crash_while_editing_passes_the_original_on() {
    let guide = guide_with_shorts();
    let sent = guide.clone();
    let requests = |host: &str| {
        let crash = http_request(host, "POST /youtubei/v1/test/crash", "", b"");
        [crash, http_request(host, "POST /youtubei/v1/guide", LAST, b"")].concat()
    };
    let (replies, _) = through_proxy(Config::default(), requests, move |_| {
        Response::builder().header("content-type", "application/x-protobuf").body(sent.clone().into()).unwrap()
    });
    let [crashed, next] = &replies[..] else { panic!("{replies:?}") };
    assert!(crashed.status() == 200 && crashed.body == guide, "passed on unchanged");
    assert!(next.status() == 200 && next.body.len() < guide.len(), "the connection still works");
}

#[test]
fn unreadable_answer_is_passed_on() {
    let junk = b"\xff\xfe not a message";
    let write = |host: &str| http_request(host, "POST /youtubei/v1/next", LAST, b"");
    let (replies, _) = through_proxy(Config::default(), write, move |_| {
        Response::builder().header("content-type", "application/x-protobuf").body(Bytes::from_static(junk)).unwrap()
    });
    assert!(replies[0].status() == 200 && replies[0].body == junk);
}

#[test]
fn compression_reverses_and_refuses_what_it_cannot_read() {
    for encoding in ["gzip", "deflate"] {
        let packed = compress_body(encoding, b"hello".to_vec()).unwrap();
        assert_ne!(packed, b"hello");
        assert_eq!(decompress_body(encoding, &packed.into()).unwrap(), "hello");
    }
    for encoding in ["", "identity"] {
        assert_eq!(decompress_body(encoding, &"plain".into()).unwrap(), "plain");
    }
    for encoding in ["dcb", "dcz", "zstd", "br"] {
        assert!(decompress_body(encoding, &"unsupported".into()).is_err(), "{encoding}");
    }

    // 40 MB of zeroes fit into less than 1 MB with every version of zlib, but unpacking stops at 32 MB.
    let bomb = Bytes::from(compress_body("gzip", vec![0; 40 << 20]).unwrap());
    assert!(bomb.len() < 1 << 20);
    let error = decompress_body("gzip", &bomb).unwrap_err();
    assert!(error.contains("limit"), "{error}");
    assert!(decompress_body("gzip", &bomb.slice(..bomb.len() / 2)).is_err(), "cut off");
    assert!(decompress_body("deflate", &Bytes::from_static(b"\x78\x9c\xff\xff")).is_err());
}

#[test]
fn only_root_can_send_short_complete_commands() {
    use crate::ipc::{is_ipc_uid_allowed, read_bounded_ipc_line, MAX_REQUEST_BYTES};
    assert!(is_ipc_uid_allowed(0) && !is_ipc_uid_allowed(1000) && !is_ipc_uid_allowed(10291));
    run_async(async {
        let command = "{\"op\":\"status\"}\n";
        assert_eq!(read_bounded_ipc_line(command.as_bytes()).await.unwrap(), command);
        let too_long = vec![b'a'; MAX_REQUEST_BYTES as usize + 1];
        for bad in [&b""[..], &[0xff, 0xfe, b'\n'], &too_long, &too_long[1..]] {
            assert!(read_bounded_ipc_line(bad).await.is_err(), "{} bytes", bad.len());
        }
    });
}
