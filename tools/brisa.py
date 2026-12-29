"""Genera assets/sound/brisa.wav: el sonido de las notificaciones de Surf Rust (una brisa de aire muy suave).

Ruido filtrado en frecuencia (dos capas: una grave de fondo y otra más brillante que solo asoma en el centro), con
una subida y bajada lenta y un barrido suave de izquierda a derecha. Sintetizado aquí: sin muestras de nadie.
Uso: python tools/brisa.py  (necesita numpy)."""
import wave
from pathlib import Path

import numpy as np

SR = 22050
DUR = 0.95
rng = np.random.default_rng(20261229)
n = int(SR * DUR)
t = np.arange(n) / SR


def colored(lo, hi, tilt):
    """Ruido blanco filtrado entre lo y hi Hz (bordes suaves), con pendiente `tilt` dB/octava."""
    x = rng.standard_normal(n)
    X = np.fft.rfft(x)
    f = np.fft.rfftfreq(n, 1 / SR)
    f[0] = 1
    g = (f / 1000.0) ** (tilt / 6.02)
    g *= 1 / (1 + (lo / f) ** 4)
    g *= 1 / (1 + (f / hi) ** 4)
    y = np.fft.irfft(X * g, n)
    return y / np.max(np.abs(y))


def env(peak, rise, fall):
    """Envolvente suave: sube hasta `peak` (s) y baja; potencias para que sea redonda."""
    e = np.where(t < peak, (t / peak) ** rise, ((DUR - t) / (DUR - peak)).clip(0) ** fall)
    return np.sin(e * np.pi / 2) ** 2


base = colored(180, 1400, -3) * env(0.40, 1.6, 1.4)
air = colored(900, 5200, -2) * env(0.46, 2.4, 2.2)
mono = 0.75 * base + 0.35 * air
# Leve vaivén (como una ráfaga, no un siseo plano).
mono *= 1 + 0.12 * np.sin(2 * np.pi * 2.3 * t + 0.6)
# Barrido de izquierda a derecha (ley de potencia constante).
pan = np.clip((t - 0.1) / (DUR - 0.25), 0, 1) * 0.6 + 0.2
left, right = mono * np.cos(pan * np.pi / 2), mono * np.sin(pan * np.pi / 2)
st = np.stack([left, right], axis=1)
# Muy suave: pico a −20 dBFS y sin clics al principio ni al final.
fade = np.minimum(1, np.minimum(t / 0.02, (DUR - t) / 0.03))[:, None]
st = st * fade
st *= 10 ** (-20 / 20) / np.max(np.abs(st))
out = Path(__file__).resolve().parent.parent / "app" / "assets" / "sound" / "brisa.wav"
with wave.open(str(out), "wb") as w:
    w.setnchannels(2)
    w.setsampwidth(2)
    w.setframerate(SR)
    w.writeframes((st * 32767).astype("<i2").tobytes())
print(out, out.stat().st_size, "bytes")
