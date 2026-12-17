/* Idioma antes de pintar (evita el parpadeo): elección guardada > idioma del navegador > español. */
(function () {
  var l = null;
  try { l = localStorage.getItem("surf-web-lang"); } catch (e) {}
  if (l !== "es" && l !== "en") {
    var langs = navigator.languages || [navigator.language || "es"];
    l = String(langs[0] || "es").toLowerCase().indexOf("es") === 0 ? "es" : "en";
  }
  document.documentElement.setAttribute("data-lang", l);
  document.documentElement.setAttribute("lang", l);
  document.documentElement.classList.add("js");
})();
