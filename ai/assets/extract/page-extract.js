// surf-ai: extracción de texto y metadatos de la página para el chat (WebView2 ExecuteScript).
// Imita a Surf 0.5.18 (preload webview.js): metadatos de <meta> como `LE.extractMetadataFromDocument`,
// artículo con Mozilla Readability (`QA`, tipo ARTICLE) si la página parece legible y, si no, enlace
// (`ZA`, tipo LINK) con `document.body.innerText`. Síncrono: ExecuteScript no espera promesas.
// El host rellena las marcas de opciones y de Readability (src/extract.rs). Devuelve un objeto (JSON).
(function () {
  var module = undefined, exports = undefined; // que Readability no toque un `module` de la página
  /*__SURF_READABILITY__*/
  var OPTS = /*__SURF_OPTS__*/ { includeHtml: false, maxChars: 400000 };

  function abs(u) {
    if (!u) return null;
    try { return new URL(u, location.href).href; } catch (e) { return null; }
  }
  function str(s) {
    if (s === undefined || s === null) return null;
    s = String(s).trim();
    return s.length ? s : null;
  }
  // Texto plano legible: espacios colapsados por línea y como mucho una línea en blanco seguida.
  function plain(s) {
    if (!s) return "";
    return String(s)
      .replace(/\r\n?/g, "\n")
      .split("\n")
      .map(function (l) { return l.replace(/[ \t ]+/g, " ").trim(); })
      .join("\n")
      .replace(/\n{3,}/g, "\n\n")
      .trim();
  }
  function date(s) {
    if (!s) return null;
    var d = new Date(s);
    return isNaN(d.getTime()) ? null : d.toISOString();
  }

  var metas = Array.prototype.slice.call(document.querySelectorAll("meta")).map(function (m) {
    return { name: m.getAttribute("name"), property: m.getAttribute("property"), content: m.getAttribute("content") };
  }).filter(function (m) { return m.name || m.property; });
  function meta(name, property) {
    for (var i = 0; i < metas.length; i++) {
      if (metas[i].name === name || metas[i].property === property) return metas[i].content;
    }
    return undefined;
  }
  var iconEl = document.querySelector('link[rel="icon"]') || document.querySelector('link[rel="shortcut icon"]') ||
    document.querySelector('link[rel="apple-touch-icon"]');
  var image = meta("image", "og:image");
  var metadata = {
    title: str(meta("title", "og:title") || document.title),
    description: str(meta("description", "og:description")),
    image: abs(image),
    icon: iconEl ? abs(iconEl.getAttribute("href")) : null,
    language: str(document.documentElement && document.documentElement.getAttribute("lang")),
    author: str(meta("author", "article:author")),
    date_published: date(meta("date", "article:published_time")),
    date_modified: date(meta("date", "article:modified_time")),
    provider: str(meta("provider", "og:site_name")) || location.hostname,
    type: str(meta("type", "og:type")),
    keywords: Array.prototype.slice.call(document.querySelectorAll('meta[property="article:tag"]'))
      .map(function (m) { return m.getAttribute("content"); }).filter(Boolean)
  };

  var readerable = false;
  try { readerable = typeof isProbablyReaderable === "function" && isProbablyReaderable(document); } catch (e) {}
  var article = null;
  if (readerable) {
    try { article = new Readability(document.cloneNode(true)).parse(); } catch (e) { article = null; }
  }
  var bodyText = "";
  try { bodyText = document.body ? document.body.innerText : ""; } catch (e) {}

  var kind = article ? "article" : "link";
  var text = plain(article && article.textContent ? article.textContent : bodyText);
  var truncated = false;
  if (OPTS.maxChars && text.length > OPTS.maxChars) { text = text.slice(0, OPTS.maxChars); truncated = true; }
  var html = null;
  if (OPTS.includeHtml) html = article && article.content ? article.content : (document.body ? document.body.innerHTML : null);

  var data = {
    title: str(article && article.title) || metadata.title,
    url: location.href,
    date_published: (article && date(article.publishedTime)) || metadata.date_published,
    date_updated: metadata.date_modified,
    site_name: str(article && article.siteName) || metadata.provider,
    site_icon: metadata.icon,
    author: str(article && article.byline) || metadata.author,
    author_image: null,
    author_url: null,
    excerpt: str(article && article.excerpt) || metadata.description,
    content_plain: text,
    content_html: html,
    word_count: article ? article.length : null,
    lang: str(article && article.lang) || metadata.language,
    direction: article ? (article.dir || null) : null,
    images: metadata.image ? [metadata.image] : [],
    category_name: null,
    category_url: null,
    stats: { views: null, comments: null }
  };

  // YouTube: datos del vídeo del propio reproductor (la transcripción se pide aparte).
  var youtube = null;
  try {
    if (/(^|\.)youtube\.com$/.test(location.hostname)) {
      var pr = null;
      var player = document.getElementById("movie_player");
      if (player && typeof player.getPlayerResponse === "function") pr = player.getPlayerResponse();
      if (!pr && window.ytInitialPlayerResponse) pr = window.ytInitialPlayerResponse;
      var vd = pr && pr.videoDetails;
      if (vd && vd.videoId) {
        kind = "youtube";
        youtube = {
          video_id: vd.videoId,
          title: vd.title || null,
          channel: vd.author || null,
          length_seconds: vd.lengthSeconds ? Number(vd.lengthSeconds) : null,
          description: vd.shortDescription || null
        };
        data.title = vd.title || data.title;
        data.author = vd.author || data.author;
      }
    }
  } catch (e) {}

  var selection = "";
  try { selection = String(window.getSelection ? window.getSelection() : ""); } catch (e) {}

  return {
    version: 1,
    kind: kind,
    url: location.href,
    title: document.title || "",
    lang: metadata.language,
    selection: selection,
    readerable: !!readerable,
    truncated: truncated,
    data: data,
    metadata: metadata,
    youtube: youtube
  };
})()
