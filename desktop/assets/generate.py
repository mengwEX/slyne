"""Regenerate Relay platform assets. Standard Python 3 only; all shapes share one geometry."""
from pathlib import Path
import math
import struct
import zlib

HERE = Path(__file__).resolve().parent
SIZE = 72
LANES = (((15, 34), (30, 34), (44, 21), (57, 21)),
         ((15, 51), (35, 51), (48, 38), (57, 38)))
INKS = ((240, 243, 248), (176, 188, 207))
TOP, BOTTOM = (43, 48, 59), (17, 20, 29)
STROKE = 5.8

def distance(a, b, x, y):
    dx, dy = b[0] - a[0], b[1] - a[1]
    u = max(0, min(1, ((x-a[0])*dx + (y-a[1])*dy)/(dx*dx+dy*dy)))
    return math.hypot(x-a[0]-u*dx, y-a[1]-u*dy)

def pixels(n, tray=False, template=False):
    out = bytearray()
    aa = SIZE / n
    def smooth(d):
        return max(0, min(1, d/aa + .5))
    for py in range(n):
        for px in range(n):
            x,y=(px+.5)*aa,(py+.5)*aa
            rgba = (*[round(a+(b-a)*y/SIZE) for a,b in zip(TOP,BOTTOM)], 255)
            if tray:
                rgba = (0,0,0,0)
                # Keep outermost strokes clear of taskbar padding, but fill the available area.
                x, y = (x-36)*.82+36, (y-36)*.82+36
            else:
                qx,qy=abs(x-36)-17,abs(y-36)-17
                sd=math.hypot(max(qx,0),max(qy,0))+min(max(qx,qy),0)-17
                rgba=(*rgba[:3],round(smooth(-sd)*255))
            for points, ink in zip(LANES,INKS):
                d=min(distance(a,b,x,y) for a,b in zip(points,points[1:]))
                alpha=smooth((STROKE+(1.4 if tray else 0))/2-d)
                if not alpha:
                    continue
                color=(255,255,255) if template else ink
                if tray:
                    rgba=(*color,round(alpha*255))
                else:
                    rgba=(*[round(v+(c-v)*alpha) for v,c in zip(rgba[:3],color)],rgba[3])
            out.extend(rgba)
    return bytes(out)

def chunk(tag, payload):
    return struct.pack(">I",len(payload))+tag+payload+struct.pack(">I",zlib.crc32(tag+payload))

def png(n):
    pix=pixels(n)
    raw=b''.join(b'\0'+pix[row*n*4:(row+1)*n*4] for row in range(n))
    return (b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack(">IIBBBBB",n,n,8,6,0,0,0))
            +chunk(b'IDAT',zlib.compress(raw,9))+chunk(b'IEND',b''))

def ico(nlist):
    payloads=[]
    for n in nlist:
        if n==256:
            payloads.append(png(n))
            continue
        p=pixels(n)
        rgba=b''.join(bytes((p[i+2],p[i+1],p[i],p[i+3])) for y in reversed(range(n))
                      for i in range(y*n*4,(y+1)*n*4,4))
        and_mask=b''.join(sum(((p[(y*n+x)*4+3]==0) << (7-x%8))
                    for x in range(i,min(i+8,n))) .to_bytes(1,"little")
                    for y in reversed(range(n)) for i in range(0,((n+31)//32)*32,8))
        payloads.append(struct.pack("<IIIHHIIIIII",40,n,n*2,1,32,0,len(rgba)+len(and_mask),0,0,0,0)+rgba+and_mask)
    off=6+16*len(nlist)
    index=[]
    for n,p in zip(nlist,payloads):
        index.append(struct.pack("<BBBBHHII",n%256,n%256,0,0,1,32,len(p),off))
        off+=len(p)
    return struct.pack("<HHH",0,1,len(nlist))+b''.join(index+payloads)

def icns():
    items=[]
    for tag,n in [(b'icp4',16),(b'icp5',32),(b'icp6',64),(b'ic07',128),
                  (b'ic08',256),(b'ic09',512),(b'ic10',1024)]:
        item=png(n)
        items.append(tag+struct.pack(">I",len(item)+8)+item)
    return b'icns'+struct.pack(">I",8+sum(map(len,items)))+b''.join(items)

def svg():
    def color(v):
        return '#'+bytes(v).hex()
    lines=[f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {SIZE} {SIZE}">',
           f'  <defs><linearGradient id="base" x2="0" y2="1"><stop stop-color="{color(TOP)}"/><stop offset="1" stop-color="{color(BOTTOM)}"/></linearGradient></defs>',
           '  <rect x="2" y="2" width="68" height="68" rx="17" fill="url(#base)"/>']
    for pts,ink in zip(LANES,INKS):
        shape='M'+' L'.join(f'{x} {y}' for x,y in pts)
        lines.append(f'  <path d="{shape}" fill="none" stroke="{color(ink)}" stroke-width="{STROKE}" stroke-linecap="round" stroke-linejoin="round"/>')
    return '\n'.join(lines+['</svg>',''])

if __name__=='__main__':
    (HERE/'relay-mark.svg').write_text(svg(),encoding='utf-8')
    outputs={'relay.png':png(256),'relay.ico':ico([16,20,24,32,40,48,64,256]),
             'Relay.icns':icns(),'mark-64.rgba':pixels(64),
             'tray-color-32.rgba':pixels(32),
             'tray-template-32.rgba':pixels(32,tray=True,template=True)}
    for name,data in outputs.items():
        (HERE/name).write_bytes(data)
