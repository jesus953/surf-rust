//! Transcripciones de YouTube contra un servidor falso local (nada sale a internet).

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{MockServer, Reply};
use surf_ai::extract::youtube::{fetch_transcript, YoutubeOptions};
use surf_ai::{AiErrorKind, CancelToken};

#[test]
fn ios_fails_android_works_and_srv1_is_parsed() {
    let port = Arc::new(Mutex::new(0u16));
    let p2 = port.clone();
    let server = MockServer::start(move |req, _| {
        if req.method == "POST" && req.path.starts_with("/youtubei/v1/player") {
            let body = req.json();
            if body["context"]["client"]["clientName"] == "IOS" {
                return Reply::json(200, r#"{"playabilityStatus":{"status":"LOGIN_REQUIRED"}}"#);
            }
            let base = format!("http://127.0.0.1:{}/api/timedtext?v=abcdefghijk&lang=es&fmt=json3", *p2.lock().expect("lock"));
            let player = serde_json::json!({
                "playabilityStatus": {"status": "OK"},
                "captions": {"playerCaptionsTracklistRenderer": {"captionTracks": [
                    {"baseUrl": "http://127.0.0.1:1/asr", "languageCode": "es", "kind": "asr", "name": {"simpleText": "Español (automático)"}},
                    {"baseUrl": base, "languageCode": "es", "name": {"runs": [{"text": "Español"}]}}
                ]}}
            });
            return Reply::json(200, &player.to_string());
        }
        if req.method == "GET" && req.path.starts_with("/api/timedtext") {
            assert!(req.path.ends_with("&fmt=srv1") && !req.path.contains("json3"), "{}", req.path);
            return Reply::json(200, r#"<?xml version="1.0" encoding="utf-8" ?><transcript><text start="0" dur="1.5">Hola a todos</text><text start="1.5" dur="2">esto es &amp;#39;Surf&amp;#39;</text></transcript>"#);
        }
        Reply::json(404, "{}")
    });
    *port.lock().expect("lock") = server.port;
    let opts = YoutubeOptions { base_url: server.url(), timeout: Duration::from_secs(5), ..YoutubeOptions::default() };
    let t = fetch_transcript("abcdefghijk", &opts, &CancelToken::new()).expect("transcripción");
    assert_eq!(t.language_code, "es");
    assert!(!t.auto_generated);
    assert_eq!(t.to_text(), "Hola a todos esto es 'Surf'");
    let rec = server.recorded();
    assert_eq!(rec.len(), 3);
    assert_eq!(rec[1].json()["context"]["client"]["clientName"], "ANDROID");
    assert_eq!(rec[1].json()["videoId"], "abcdefghijk");
    assert_eq!(rec[1].json()["context"]["client"]["hl"], "es");
}

#[test]
fn no_captions_is_a_clear_error() {
    let server = MockServer::start(|_, _| Reply::json(200, r#"{"playabilityStatus":{"status":"UNPLAYABLE"}}"#));
    let opts = YoutubeOptions { base_url: server.url(), timeout: Duration::from_secs(5), ..YoutubeOptions::default() };
    let e = fetch_transcript("abcdefghijk", &opts, &CancelToken::new()).expect_err("sin subtítulos");
    assert_eq!(e.kind, AiErrorKind::BadRequest);
    assert!(e.detail.contains("UNPLAYABLE"), "{}", e.detail);
}
