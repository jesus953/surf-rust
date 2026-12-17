// surf-ai: transcripción pedida DESDE la página de YouTube (con la sesión del usuario), para los vídeos en los que
// YouTube exige «confirma que no eres un bot» a los clientes de fuera (lo que hacía el parche 32 con una pestaña).
// Asíncrono: el resultado llega con window.chrome.webview.postMessage(
//   {surf: "yt-transcript", request: __SURF_REQUEST__, ok: true, video_id, language_code, kind, xml}
//   | {surf: "yt-transcript", request: __SURF_REQUEST__, ok: false, error}).
// El host sustituye __SURF_REQUEST__ y __SURF_LANGS__ (src/extract.rs).
(function () {
  var REQUEST = /*__SURF_REQUEST__*/ 0;
  var LANGS = /*__SURF_LANGS__*/ ["es"];
  function post(msg) {
    msg.surf = "yt-transcript";
    msg.request = REQUEST;
    try { window.chrome.webview.postMessage(msg); } catch (e) {}
  }
  try {
    var pr = null;
    var player = document.getElementById("movie_player");
    if (player && typeof player.getPlayerResponse === "function") pr = player.getPlayerResponse();
    if (!pr && window.ytInitialPlayerResponse) pr = window.ytInitialPlayerResponse;
    var tracks = (pr && pr.captions && pr.captions.playerCaptionsTracklistRenderer &&
      pr.captions.playerCaptionsTracklistRenderer.captionTracks) || [];
    if (!tracks.length) { post({ ok: false, error: "sin subtítulos" }); return true; }
    var manual = tracks.filter(function (t) { return t.kind !== "asr"; });
    var pick = null;
    for (var i = 0; i < LANGS.length && !pick; i++) {
      pick = manual.find(function (t) { return (t.languageCode || "").indexOf(LANGS[i]) === 0; }) || null;
    }
    pick = pick || manual[0] || tracks.find(function (t) { return t.kind === "asr"; }) || tracks[0];
    var url = pick.baseUrl.replace(/&fmt=[^&]*/g, "") + "&fmt=srv1";
    fetch(url, { credentials: "include" }).then(function (r) { return r.text(); }).then(function (xml) {
      if (xml.indexOf("<text") < 0) {
        // PO token: se intenta con la URL que haya usado el propio reproductor.
        var seen = performance.getEntriesByType("resource").map(function (e) { return e.name; })
          .filter(function (n) { return n.indexOf("/api/timedtext") >= 0 && n.indexOf("pot=") >= 0; });
        if (!seen.length) { post({ ok: false, error: "YouTube no devolvió la transcripción" }); return; }
        return fetch(seen[seen.length - 1].replace(/&fmt=[^&]*/g, "") + "&fmt=srv1", { credentials: "include" })
          .then(function (r) { return r.text(); })
          .then(function (x2) {
            if (x2.indexOf("<text") < 0) post({ ok: false, error: "YouTube no devolvió la transcripción" });
            else post({ ok: true, video_id: pr.videoDetails.videoId, language_code: pick.languageCode, kind: pick.kind || null, xml: x2 });
          });
      } else {
        post({ ok: true, video_id: pr.videoDetails.videoId, language_code: pick.languageCode, kind: pick.kind || null, xml: xml });
      }
    }).catch(function (e) { post({ ok: false, error: String(e && e.message || e) }); });
  } catch (e) {
    post({ ok: false, error: String(e && e.message || e) });
  }
  return true;
})()
