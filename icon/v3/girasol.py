"""Girasol anime -> girasol-<variante>.svg (transparente, 1024). Variantes: limpio, cara, chico (para 16-48 px)."""
import math, random
INK = "#4b3a35"
def petal(L, W, bend, c, sh, hi, w):
    # pétalo en punta, base en (0,0), hacia arriba
    p = f"M0 0 C{-W*.75:.1f} {-L*.18:.1f} {-W+bend*.3:.1f} {-L*.68:.1f} {bend:.1f} {-L:.1f} C{W+bend*.3:.1f} {-L*.66:.1f} {W*.75:.1f} {-L*.18:.1f} 0 0 Z"
    s = f"M0 0 C{W*.10:.1f} {-L*.35:.1f} {W*.18+bend*.5:.1f} {-L*.70:.1f} {bend:.1f} {-L:.1f} C{W+bend*.3:.1f} {-L*.66:.1f} {W*.75:.1f} {-L*.18:.1f} 0 0 Z"
    h = f"M{-W*.40+bend*.15:.1f} {-L*.50:.1f} C{-W*.46+bend*.25:.1f} {-L*.66:.1f} {-W*.30+bend*.5:.1f} {-L*.80:.1f} {bend*.75:.1f} {-L*.90:.1f} C{-W*.12+bend*.4:.1f} {-L*.78:.1f} {-W*.24+bend*.2:.1f} {-L*.62:.1f} {-W*.40+bend*.15:.1f} {-L*.50:.1f} Z"
    v = f'<path d="M0 {-L*.2:.1f} Q{bend*.2:.1f} {-L*.5:.1f} {bend*.7:.1f} {-L*.80:.1f}" fill="none" stroke="{INK}" stroke-width="{w*.42:.1f}" stroke-linecap="round" opacity=".45"/>' if w < 12 else ""
    return f'<path d="{p}" fill="{c}"/><path d="{s}" fill="{sh}"/><path d="{h}" fill="{hi}"/>{v}<path d="{p}" fill="none" stroke="{INK}" stroke-width="{w}" stroke-linejoin="round"/>'
def ring(n, r0, L, W, cols, w, off, seed):
    R = random.Random(seed); out = []
    for i in range(n):
        a = 360/n*i+off+R.uniform(-4, 4); l = L*R.uniform(.92, 1.08); b = R.uniform(-.28, .28)*W
        out.append((i % 2, f'<g transform="rotate({a:.1f}) translate(0 {-r0})">{petal(l, W*R.uniform(.93,1.06), b, *cols, w)}</g>'))
    return "".join(s for _, s in sorted(out, key=lambda t: t[0]))
def make(kind):
    small = kind == "chico"; w = 17 if small else 7
    cx, cy = 500, 440
    back = ring(9 if small else 14, 120, 205, 70 if small else 56, ("#f6a91c", "#dd8413", "#ffc13d"), w, 13, 4)
    front = ring(9 if small else 13, 112, 205, 82 if small else 62, ("#ffd740", "#f7ad1f", "#fff3b0"), w, 0 if not small else 20, 9)
    seeds = ""
    if not small:
        for k in range(8, 210):
            a = k*2.39996; r = 10.3*math.sqrt(k)
            if r > 142: break
            lit = math.cos(a+2.3) > .1
            seeds += f'<circle cx="{r*math.cos(a):.1f}" cy="{r*math.sin(a):.1f}" r="{2.6+r*.016:.1f}" fill="{"#b9753a" if lit else "#4a2513"}" opacity=".75"/>'
    disc = f'''<circle r="158" fill="#6a371b"/><clipPath id="d"><circle r="155"/></clipPath><g clip-path="url(#d)"><circle cx="-20" cy="-24" r="150" fill="#8a4c25"/></g>
      {seeds}<circle r="80" fill="#6f3b1c" opacity=".55"/><circle cx="-8" cy="-9" r="72" fill="#a3652f" opacity=".8"/>
      <circle r="158" fill="none" stroke="{INK}" stroke-width="{w}"/>'''
    if kind == "cara":
        disc = disc.replace(seeds, "") + '''<g stroke-linecap="round"><path d="M-62 -42 V-12 M58 -46 V-16" stroke="#fffdf0" stroke-width="27" fill="none"/><path d="M-64 36 C-42 84 40 84 66 32" stroke="#fffdf0" stroke-width="15" fill="none"/></g>'''
    stem = f'''<path d="M520 520 C560 680 540 820 500 1060 L552 1060 C590 830 606 690 572 520 Z" fill="#6ec27a" stroke="{INK}" stroke-width="{w}"/>
      <path d="M548 540 C586 690 566 830 530 1060 L552 1060 C590 830 606 690 572 520 Z" fill="#3f9664"/>'''
    def leaf(t, flip=""):
        return f'''<g transform="{t}"><path d="M0 0 C40 -92 168 -128 282 -84 C250 6 120 62 0 0 Z" fill="#86d488"/><path d="M0 0 C90 -18 190 -46 282 -84 C250 6 120 62 0 0 Z" fill="#46a069"/>
        <path d="M34 -40 C80 -78 140 -96 200 -92 C140 -82 86 -62 34 -40 Z" fill="#c4f0b4"/><path d="M0 0 C90 -18 190 -46 270 -80" fill="none" stroke="{INK}" stroke-width="{w*.6:.1f}" opacity=".6"/>
        <path d="M0 0 C40 -92 168 -128 282 -84 C250 6 120 62 0 0 Z" fill="none" stroke="{INK}" stroke-width="{w}" stroke-linejoin="round"/></g>'''
    leaves = leaf("translate(578 800) rotate(-14) scale(1.02)") + leaf("translate(548 860) scale(-1 1) rotate(-6) scale(.92)")
    fly = "" if small else "".join(f'<g transform="translate({x} {y}) rotate({r}) scale({s})">{petal(150,50,16,"#ffd740","#f7ad1f","#fff3b0",7/s)}</g>' for x, y, r, s in ((918,250,62,.62),(120,742,118,.5),(930,560,28,.42)))
    sc = 'translate(512 470) scale(1.12) translate(-512 -452)' if small else 'translate(512 520) scale(1.09) translate(-500 -512)'
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="1024" height="1024"><g transform="{sc}"><g transform="rotate(-7 520 1000)">{stem}{leaves}
      <g transform="translate({cx} {cy}) rotate(-10) scale(1.0 .95)">{back}{front}{disc}</g></g></g>{fly}</svg>'''
for k in ("limpio", "cara", "chico"): open(f"girasol-{k}.svg", "w", encoding="utf-8").write(make(k))
