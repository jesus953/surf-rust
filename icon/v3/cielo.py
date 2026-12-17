"""Cielo y cúmulos pintados al estilo anime: esferas iluminadas con borde irregular y tonos planos."""
import numpy as np
from PIL import Image, ImageFilter
N = 1024
rng = np.random.default_rng(7)
yy, xx = np.mgrid[0:N, 0:N].astype(np.float32)

def blur(a, s):
    r = int(s*3)+1; k = np.exp(-np.arange(-r, r+1)**2/(2*s*s)); k = (k/k.sum()).astype(np.float32)
    for ax in (0, 1):
        p = np.pad(a, [(r, r) if i == ax else (0, 0) for i in (0, 1)], mode='edge')
        a = sum(w*np.take(p, np.arange(i, i+N), axis=ax) for i, w in enumerate(k))
    return a.astype(np.float32)

def noise(cell, seed):
    r = np.random.default_rng(seed); g = r.random((N//cell+3, N//cell+3)).astype(np.float32)
    im = Image.fromarray((g*255).astype('uint8')).resize(((N//cell+3)*cell,)*2, Image.BICUBIC)
    return np.asarray(im, np.float32)[:N, :N]/255-.5

def fractal(seed):
    return noise(96, seed)*1.0+noise(40, seed+1)*.55+noise(16, seed+2)*.3+noise(7, seed+3)*.16

def puffs(base, depth=2, n=9, seed=1):
    r = np.random.default_rng(seed); out = list(base); layer = list(base)
    for d in range(depth):
        new = []
        for (x, y, R) in layer:
            for k in range(n):
                a = r.uniform(-np.pi*1.08, np.pi*.08); rr = R*r.uniform(.26, .46)
                new.append((x+np.cos(a)*R*.86, y+np.sin(a)*R*.86, rr))
        out += new; layer = new; n = 4
    return out

def cloud(img, base, tones, seed, haze=0.0, sky=None):
    fx, fy = fractal(seed)*20, fractal(seed+50)*20
    X, Y = xx+fx, yy+fy
    z = np.full((N, N), -1e3, np.float32)
    for (x, y, R) in puffs(base, seed=seed):
        x0, x1, y0, y1 = [int(np.clip(v, 0, N)) for v in (x-R-24, x+R+24, y-R-24, y+R+24)]
        if x1 <= x0 or y1 <= y0: continue
        d = R*R-(X[y0:y1, x0:x1]-x)**2-(Y[y0:y1, x0:x1]-y)**2
        z[y0:y1, x0:x1] = np.maximum(z[y0:y1, x0:x1], np.where(d > 0, np.sqrt(np.maximum(d, 0))+R*.15, -1e3))
    mask = z > -500
    zz = blur(np.where(mask, z, 0).astype(np.float32), 2.2)
    gy, gx = np.gradient(zz); L = (gx*.50+gy*.95+.62)/np.sqrt(gx**2+gy**2+1)
    top = min(b[1]-b[2] for b in base); fall = np.clip((yy-top)/(N-top), 0, 1)
    L = L-fall*.62+fractal(seed+9)*.22+.18
    L = blur(L.astype(np.float32), 1.6)
    col = np.zeros((N, N, 3), np.float32); col[:] = tones[0]
    for t, c in zip((.02, .30, .58), tones[1:]):
        a = np.clip((L-t)/.045, 0, 1)[..., None]; col = col*(1-a)+np.array(c, np.float32)*a
    if haze: col = col*(1-haze)+sky*haze
    a = np.asarray(Image.fromarray((mask*255).astype('uint8')).filter(ImageFilter.GaussianBlur(1.0)), np.float32)[..., None]/255
    return img*(1-a)+col*a

def hexs(*h): return [tuple(int(v[i:i+2], 16) for i in (0, 2, 4)) for v in h]

def sky():
    t = (yy/N)[..., None]; a, b, c = [np.array(v, np.float32) for v in hexs('0087ee', '2c97fb', '7cc0ff')]
    s = np.where(t < .55, a+(b-a)*(t/.55), b+(c-b)*((t-.55)/.45))
    return s+(fractal(99)*5)[..., None]

if __name__ == '__main__':
    s = sky(); img = s.copy()
    img = cloud(img, [(930,300,120),(860,420,130),(985,470,150),(800,540,110)], hexs('5fa6f4','74b4f8','8cc4fb','a9d5ff'), 3, .18, s)
    img = cloud(img, [(60,690,120),(170,790,130),(20,860,170),(290,880,100)], hexs('6fb1f8','93c8fd','cfe6ff','fffaf0'), 11)
    img = cloud(img, [(960,720,130),(850,830,130),(1000,900,170),(720,910,95)], hexs('6fb1f8','93c8fd','cfe6ff','fffaf0'), 21)
    img = cloud(img, [(90,1000,100),(260,1010,90),(430,1030,85),(600,1025,85),(770,1015,95),(950,1000,110)], hexs('86bffb','b3d8ff','e6f2ff','fffdf6'), 31)
    Image.fromarray(np.clip(img, 0, 255).astype('uint8')).save('cielo.png')
