S="${TMPDIR:-/tmp}/girasol-v3"; mkdir -p "$S"; E="${EDGE:-/c/Program Files (x86)/Microsoft/Edge/Application/msedge.exe}"
python girasol.py
for n in limpio cara chico; do { echo '<body style="margin:0"><style>svg{display:block}</style>'; cat girasol-$n.svg; } > "$S/g.html"
"$E" --headless=new --disable-gpu --hide-scrollbars --user-data-dir="$S/edge-tmp" --window-size=1024,1024 --default-background-color=00000000 --screenshot="$S/g-$n.png" "file:///$S/g.html" >/dev/null 2>&1; cp "$S/g-$n.png" capa-$n.png; done
python - <<'PY'
from PIL import Image, ImageDraw
import numpy as np
from cielo import cloud, hexs, sky
sk=Image.open('cielo.png').convert('RGB')
# squircle (supermuestreo) con margen de 40 px, como los iconos de Surf
n=1024; y,x=np.mgrid[0:n*2,0:n*2]/ (n*2)*2-1; m=((np.abs(x/.925)**5+np.abs(y/.925)**5)<=1)
mask=Image.fromarray((m*255).astype('uint8')).resize((n,n),Image.LANCZOS)
fr=np.zeros((n,n,3),np.float32); fr[:]=255
try: front=Image.open('frente.png')
except FileNotFoundError:
    base=[(90,1000,86),(260,1016,76),(430,1034,72),(540,1004,84),(650,1000,88),(770,1018,80),(950,1000,96)]
    a=cloud(np.zeros((n,n,3),np.float32),base,[(255,255,255)]*4,31); c=cloud(np.zeros((n,n,3),np.float32)+255,base,hexs('86bffb','b3d8ff','e6f2ff','fffdf6'),31)
    front=Image.merge('RGBA',[*Image.fromarray(np.clip(c,0,255).astype('uint8')).split(),Image.fromarray(np.clip(a[...,0],0,255).astype('uint8'))]); front.save('frente.png')
for k in ('limpio','cara','chico'):
    i=sk.convert('RGBA'); i.alpha_composite(Image.open(f'capa-{k}.png').convert('RGBA')); i.alpha_composite(front); i.putalpha(mask); i.save(f'icono-{k}.png')
o=Image.new('RGB',(1240,720),(238,238,242)); ch=Image.open('icono-chico.png')
for q,k in enumerate(('limpio','cara')):
    i=Image.open(f'icono-{k}.png'); a=i.resize((590,590),1); o.paste(a,(15+q*620,0),a); xx=30+q*620
    for z in (96,64,48,32,24,16):
        t=(i if z>=64 else ch).resize((z,z),1); o.paste(t,(xx,605),t); xx+=z+14
o.save("muestra-v3.png")
PY
