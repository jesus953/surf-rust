// surf-ai: pistas de subtítulos del vídeo abierto (síncrono, para ExecuteScript en una pestaña de YouTube).
// Devuelve {video_id, tracks:[{base_url, language_code, kind, name}]} o null si no es un vídeo.
(function () {
  try {
    var pr = null;
    var player = document.getElementById("movie_player");
    if (player && typeof player.getPlayerResponse === "function") pr = player.getPlayerResponse();
    if (!pr && window.ytInitialPlayerResponse) pr = window.ytInitialPlayerResponse;
    if (!pr || !pr.videoDetails) return null;
    var list = (pr.captions && pr.captions.playerCaptionsTracklistRenderer &&
      pr.captions.playerCaptionsTracklistRenderer.captionTracks) || [];
    return {
      video_id: pr.videoDetails.videoId,
      tracks: list.map(function (t) {
        var name = t.name && (t.name.simpleText || (t.name.runs && t.name.runs.map(function (r) { return r.text; }).join("")));
        return { base_url: t.baseUrl, language_code: t.languageCode || "", kind: t.kind || null, name: name || null };
      })
    };
  } catch (e) {
    return null;
  }
})()
