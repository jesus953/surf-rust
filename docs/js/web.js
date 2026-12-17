/* Surf · comunidad — comportamiento de la página. Sin dependencias ni llamadas a terceros. */
(function () {
  "use strict";
  var root = document.documentElement;

  var TEXTOS = {
    es: {
      titulo: "Surf Rust y Surf Alpha · versiones de la comunidad",
      desc: "Dos versiones no oficiales y gratuitas del navegador Surf alpha para Windows: Surf Rust, una reescritura nativa y ligera, y la alpha 0.5.18 original con parches de la comunidad.",
      copiado: "¡Copiado!",
      copiar: "Copiar",
      pausar: "Pausar el vídeo",
      seguir: "Reproducir el vídeo"
    },
    en: {
      titulo: "Surf Rust and Surf Alpha · community versions",
      desc: "Two free, unofficial versions of the Surf alpha browser for Windows: Surf Rust, a light native rewrite, and the original 0.5.18 alpha with community patches.",
      copiado: "Copied!",
      copiar: "Copy",
      pausar: "Pause the video",
      seguir: "Play the video"
    }
  };

  var menosMovimiento = window.matchMedia ? window.matchMedia("(prefers-reduced-motion: reduce)") : { matches: false };

  function idioma() { return root.getAttribute("data-lang") === "en" ? "en" : "es"; }

  /* ───── Idioma ───── */
  function aplicaIdioma(l, guardar) {
    root.setAttribute("data-lang", l);
    root.setAttribute("lang", l);
    if (guardar) { try { localStorage.setItem("surf-web-lang", l); } catch (e) {} }
    document.title = TEXTOS[l].titulo;
    var m = document.querySelector('meta[name="description"]');
    if (m) m.setAttribute("content", TEXTOS[l].desc);
    document.querySelectorAll("[data-aria-" + l + "]").forEach(function (el) {
      el.setAttribute("aria-label", el.getAttribute("data-aria-" + l));
    });
    galeriaIdioma(l);
    videosIdioma(l);
    document.querySelectorAll(".video .pausa").forEach(rotulaPausa);
  }

  var boton = document.getElementById("cambia-idioma");
  if (boton) boton.addEventListener("click", function () { aplicaIdioma(idioma() === "es" ? "en" : "es", true); });

  /* ───── Galería de capturas ───── */
  var grande = document.getElementById("captura-grande");
  var pie = document.getElementById("pie-captura");
  var minis = Array.prototype.slice.call(document.querySelectorAll("#miniaturas button"));
  var actual = minis[0];

  function muestra(btn, l) {
    if (!btn || !grande) return;
    l = l || idioma();
    actual = btn;
    minis.forEach(function (b) { b.setAttribute("aria-pressed", b === btn ? "true" : "false"); });
    var nombre = btn.getAttribute("data-captura");
    grande.src = "img/capturas/" + nombre + "-" + l + ".webp";
    grande.alt = btn.getAttribute("data-alt-" + l) || "";
    var t = btn.querySelector('template[data-lang="' + l + '"]');
    if (pie) {
      pie.textContent = "";
      if (t) pie.appendChild(t.content.cloneNode(true));
    }
  }
  function galeriaIdioma(l) {
    document.querySelectorAll("#miniaturas img[data-mini]").forEach(function (img) {
      img.src = "img/capturas/" + img.getAttribute("data-mini") + "-" + l + "-mini.webp";
    });
    muestra(actual, l);
  }
  minis.forEach(function (b) { b.addEventListener("click", function () { muestra(b); }); });

  /* Visor ampliado */
  var visor = document.getElementById("visor");
  var visorImg = document.getElementById("visor-img");
  var ampliar = document.getElementById("ampliar");
  if (ampliar && visor && typeof visor.showModal === "function") {
    ampliar.addEventListener("click", function () {
      visorImg.src = grande.src;
      visorImg.alt = grande.alt;
      visor.showModal();
    });
    document.getElementById("visor-cerrar").addEventListener("click", function () { visor.close(); });
    visor.addEventListener("click", function (e) { if (e.target === visor) visor.close(); });
    visor.addEventListener("close", function () { ampliar.focus(); });
  } else if (ampliar) {
    ampliar.addEventListener("click", function () { window.open(grande.src, "_blank", "noopener"); });
  }

  /* ───── Vídeos: en bucle y sin sonido; con «menos movimiento» se quedan en el póster ───── */
  var videos = Array.prototype.slice.call(document.querySelectorAll("video[data-video]"));

  function videosIdioma(l) {
    videos.forEach(function (v) {
      var n = v.getAttribute("data-video");
      var fuentes = v.querySelectorAll("source");
      var nuevo = "video/" + n + "-" + l + ".webm";
      if (fuentes[0] && fuentes[0].getAttribute("src") === nuevo) return;
      var sonaba = !v.paused;
      v.poster = "video/" + n + "-" + l + ".webp";
      fuentes[0].setAttribute("src", nuevo);
      fuentes[1].setAttribute("src", "video/" + n + "-" + l + ".mp4");
      v.load();
      if (sonaba) intentaReproducir(v);
    });
  }
  function intentaReproducir(v) {
    var p = v.play();
    if (p && typeof p.catch === "function") p.catch(function () {});
  }
  function rotulaPausa(b) {
    var v = b.parentNode.querySelector("video");
    var t = TEXTOS[idioma()];
    var parado = v.paused || v.dataset.pausadoAMano === "1";
    b.setAttribute("aria-label", parado ? t.seguir : t.pausar);
    b.innerHTML = '<svg aria-hidden="true"><use href="#' + (parado ? "i-play" : "i-pausa") + '"/></svg>';
  }

  var visibles = new WeakMap();
  var vigia = "IntersectionObserver" in window ? new IntersectionObserver(function (entradas) {
    entradas.forEach(function (e) {
      var v = e.target;
      visibles.set(v, e.isIntersecting);
      if (menosMovimiento.matches || v.dataset.pausadoAMano === "1") return;
      if (e.isIntersecting) intentaReproducir(v); else v.pause();
    });
  }, { threshold: 0.35 }) : null;

  function preparaVideos() {
    videos.forEach(function (v) {
      v.muted = true;
      if (menosMovimiento.matches) {
        v.pause();
        v.removeAttribute("autoplay");
        v.setAttribute("controls", "");
        var bp = v.parentNode.querySelector(".pausa");
        if (bp) bp.remove();
        return;
      }
      v.removeAttribute("controls");
      if (!v.parentNode.querySelector(".pausa")) {
        var b = document.createElement("button");
        b.type = "button";
        b.className = "pausa";
        b.addEventListener("click", function () {
          if (v.paused) { v.dataset.pausadoAMano = "0"; intentaReproducir(v); }
          else { v.dataset.pausadoAMano = "1"; v.pause(); }
        });
        v.addEventListener("play", function () { rotulaPausa(b); });
        v.addEventListener("pause", function () { rotulaPausa(b); });
        v.parentNode.appendChild(b);
        rotulaPausa(b);
      }
      if (vigia) vigia.observe(v); else intentaReproducir(v);
      if (visibles.get(v)) intentaReproducir(v);
    });
  }
  if (menosMovimiento.addEventListener) menosMovimiento.addEventListener("change", preparaVideos);

  /* ───── Copiar ───── */
  document.querySelectorAll("[data-copia]").forEach(function (b) {
    b.addEventListener("click", function () {
      var texto = document.getElementById(b.getAttribute("data-copia")).textContent;
      var listo = function () {
        var t = TEXTOS[idioma()];
        b.setAttribute("aria-live", "polite");
        var antes = b.innerHTML;
        b.textContent = t.copiado;
        setTimeout(function () { b.innerHTML = antes; }, 1600);
      };
      if (navigator.clipboard && window.isSecureContext) {
        navigator.clipboard.writeText(texto).then(listo, function () {});
      } else {
        var area = document.createElement("textarea");
        area.value = texto;
        area.setAttribute("readonly", "");
        area.style.position = "fixed";
        area.style.opacity = "0";
        document.body.appendChild(area);
        area.select();
        try { document.execCommand("copy"); listo(); } catch (e) {}
        area.remove();
      }
    });
  });

  /* ───── Aparición al desplazarse ───── */
  var aparecen = document.querySelectorAll(".aparece");
  if (!("IntersectionObserver" in window) || menosMovimiento.matches) {
    aparecen.forEach(function (el) { el.classList.add("visto"); });
  } else {
    var ob = new IntersectionObserver(function (entradas) {
      entradas.forEach(function (e) {
        if (e.isIntersecting) { e.target.classList.add("visto"); ob.unobserve(e.target); }
      });
    }, { rootMargin: "0px 0px -8% 0px" });
    aparecen.forEach(function (el) { ob.observe(el); });
  }

  aplicaIdioma(idioma());
  preparaVideos();
})();
